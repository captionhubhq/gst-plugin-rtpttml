// Copyright (C) 2026 CaptionHub Ltd
// SPDX-License-Identifier: MIT

/**
 * SECTION:element-rtpttmlpay
 * @see_also: rtpttmldepay
 *
 * Payloads TTML documents into RTP packets as defined in RFC 8759, the
 * payload format SMPTE ST 2110-43 uses for captions.
 *
 * Each input buffer is one UTF-8 document. Its PTS becomes the RTP
 * timestamp, which RFC 8759 makes the epoch of the document's media times.
 * A document larger than the MTU is split at character boundaries over
 * consecutive packets with the same timestamp; the last one carries the
 * marker bit.
 *
 * Input needs timestamps. `filesrc` and `multifilesrc` set none, so an
 * application usually pushes timestamped documents into `appsrc`, as the
 * `rtpttml-send` example does.
 *
 * ## Example pipeline
 * |[
 * appsrc format=time caps=application/ttml+xml ! rtpttmlpay pt=96 ! udpsink host=239.10.0.1 port=5004
 * ]|
 *
 * Since: 0.1.0
 */
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use gst::{glib, subclass::prelude::*};
use gst_rtp::{prelude::*, subclass::prelude::*};

/// Reserved (16 bits) and Length (16 bits), RFC 8759 section 4.
const PAYLOAD_HEADER_BYTES: usize = 4;

/// SMPTE ST 2110-43 section 4.2: "The RTP Clock used to generate the RTP
/// timestamp shall have a frequency of 90 kHz."
const DEFAULT_CLOCK_RATE: u32 = 90_000;

/// The processor profile short code for IMSC 1.2 Text, from the TTML
/// Profile Registry. SMPTE ST 2110-43 section 4.2 requires documents to
/// conform to one of IMSC 1.2's profiles, and RFC 8759 section 11.2 requires
/// the codecs parameter in the SDP.
const DEFAULT_CODECS: &str = "im3t";

static CAT: LazyLock<gst::DebugCategory> = LazyLock::new(|| {
    gst::DebugCategory::new(
        "rtpttmlpay",
        gst::DebugColorFlags::empty(),
        Some("RTP TTML Payloader"),
    )
});

struct Settings {
    clock_rate: u32,
    codecs: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            clock_rate: DEFAULT_CLOCK_RATE,
            codecs: DEFAULT_CODECS.to_string(),
        }
    }
}

#[derive(Default)]
pub struct RtpTtmlPay {
    settings: Mutex<Settings>,
    warned_no_pts: AtomicBool,
}

#[glib::object_subclass]
impl ObjectSubclass for RtpTtmlPay {
    const NAME: &'static str = "GstRtpTtmlPay";
    type Type = super::RtpTtmlPay;
    type ParentType = gst_rtp::RTPBasePayload;
}

impl ObjectImpl for RtpTtmlPay {
    fn properties() -> &'static [glib::ParamSpec] {
        static PROPERTIES: LazyLock<Vec<glib::ParamSpec>> = LazyLock::new(|| {
            vec![
                glib::ParamSpecUInt::builder("clock-rate")
                    .nick("Clock rate")
                    .blurb(
                        "RTP clock rate in Hz. SMPTE ST 2110-43 requires 90000; RFC 8759 \
                         on its own defaults to 1000",
                    )
                    .minimum(1)
                    .default_value(DEFAULT_CLOCK_RATE)
                    .mutable_ready()
                    .build(),
                glib::ParamSpecString::builder("codecs")
                    .nick("Codecs")
                    .blurb(
                        "Processor profiles the documents need, as short codes from the \
                         TTML Profile Registry, for the codecs parameter that RFC 8759 \
                         requires in the SDP",
                    )
                    .default_value(Some(DEFAULT_CODECS))
                    .mutable_ready()
                    .build(),
            ]
        });

        PROPERTIES.as_ref()
    }

    fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
        match pspec.name() {
            "clock-rate" => {
                self.settings.lock().unwrap().clock_rate = value.get().unwrap();
            }
            "codecs" => {
                self.settings.lock().unwrap().codecs = value
                    .get::<Option<String>>()
                    .unwrap()
                    .unwrap_or_else(|| DEFAULT_CODECS.to_string());
            }
            _ => unimplemented!(),
        }
    }

    fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
        match pspec.name() {
            "clock-rate" => self.settings.lock().unwrap().clock_rate.to_value(),
            "codecs" => self.settings.lock().unwrap().codecs.to_value(),
            _ => unimplemented!(),
        }
    }
}

impl GstObjectImpl for RtpTtmlPay {}

impl ElementImpl for RtpTtmlPay {
    fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
        static ELEMENT_METADATA: LazyLock<gst::subclass::ElementMetadata> = LazyLock::new(|| {
            gst::subclass::ElementMetadata::new(
                "RTP TTML Payloader (SMPTE ST 2110-43)",
                "Codec/Payloader/Network/RTP",
                "Payload TTML documents into RTP packets (RFC 8759, SMPTE ST 2110-43)",
                "CaptionHub Ltd",
            )
        });

        Some(&*ELEMENT_METADATA)
    }

    fn pad_templates() -> &'static [gst::PadTemplate] {
        static PAD_TEMPLATES: LazyLock<Vec<gst::PadTemplate>> = LazyLock::new(|| {
            let sink_pad_template = gst::PadTemplate::new(
                "sink",
                gst::PadDirection::Sink,
                gst::PadPresence::Always,
                &gst::Caps::builder("application/ttml+xml").build(),
            )
            .unwrap();

            let src_pad_template = gst::PadTemplate::new(
                "src",
                gst::PadDirection::Src,
                gst::PadPresence::Always,
                &gst::Caps::builder("application/x-rtp")
                    .field("media", "application")
                    .field("clock-rate", gst::IntRange::new(1, i32::MAX))
                    .field("encoding-name", "TTML+XML")
                    .build(),
            )
            .unwrap();

            vec![src_pad_template, sink_pad_template]
        });

        PAD_TEMPLATES.as_ref()
    }
}

impl RTPBasePayloadImpl for RtpTtmlPay {
    fn set_caps(&self, _caps: &gst::Caps) -> Result<(), gst::LoggableError> {
        let (clock_rate, codecs) = {
            let settings = self.settings.lock().unwrap();
            (settings.clock_rate, settings.codecs.clone())
        };
        self.obj()
            .set_options("application", true, "TTML+XML", clock_rate);
        // A caps field becomes an a=fmtp parameter when GStreamer writes the
        // SDP for these caps.
        let fmtp = gst::Structure::builder("fmtp")
            .field("codecs", codecs)
            .build();
        self.obj()
            .set_outcaps(Some(&fmtp))
            .map_err(|_| gst::loggable_error!(CAT, "Failed to set output caps"))?;

        Ok(())
    }

    fn handle_buffer(&self, buffer: gst::Buffer) -> Result<gst::FlowSuccess, gst::FlowError> {
        let map = buffer.map_readable().map_err(|_| {
            gst::element_imp_error!(
                self,
                gst::ResourceError::Read,
                ["Failed to map buffer readable"]
            );
            gst::FlowError::Error
        })?;

        let document = match std::str::from_utf8(map.as_slice()) {
            Ok("") => {
                gst::warning!(
                    CAT,
                    imp = self,
                    "Dropping empty buffer at {:?}",
                    buffer.pts()
                );
                return Ok(gst::FlowSuccess::Ok);
            }
            Ok(document) => document,
            Err(_) => {
                gst::warning!(
                    CAT,
                    imp = self,
                    "Dropping buffer at {:?}: not a UTF-8 document",
                    buffer.pts()
                );
                return Ok(gst::FlowSuccess::Ok);
            }
        };

        // The RTP timestamp comes from the PTS. Without one, consecutive
        // documents share a timestamp, which RFC 8759 section 4.1 forbids.
        if buffer.pts().is_none() && !self.warned_no_pts.swap(true, Ordering::Relaxed) {
            gst::element_imp_warning!(
                self,
                gst::StreamError::Format,
                ("Document without a timestamp"),
                [
                    "Documents without timestamps share an RTP timestamp, which RFC 8759 forbids for consecutive documents"
                ]
            );
        }

        let max_user_data_len = gst_rtp::calc_payload_len(self.obj().mtu(), 0, 0) as usize;
        let max_user_data_len = max_user_data_len.saturating_sub(PAYLOAD_HEADER_BYTES);
        let fragments = fragments(document, max_user_data_len).ok_or_else(|| {
            gst::element_imp_error!(
                self,
                gst::StreamError::Encode,
                [
                    "MTU {} too small for a character of the document",
                    self.obj().mtu()
                ]
            );
            gst::FlowError::Error
        })?;

        gst::log!(
            CAT,
            imp = self,
            "Document at {:?}, {} bytes in {} packets",
            buffer.pts(),
            document.len(),
            fragments.len()
        );

        let mut list = gst::BufferList::new();
        let last = fragments.len() - 1;
        for (index, fragment) in fragments.into_iter().enumerate() {
            let packet = packet(fragment, index == last, buffer.pts()).map_err(|err| {
                gst::element_imp_error!(self, gst::ResourceError::Write, ["{err}"]);
                gst::FlowError::Error
            })?;
            list.get_mut().unwrap().add(packet);
        }

        self.obj().push_list(list)
    }
}

/// Splits the document into pieces of at most `max_len` bytes, each ending
/// on a character boundary (RFC 8759 section 8). `None` when a character
/// doesn't fit.
fn fragments(document: &str, max_len: usize) -> Option<Vec<&str>> {
    let mut fragments = Vec::new();
    let mut offset = 0;
    while offset < document.len() {
        let mut end = (offset + max_len).min(document.len());
        while !document.is_char_boundary(end) {
            end -= 1;
        }
        if end == offset {
            return None;
        }
        fragments.push(&document[offset..end]);
        offset = end;
    }

    Some(fragments)
}

fn packet(
    user_data: &str,
    marker: bool,
    pts: Option<gst::ClockTime>,
) -> Result<gst::Buffer, glib::BoolError> {
    let payload_len = PAYLOAD_HEADER_BYTES + user_data.len();
    let mut buffer = gst::Buffer::new_rtp_with_sizes(payload_len as u32, 0, 0)?;
    {
        let buffer = buffer.get_mut().unwrap();
        buffer.set_pts(pts);

        let mut rtp = gst_rtp::RTPBuffer::from_buffer_writable(buffer)?;
        rtp.set_marker(marker);
        let payload = rtp.payload_mut()?;
        payload[..2].copy_from_slice(&[0, 0]);
        payload[2..4].copy_from_slice(&(user_data.len() as u16).to_be_bytes());
        payload[4..].copy_from_slice(user_data.as_bytes());
    }

    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use gst_check::Harness;

    use super::*;
    use crate::tests::{init, ttml_caps};

    fn pay_harness() -> Harness {
        let mut h = Harness::new("rtpttmlpay");
        h.set_src_caps(ttml_caps());
        h.play();
        h
    }

    fn buffer_at(data: &[u8], pts: Option<gst::ClockTime>) -> gst::Buffer {
        let mut buffer = gst::Buffer::from_slice(data.to_vec());
        buffer.get_mut().unwrap().set_pts(pts);
        buffer
    }

    #[test]
    fn drops_an_empty_buffer() {
        init();
        let mut h = pay_harness();

        h.push(buffer_at(b"", Some(gst::ClockTime::from_seconds(1))))
            .unwrap();

        assert_eq!(h.buffers_in_queue(), 0);
    }

    #[test]
    fn drops_a_buffer_that_is_not_utf8() {
        init();
        let mut h = pay_harness();

        h.push(buffer_at(
            &[0x3c, 0xff, 0xfe, 0x3e],
            Some(gst::ClockTime::from_seconds(1)),
        ))
        .unwrap();

        assert_eq!(h.buffers_in_queue(), 0);
    }

    #[test]
    fn warns_once_about_documents_without_a_timestamp() {
        init();
        let mut h = pay_harness();
        let bus = gst::Bus::new();
        h.element().unwrap().set_bus(Some(&bus));

        for _ in 0..3 {
            h.push(buffer_at(b"<tt/>", None)).unwrap();
        }

        let warnings = bus.iter_filtered(&[gst::MessageType::Warning]).count();
        assert_eq!(warnings, 1);
        assert_eq!(h.buffers_in_queue(), 3);
    }

    #[test]
    fn splits_at_character_boundaries() {
        let document = "aüb€c";

        assert_eq!(fragments(document, 3).unwrap(), vec!["aü", "b", "€", "c"]);
        assert_eq!(fragments(document, 100).unwrap(), vec![document]);
        assert_eq!(fragments(document, 2), None);
    }
}
