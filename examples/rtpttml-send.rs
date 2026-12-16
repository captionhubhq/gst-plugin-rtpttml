// Copyright (C) 2026 CaptionHub Ltd
// SPDX-License-Identifier: MIT

// Sends an SMPTE ST 2110-43 caption flow (TTML over RTP, RFC 8759), so you
// can test a 2110-43 receiver without a live captioner. It writes the flow's
// SDP file, which a 2110 receiver is set up from.
//
//   cargo run --example rtpttml-send -- <host> <port>                    test captions until stopped
//   cargo run --example rtpttml-send -- <host> <port> <document.ttml>...  these documents, then stop
//
// The test captions are numbered, one per interval, each shown until the
// next, in the language LANGUAGE names. Each also
// carries "& <ünïcode>" and a line in Japanese, Arabic and Dhivehi, to check
// a receiver's unescaping and its scripts other than Latin. Run one sender
// per language, on a group of its own, for a flow per language as 2110-43
// facilities use. RFC 8759 times a document's begin and end
// from its RTP timestamp, so a document's own times start at 0.
//
// Environment:
//   INTERVAL_MS     time between documents, in ms (default 1000)
//   PT              RTP payload type (default 96)
//   CLOCK_RATE      RTP clock rate in Hz (default 90000, which ST 2110-43
//                   requires; RFC 8759 on its own defaults to 1000)
//   CODECS          the SDP's codecs parameter (default im3t, IMSC 1.2 Text)
//   SDP_FILE        where to write the SDP (default: standard output)
//   SOURCE_ADDRESS  this host's address on the 2110 network, for the SDP's
//                   origin and source filter
//   INTERFACE       the network interface to send multicast from
//   LANGUAGE        the test captions' language, and the SDP's a=lang (default en):
//                   en, fr, de, es, nl, it, pt, ru, ar, hi, ja, ko or zh
//   CLOCK           local (default) or tai
//   TAI_UTC_OFFSET  seconds between TAI and UTC, for CLOCK=tai when the
//                   kernel doesn't know them (default 37)
//
// With CLOCK=local, the RTP timestamps count from a random offset on this
// machine's clock, so a receiver can't line the captions up with a 2110
// picture. The SDP says so with a=ts-refclk:local.
//
// With CLOCK=tai, they count TAI, as every 2110 sender's do: the RTP
// timestamp is the TAI time times the clock rate, and each document goes out
// on a whole interval of TAI time. This machine's clock must follow PTP, for
// example through linuxptp's ptp4l and phc2sys. GStreamer reads TAI from the
// kernel, which only differs from UTC once something has told the kernel the
// offset. When it hasn't, TAI_UTC_OFFSET is added instead, with a warning.
// The SDP then says a=ts-refclk:ptp=IEEE1588-2008:traceable.

use std::env;
use std::process::ExitCode;

use gst::{glib, prelude::*};

fn env_or(name: &str, default: u64) -> u64 {
    env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

/// The languages the test captions come in: a BCP 47 tag, as the SDP's
/// a=lang and the document's xml:lang carry it, and "Test caption" in that
/// language.
const LANGUAGES: [(&str, &str); 13] = [
    ("en", "Test caption"),
    ("fr", "Sous-titre de test"),
    ("de", "Testuntertitel"),
    ("es", "Subtítulo de prueba"),
    ("nl", "Testondertitel"),
    ("it", "Sottotitolo di prova"),
    ("pt", "Legenda de teste"),
    ("ru", "Тестовый субтитр"),
    ("ar", "ترجمة تجريبية"),
    ("hi", "परीक्षण उपशीर्षक"),
    ("ja", "テスト字幕"),
    ("ko", "테스트 자막"),
    ("zh", "测试字幕"),
];

/// A test caption in IMSC 1.2 Text, shown from its RTP timestamp until
/// `shown_for` later. Its first line has characters a
/// receiver must unescape or decode, and its second has text in Japanese,
/// Arabic and Dhivehi, whatever the caption's language.
fn test_caption(language: &str, phrase: &str, number: u64, shown_for: gst::ClockTime) -> String {
    let end = gstrtpttml::timing::format_clock_time(shown_for);
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:tts="http://www.w3.org/ns/ttml#styling" "#,
            r#"xmlns:ttp="http://www.w3.org/ns/ttml#parameter" xml:lang="{language}" ttp:timeBase="media">"#,
            r#"<head><styling><style xml:id="paragraph" tts:textAlign="center" "#,
            r#"tts:fontFamily="proportionalSansSerif"/>"#,
            r##"<style xml:id="text" tts:color="#FFFFFF" tts:backgroundColor="#000000"/>"##,
            r#"</styling><layout><region xml:id="bottom" tts:origin="10% 75%" tts:extent="80% 20%" "#,
            r#"tts:displayAlign="after"/></layout></head>"#,
            r#"<body><div><p region="bottom" style="paragraph" begin="00:00:00.000" end="{end}">"#,
            r#"<span style="text">{phrase} {number} &amp; &lt;ünïcode&gt;<br/>"#,
            r#"こんばんは مساء الخير ދިވެހި</span></p></div></body></tt>"#
        ),
        language = language,
        phrase = phrase,
        end = end,
        number = number
    )
}

/// The flow's SDP, as SMPTE ST 2110-43 and RFC 8759 describe it.
fn sdp(
    host: &str,
    port: &str,
    payload_type: u64,
    clock_rate: u64,
    codecs: &str,
    language: &str,
    ts_refclk: &str,
) -> String {
    let source = env::var("SOURCE_ADDRESS").ok();
    let origin = source.as_deref().unwrap_or("127.0.0.1");
    let is_multicast = host
        .split('.')
        .next()
        .and_then(|octet| octet.parse::<u8>().ok())
        .is_some_and(|octet| (224..240).contains(&octet));
    let connection = if is_multicast {
        format!("{host}/64")
    } else {
        host.to_string()
    };

    let mut lines = vec![
        "v=0".to_string(),
        format!("o=- 0 0 IN IP4 {origin}"),
        "s=rtpttml-send test captions".to_string(),
        "t=0 0".to_string(),
        format!("m=application {port} RTP/AVP {payload_type}"),
        format!("c=IN IP4 {connection}"),
    ];
    if let (true, Some(source)) = (is_multicast, &source) {
        lines.push(format!("a=source-filter: incl IN IP4 {host} {source}"));
    }
    lines.extend([
        format!("a=rtpmap:{payload_type} ttml+xml/{clock_rate}"),
        format!("a=fmtp:{payload_type} codecs={codecs}"),
        // RFC 4566's language attribute, with the BCP 47 tag the documents
        // carry as xml:lang, so a receiver with a slot per language can label
        // the flow.
        format!("a=lang:{language}"),
        "a=mediaclk:direct=0".to_string(),
        format!("a=ts-refclk:{ts_refclk}"),
        String::new(),
    ]);
    lines.join("\r\n")
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: rtpttml-send <host> <port> [document.ttml...]");
        return ExitCode::FAILURE;
    }
    let (host, port, files) = (&args[0], &args[1], &args[2..]);

    let interval = gst::ClockTime::from_mseconds(env_or("INTERVAL_MS", 1000));
    let payload_type = env_or("PT", 96);
    let clock_rate = env_or("CLOCK_RATE", 90_000);
    let codecs = env::var("CODECS").unwrap_or_else(|_| "im3t".to_string());
    let language = env::var("LANGUAGE").unwrap_or_else(|_| "en".to_string());
    let Some(&(language, phrase)) = LANGUAGES.iter().find(|(tag, _)| *tag == language) else {
        let tags: Vec<_> = LANGUAGES.iter().map(|(tag, _)| *tag).collect();
        eprintln!("LANGUAGE={language}: use one of {}", tags.join(", "));
        return ExitCode::FAILURE;
    };
    let on_tai = match env::var("CLOCK").as_deref() {
        Ok("tai") => true,
        Ok("local") | Err(_) => false,
        Ok(other) => {
            eprintln!("CLOCK={other}: use local or tai");
            return ExitCode::FAILURE;
        }
    };

    let documents: Vec<Vec<u8>> = match files.iter().map(std::fs::read).collect() {
        Ok(documents) => documents,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };

    let ts_refclk = if on_tai {
        "ptp=IEEE1588-2008:traceable"
    } else {
        "local"
    };
    let sdp = sdp(
        host,
        port,
        payload_type,
        clock_rate,
        &codecs,
        language,
        ts_refclk,
    );
    match env::var("SDP_FILE") {
        Ok(path) => {
            if let Err(err) = std::fs::write(&path, &sdp) {
                eprintln!("{path}: {err}");
                return ExitCode::FAILURE;
            }
            eprintln!("Wrote the SDP to {path}");
        }
        Err(_) => print!("{sdp}"),
    }

    gst::init().unwrap();
    gstrtpttml::plugin_register_static().unwrap();

    let interface = env::var("INTERFACE")
        .map(|name| format!(" multicast-iface={name}"))
        .unwrap_or_default();
    let tai = on_tai.then(tai_clock);
    // The kernel's CLOCK_TAI equals UTC until something tells it the offset.
    let tai_correction = match &tai {
        Some(clock) => {
            let utc = glib::Object::builder::<gst::SystemClock>()
                .property("clock-type", gst::ClockType::Realtime)
                .build();
            let kernel_offset = clock.time().nseconds().abs_diff(utc.time().nseconds());
            if kernel_offset < 1_000_000_000 {
                let seconds = env_or("TAI_UTC_OFFSET", 37);
                eprintln!(
                    "The kernel's TAI equals UTC, so adding TAI_UTC_OFFSET ({seconds} s) to the RTP timestamps"
                );
                seconds
            } else {
                0
            }
        }
        None => 0,
    };
    let timestamp_offset = if on_tai {
        format!(
            " timestamp-offset={}",
            (tai_correction * clock_rate) % (1 << 32)
        )
    } else {
        String::new()
    };
    let pipeline = gst::parse::launch(&format!(
        "appsrc name=src is-live=true format=time caps=application/ttml+xml max-buffers=2 block=true \
         ! rtpttmlpay pt={payload_type} clock-rate={clock_rate} codecs={codecs}{timestamp_offset} \
         ! udpsink host={host} port={port} sync=true{interface}"
    ))
    .unwrap()
    .downcast::<gst::Pipeline>()
    .unwrap();
    let src = pipeline
        .by_name("src")
        .unwrap()
        .downcast::<gst_app::AppSrc>()
        .unwrap();

    // On TAI, running time is TAI time, so a buffer's PTS is the TAI time it
    // goes out at, and the payloader turns it into the RTP timestamp. The
    // first document waits for the next whole interval but one.
    let first_pts = match &tai {
        Some(clock) => {
            pipeline.use_clock(Some(clock));
            pipeline.set_start_time(gst::ClockTime::NONE);
            pipeline.set_base_time(gst::ClockTime::ZERO);
            let now = clock.time().nseconds();
            let step = interval.nseconds();
            gst::ClockTime::from_nseconds((now / step + 2) * step)
        }
        None => gst::ClockTime::ZERO,
    };

    pipeline.set_state(gst::State::Playing).unwrap();

    // appsrc blocks once it holds two documents, and udpsink sends each at
    // its PTS, so this loop runs at the flow's pace.
    let sender = std::thread::spawn(move || {
        let generated =
            (1..).map(|number| test_caption(language, phrase, number, interval).into_bytes());
        let to_send: Box<dyn Iterator<Item = Vec<u8>>> = if documents.is_empty() {
            Box::new(generated)
        } else {
            Box::new(documents.into_iter())
        };
        for (index, document) in to_send.enumerate() {
            let mut buffer = gst::Buffer::from_mut_slice(document);
            buffer
                .get_mut()
                .unwrap()
                .set_pts(first_pts + interval * index as u64);
            if src.push_buffer(buffer).is_err() {
                return;
            }
        }
        let _ = src.end_of_stream();
    });

    let bus = pipeline.bus().unwrap();
    let mut result = ExitCode::SUCCESS;
    for message in bus.iter_timed(gst::ClockTime::NONE) {
        match message.view() {
            gst::MessageView::Eos(..) => break,
            gst::MessageView::Error(err) => {
                eprintln!("{}: {}", err.error(), err.debug().unwrap_or_default());
                result = ExitCode::FAILURE;
                break;
            }
            _ => (),
        }
    }

    pipeline.set_state(gst::State::Null).unwrap();
    let _ = sender.join();
    result
}

/// GStreamer's system clock, reading the kernel's CLOCK_TAI.
fn tai_clock() -> gst::SystemClock {
    glib::Object::builder::<gst::SystemClock>()
        .property("clock-type", gst::ClockType::Tai)
        .build()
}
