// Copyright (C) 2026 CaptionHub Ltd
// SPDX-License-Identifier: MIT

//! TTML time expressions (TTML2 section 10.3.1) and shifting a document's
//! media times by an offset.
//!
//! RFC 8759 makes a document's media times relative to the RTP timestamp it
//! arrived with. A parser that takes the times as absolute, such as
//! `ttmlparse`, needs the offset added to every `begin` and `end` attribute.

use std::{borrow::Cow, fmt, io};

use quick_xml::{
    Reader, Writer,
    events::{BytesStart, Event, attributes::Attribute},
};

#[derive(Debug)]
pub enum Error {
    Xml(String),
    InvalidTime(String),
    TimeOutOfRange,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Xml(err) => write!(f, "XML error: {err}"),
            Error::InvalidTime(expr) => write!(f, "invalid time expression {expr:?}"),
            Error::TimeOutOfRange => write!(f, "time out of range"),
        }
    }
}

impl std::error::Error for Error {}

impl From<quick_xml::Error> for Error {
    fn from(err: quick_xml::Error) -> Self {
        Error::Xml(err.to_string())
    }
}

impl From<quick_xml::events::attributes::AttrError> for Error {
    fn from(err: quick_xml::events::attributes::AttrError) -> Self {
        Error::Xml(err.to_string())
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Error::Xml(err.to_string())
    }
}

/// The `ttp:` parameters of the root element that frame and tick based time
/// expressions depend on, with the TTML2 defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeParameters {
    pub frame_rate: u32,
    pub frame_rate_multiplier: (u32, u32),
    pub sub_frame_rate: u32,
    pub tick_rate: Option<u64>,
}

impl Default for TimeParameters {
    fn default() -> Self {
        Self {
            frame_rate: 30,
            frame_rate_multiplier: (1, 1),
            sub_frame_rate: 1,
            tick_rate: None,
        }
    }
}

impl TimeParameters {
    pub fn from_root(root: &BytesStart) -> Result<Self, Error> {
        let mut params = Self::default();
        for attr in root.attributes() {
            let attr = attr?;
            let value = String::from_utf8_lossy(&attr.value);
            let value = value.trim();
            match attr.key.local_name().as_ref() {
                b"frameRate" => params.frame_rate = parse_positive(value)?,
                b"subFrameRate" => params.sub_frame_rate = parse_positive(value)?,
                b"tickRate" => params.tick_rate = Some(parse_positive(value)?),
                b"frameRateMultiplier" => {
                    let (num, den) = value
                        .split_once(' ')
                        .ok_or_else(|| Error::InvalidTime(value.to_string()))?;
                    params.frame_rate_multiplier =
                        (parse_positive(num.trim())?, parse_positive(den.trim())?);
                }
                _ => {}
            }
        }
        Ok(params)
    }

    fn effective_frame_rate(&self) -> f64 {
        let (num, den) = self.frame_rate_multiplier;
        f64::from(self.frame_rate) * f64::from(num) / f64::from(den)
    }

    fn effective_tick_rate(&self) -> f64 {
        match self.tick_rate {
            Some(rate) => rate as f64,
            None => self.effective_frame_rate() * f64::from(self.sub_frame_rate),
        }
    }
}

fn parse_positive<T: std::str::FromStr + PartialOrd + Default>(value: &str) -> Result<T, Error> {
    match value.parse::<T>() {
        Ok(n) if n > T::default() => Ok(n),
        _ => Err(Error::InvalidTime(value.to_string())),
    }
}

/// Parses a clock-time (`hh:mm:ss.fff`, `hh:mm:ss:ff.sub`) or an offset-time
/// (`12.5s`, `300ms`, `25f`, `2t`, ...).
pub fn parse_time_expression(expr: &str, params: &TimeParameters) -> Result<gst::ClockTime, Error> {
    let invalid = || Error::InvalidTime(expr.to_string());
    let expr = expr.trim();

    let seconds = if expr.contains(':') {
        let parts: Vec<&str> = expr.split(':').collect();
        let [hours, minutes, seconds, rest @ ..] = parts.as_slice() else {
            return Err(invalid());
        };
        let hours: f64 = hours.parse().map_err(|_| invalid())?;
        let minutes: f64 = minutes.parse().map_err(|_| invalid())?;
        let seconds: f64 = seconds.parse().map_err(|_| invalid())?;
        let frames = match rest {
            [] => 0.0,
            [frames] => {
                let (frames, sub_frames) = frames.split_once('.').unwrap_or((frames, "0"));
                let frames: f64 = frames.parse().map_err(|_| invalid())?;
                let sub_frames: f64 = sub_frames.parse().map_err(|_| invalid())?;
                (frames + sub_frames / f64::from(params.sub_frame_rate))
                    / params.effective_frame_rate()
            }
            _ => return Err(invalid()),
        };
        hours * 3600.0 + minutes * 60.0 + seconds + frames
    } else {
        let metric_len = if expr.ends_with("ms") { 2 } else { 1 };
        let (count, metric) =
            expr.split_at(expr.len().checked_sub(metric_len).ok_or_else(invalid)?);
        let count: f64 = count.parse().map_err(|_| invalid())?;
        match metric {
            "h" => count * 3600.0,
            "m" => count * 60.0,
            "s" => count,
            "ms" => count / 1000.0,
            "f" => count / params.effective_frame_rate(),
            "t" => count / params.effective_tick_rate(),
            _ => return Err(invalid()),
        }
    };

    if !(seconds >= 0.0 && seconds.is_finite()) {
        return Err(invalid());
    }
    let nanoseconds = (seconds * 1e9).round();
    if nanoseconds >= u64::MAX as f64 {
        return Err(Error::TimeOutOfRange);
    }
    Ok(gst::ClockTime::from_nseconds(nanoseconds as u64))
}

/// Formats a time as a clock-time with millisecond precision, `hh:mm:ss.fff`.
pub fn format_clock_time(time: gst::ClockTime) -> String {
    let total_ms = (time.nseconds() + 500_000) / 1_000_000;
    let (hours, minutes, seconds, millis) = (
        total_ms / 3_600_000,
        total_ms / 60_000 % 60,
        total_ms / 1000 % 60,
        total_ms % 1000,
    );
    format!("{hours:02}:{minutes:02}:{seconds:02}.{millis:03}")
}

/// A document with its media times shifted.
pub struct ShiftedDocument {
    pub document: Vec<u8>,
    /// The latest `end` in the document, after the shift.
    pub end: Option<gst::ClockTime>,
}

/// Adds `offset` to every `begin` and `end` attribute in the document. `dur`
/// attributes are durations and stay as they are. Everything else is written
/// out as read.
pub fn shift_times(document: &[u8], offset: gst::ClockTime) -> Result<ShiftedDocument, Error> {
    let mut reader = Reader::from_reader(document);
    let mut writer = Writer::new(Vec::with_capacity(document.len() + 64));
    let mut params = None;
    let mut end = None;

    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(element) => {
                let params = params.get_or_insert_with(|| TimeParameters::from_root(&element));
                let params = params.as_ref().map_err(|err| Error::Xml(err.to_string()))?;
                let shifted = shift_attributes(&element, offset, params, &mut end)?;
                writer.write_event(Event::Start(shifted))?;
            }
            Event::Empty(element) => {
                let params = params.get_or_insert_with(|| TimeParameters::from_root(&element));
                let params = params.as_ref().map_err(|err| Error::Xml(err.to_string()))?;
                let shifted = shift_attributes(&element, offset, params, &mut end)?;
                writer.write_event(Event::Empty(shifted))?;
            }
            event => writer.write_event(event)?,
        }
    }

    Ok(ShiftedDocument {
        document: writer.into_inner(),
        end,
    })
}

fn shift_attributes<'a>(
    element: &BytesStart<'a>,
    offset: gst::ClockTime,
    params: &TimeParameters,
    latest_end: &mut Option<gst::ClockTime>,
) -> Result<BytesStart<'a>, Error> {
    let mut shifted = element.to_owned();
    shifted.clear_attributes();
    let mut begin = None;
    let mut has_end = false;
    let mut dur = None;

    for attr in element.attributes() {
        let attr = attr?;
        let name = attr.key.local_name();
        let is_unprefixed = attr.key.prefix().is_none();
        if is_unprefixed && name.as_ref() == b"dur" {
            dur = Some(parse_time_expression(
                &String::from_utf8_lossy(&attr.value),
                params,
            )?);
        }
        let is_timing = is_unprefixed && matches!(name.as_ref(), b"begin" | b"end");
        if !is_timing {
            shifted.push_attribute(attr);
            continue;
        }

        let expr = String::from_utf8_lossy(&attr.value);
        let time = parse_time_expression(&expr, params)?;
        if name.as_ref() == b"begin" {
            begin = Some(time);
        } else {
            has_end = true;
        }
        let time = offset.checked_add(time).ok_or(Error::TimeOutOfRange)?;
        if name.as_ref() == b"end" {
            *latest_end = Some(latest_end.map_or(time, |latest| latest.max(time)));
        }
        shifted.push_attribute(Attribute {
            key: attr.key,
            value: Cow::Owned(format_clock_time(time).into_bytes()),
        });
    }

    // ttmlparse ignores dur: an element with a dur and no end shows for a
    // day, or not at all if it also has a begin. An end at begin + dur, and
    // a begin where there was none, give it the same interval.
    if let (Some(dur), false) = (dur, has_end) {
        if begin.is_none() {
            shifted.push_attribute(("begin", format_clock_time(offset).as_str()));
        }
        let end = offset
            .checked_add(begin.unwrap_or(gst::ClockTime::ZERO))
            .and_then(|time| time.checked_add(dur))
            .ok_or(Error::TimeOutOfRange)?;
        *latest_end = Some(latest_end.map_or(end, |latest| latest.max(end)));
        shifted.push_attribute(("end", format_clock_time(end).as_str()));
    }

    Ok(shifted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(s: f64) -> gst::ClockTime {
        gst::ClockTime::from_nseconds((s * 1e9).round() as u64)
    }

    #[test]
    fn parses_clock_times() {
        let params = TimeParameters::default();

        assert_eq!(
            parse_time_expression("00:00:01.500", &params).unwrap(),
            seconds(1.5)
        );
        assert_eq!(
            parse_time_expression("01:02:03", &params).unwrap(),
            seconds(3723.0)
        );
        assert_eq!(
            parse_time_expression("100:00:00.5", &params).unwrap(),
            seconds(360_000.5)
        );
        assert_eq!(
            parse_time_expression("00:00:01:15", &params).unwrap(),
            seconds(1.5)
        );
    }

    #[test]
    fn parses_offset_times() {
        let params = TimeParameters {
            frame_rate: 25,
            tick_rate: Some(10_000_000),
            ..TimeParameters::default()
        };

        assert_eq!(
            parse_time_expression("2h", &params).unwrap(),
            seconds(7200.0)
        );
        assert_eq!(
            parse_time_expression("1.5m", &params).unwrap(),
            seconds(90.0)
        );
        assert_eq!(
            parse_time_expression("12.5s", &params).unwrap(),
            seconds(12.5)
        );
        assert_eq!(
            parse_time_expression("300ms", &params).unwrap(),
            seconds(0.3)
        );
        assert_eq!(parse_time_expression("50f", &params).unwrap(), seconds(2.0));
        assert_eq!(
            parse_time_expression("5000000t", &params).unwrap(),
            seconds(0.5)
        );
    }

    #[test]
    fn rejects_malformed_times() {
        let params = TimeParameters::default();

        for expr in ["", "1", "00:01", "a:b:c", "1x", "-1s", "00:00:01:02:03"] {
            assert!(parse_time_expression(expr, &params).is_err(), "{expr:?}");
        }
    }

    #[test]
    fn formats_clock_times() {
        assert_eq!(format_clock_time(seconds(0.0)), "00:00:00.000");
        assert_eq!(format_clock_time(seconds(3723.4567)), "01:02:03.457");
        assert_eq!(format_clock_time(seconds(360_000.0)), "100:00:00.000");
    }

    #[test]
    fn shifts_begin_and_end_and_ends_a_dur() {
        let document = concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter" "#,
            r#"ttp:timeBase="media" ttp:frameRate="25">"#,
            r#"<head/><body><div><p begin="00:00:00.000" end="00:00:01.500">a &amp; b<br/></p>"#,
            r#"<p begin="25f" dur="1s"><span begin="500ms" end="00:00:02:12">ü</span></p>"#,
            r#"</div></body></tt>"#
        );

        let shifted = shift_times(document.as_bytes(), seconds(10.0)).unwrap();

        assert_eq!(
            String::from_utf8(shifted.document).unwrap(),
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?>"#,
                r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter" "#,
                r#"ttp:timeBase="media" ttp:frameRate="25">"#,
                r#"<head/><body><div><p begin="00:00:10.000" end="00:00:11.500">a &amp; b<br/></p>"#,
                r#"<p begin="00:00:11.000" dur="1s" end="00:00:12.000"><span begin="00:00:10.500" end="00:00:12.480">ü</span></p>"#,
                r#"</div></body></tt>"#
            )
        );
        assert_eq!(shifted.end, Some(seconds(12.48)));
    }

    /// EBU LIST's captures time each document with a dur on its body alone.
    #[test]
    fn gives_a_body_with_only_a_dur_a_begin_and_an_end() {
        let document =
            r#"<tt xmlns="http://www.w3.org/ns/ttml"><body dur="00:00:10"><p>x</p></body></tt>"#;

        let shifted = shift_times(document.as_bytes(), seconds(5.0)).unwrap();

        assert_eq!(
            String::from_utf8(shifted.document).unwrap(),
            r#"<tt xmlns="http://www.w3.org/ns/ttml"><body dur="00:00:10" begin="00:00:05.000" end="00:00:15.000"><p>x</p></body></tt>"#
        );
        assert_eq!(shifted.end, Some(seconds(15.0)));
    }

    #[test]
    fn reports_a_document_without_ends() {
        let document =
            r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><p begin="1s">x</p></body></tt>"#;

        let shifted = shift_times(document.as_bytes(), seconds(1.0)).unwrap();

        assert_eq!(shifted.end, None);
        assert!(
            String::from_utf8(shifted.document)
                .unwrap()
                .contains(r#"begin="00:00:02.000""#)
        );
    }

    #[test]
    fn fails_on_a_bad_time() {
        let document =
            r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><p begin="soon">x</p></body></tt>"#;

        assert!(shift_times(document.as_bytes(), seconds(1.0)).is_err());
    }
}
