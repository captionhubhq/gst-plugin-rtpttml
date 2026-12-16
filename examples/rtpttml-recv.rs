// Copyright (C) 2026 CaptionHub Ltd
// SPDX-License-Identifier: MIT

// Receives an SMPTE ST 2110-43 caption flow (TTML over RTP, RFC 8759) and
// prints each document as it arrives, so you can test a 2110-43 sender.
//
//   cargo run --example rtpttml-recv -- <flow.sdp>
//   cargo run --example rtpttml-recv -- <group-or-address> <port> [clock-rate]
//
// Each line gives the document's time on this machine's clock, its size,
// its language and its text. rtpttmldepay's warnings stay on, so a packet
// that breaks RFC 8759, such as one without the Reserved field before the
// Length, shows as "Dropping packet ... with a bad payload header".
//
// Environment:
//   INTERFACE  the network interface to join the multicast group on
//   DOCUMENTS  a directory to save each document in, as <n>.xml

use std::env;
use std::process::ExitCode;

use gst::prelude::*;
use quick_xml::{Reader, events::Event};

/// Where the flow arrives, from its SDP or the command line.
struct Flow {
    address: String,
    port: u32,
    clock_rate: u32,
    source: Option<String>,
}

fn flow_from_sdp(path: &str) -> Result<Flow, String> {
    let text = std::fs::read(path).map_err(|err| format!("{path}: {err}"))?;
    let sdp = gst_sdp::SDPMessage::parse_buffer(&text).map_err(|err| format!("{path}: {err}"))?;
    let media = sdp
        .medias()
        .next()
        .ok_or(format!("{path}: no media description"))?;
    let connection = media
        .connections()
        .next()
        .or_else(|| sdp.connection())
        .ok_or(format!("{path}: no connection address"))?;
    let address = connection
        .address()
        .ok_or(format!("{path}: no connection address"))?
        .to_string();
    let clock_rate = media
        .attribute_val("rtpmap")
        .and_then(|rtpmap| rtpmap.split('/').nth(1))
        .and_then(|rate| rate.trim().parse().ok())
        .unwrap_or(90_000);
    // a=source-filter: incl IN IP4 <group> <source>
    let source = media
        .attribute_val("source-filter")
        .and_then(|filter| filter.split_whitespace().nth(4))
        .map(str::to_string);

    Ok(Flow {
        address,
        port: media.port(),
        clock_rate,
        source,
    })
}

/// The document's language and its text, with line breaks as " / ".
fn language_and_text(document: &[u8]) -> (String, String) {
    let mut reader = Reader::from_reader(document);
    let mut language = String::from("?");
    let mut text = String::new();
    let mut in_paragraph = 0usize;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                if language == "?"
                    && let Some(Ok(lang)) = element
                        .attributes()
                        .flatten()
                        .find(|attr| attr.key.as_ref() == b"xml:lang")
                        .map(|attr| String::from_utf8(attr.value.into_owned()))
                {
                    language = lang;
                }
                if element.local_name().as_ref() == b"p" {
                    if !text.is_empty() {
                        text.push_str(" | ");
                    }
                    in_paragraph += 1;
                }
            }
            Ok(Event::Empty(element)) if in_paragraph > 0 => {
                if element.local_name().as_ref() == b"br" {
                    text.push_str(" / ");
                }
            }
            Ok(Event::End(element)) if element.local_name().as_ref() == b"p" => {
                in_paragraph = in_paragraph.saturating_sub(1);
            }
            Ok(Event::Text(content)) if in_paragraph > 0 => {
                if let Ok(content) = content.decode() {
                    text.push_str(&content);
                }
            }
            Ok(Event::GeneralRef(reference)) if in_paragraph > 0 => {
                let entity = match reference.as_ref() {
                    b"amp" => "&",
                    b"lt" => "<",
                    b"gt" => ">",
                    b"quot" => "\"",
                    b"apos" => "'",
                    _ => "?",
                };
                text.push_str(entity);
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => (),
        }
    }
    (language, text)
}

fn main() -> ExitCode {
    gst::init().unwrap();
    gstrtpttml::plugin_register_static().unwrap();

    let args: Vec<String> = env::args().skip(1).collect();
    let flow = match args.as_slice() {
        [sdp] => flow_from_sdp(sdp),
        [address, port, rest @ ..] if rest.len() <= 1 => match port.parse() {
            Ok(port) => Ok(Flow {
                address: address.clone(),
                port,
                clock_rate: rest
                    .first()
                    .and_then(|rate| rate.parse().ok())
                    .unwrap_or(90_000),
                source: None,
            }),
            Err(_) => Err(format!("{port}: not a port")),
        },
        _ => Err(
            "usage: rtpttml-recv <flow.sdp> | rtpttml-recv <address> <port> [clock-rate]"
                .to_string(),
        ),
    };
    let flow = match flow {
        Ok(flow) => flow,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let save_to = env::var("DOCUMENTS").ok();
    if let Some(directory) = &save_to
        && let Err(err) = std::fs::create_dir_all(directory)
    {
        eprintln!("{directory}: {err}");
        return ExitCode::FAILURE;
    }

    // Warnings, such as a packet that breaks RFC 8759, as one plain line each.
    gst::log::set_threshold_for_name("rtpttmldepay", gst::DebugLevel::Warning);
    gst::log::remove_default_log_function();
    gst::log::add_log_function(
        |category, level, _file, _function, _line, _object, message| {
            if level <= gst::DebugLevel::Warning {
                let text = message
                    .get()
                    .map(|text| text.to_string())
                    .unwrap_or_default();
                eprintln!("{} {}: {text}", level.name(), category.name());
            }
        },
    );

    let interface = env::var("INTERFACE")
        .map(|name| format!(" multicast-iface={name}"))
        .unwrap_or_default();
    let source = flow
        .source
        .as_ref()
        .map(|source| format!(" multicast-source={source}"))
        .unwrap_or_default();
    let pipeline = gst::parse::launch(&format!(
        "udpsrc address={} port={}{interface}{source} \
         caps=\"application/x-rtp,media=application,clock-rate={},encoding-name=TTML+XML\" \
         ! rtpjitterbuffer latency=200 ! rtpttmldepay ttmlparse-compatible=false \
         ! appsink name=sink sync=false",
        flow.address, flow.port, flow.clock_rate
    ))
    .unwrap()
    .downcast::<gst::Pipeline>()
    .unwrap();
    let sink = pipeline
        .by_name("sink")
        .unwrap()
        .downcast::<gst_app::AppSink>()
        .unwrap();

    eprintln!(
        "Listening on {}:{} at {} Hz",
        flow.address, flow.port, flow.clock_rate
    );
    pipeline.set_state(gst::State::Playing).unwrap();

    let mut count = 0u64;
    while let Ok(sample) = sink.pull_sample() {
        let Some(buffer) = sample.buffer() else {
            continue;
        };
        let Ok(map) = buffer.map_readable() else {
            continue;
        };
        let (language, text) = language_and_text(map.as_slice());
        let time = buffer
            .pts()
            .map(|pts| format!("{:.3} s", pts.nseconds() as f64 / 1e9))
            .unwrap_or_else(|| "no time".to_string());
        println!(
            "{count:>5}  {time:>12}  {:>6} bytes  {language:<6} {text}",
            map.len()
        );
        if let Some(directory) = &save_to {
            let _ = std::fs::write(format!("{directory}/{count}.xml"), map.as_slice());
        }
        count += 1;
    }

    pipeline.set_state(gst::State::Null).unwrap();
    ExitCode::SUCCESS
}
