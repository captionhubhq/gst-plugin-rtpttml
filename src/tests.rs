// Copyright (C) 2026 CaptionHub Ltd
// SPDX-License-Identifier: MIT

use std::sync::Once;

use gst::prelude::*;
use gst_check::Harness;
use gst_rtp::prelude::*;

/// One caption in EBU-TT-D, with media times
/// counted from the RTP timestamp, multi-byte characters and entities.
const DOCUMENT: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8"?>"#,
    r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:tts="http://www.w3.org/ns/ttml#styling" "#,
    r#"xmlns:ttp="http://www.w3.org/ns/ttml#parameter" xmlns:ebutts="urn:ebu:tt:style" "#,
    r#"xml:lang="en-GB" ttp:timeBase="media" ttp:cellResolution="32 15">"#,
    r#"<head><styling>"#,
    r#"<style xml:id="paragraph" tts:textAlign="center" tts:fontFamily="proportionalSansSerif" "#,
    r#"tts:fontSize="100%" tts:lineHeight="normal" ebutts:linePadding="0.5c"/>"#,
    r##"<style xml:id="text" tts:color="#FFFFFF" tts:backgroundColor="#000000"/>"##,
    r#"</styling><layout>"#,
    r#"<region xml:id="bottom" tts:origin="10% 75%" tts:extent="80% 20%" tts:displayAlign="after" tts:overflow="visible"/>"#,
    r#"</layout></head>"#,
    r#"<body><div><p xml:id="caption" region="bottom" style="paragraph" begin="00:00:00.000" end="00:00:01.500">"#,
    r#"<span style="text">EN-GB caption 1 &amp; &lt;ünïcode&gt;<br/>second line</span></p></div></body></tt>"#
);

const CLOCK_RATE: u32 = 90_000;

pub(crate) fn init() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        gst::init().unwrap();
        crate::plugin_register_static().unwrap();
    });
}

pub(crate) fn ttml_caps() -> gst::Caps {
    gst::Caps::builder("application/ttml+xml").build()
}

fn rtp_caps() -> gst::Caps {
    gst::Caps::builder("application/x-rtp")
        .field("media", "application")
        .field("clock-rate", CLOCK_RATE as i32)
        .field("encoding-name", "TTML+XML")
        .build()
}

fn document_buffer(document: &str, pts: gst::ClockTime) -> gst::Buffer {
    let mut buffer = gst::Buffer::from_slice(document.as_bytes().to_vec());
    buffer.get_mut().unwrap().set_pts(pts);
    buffer
}

fn text_of(buffer: &gst::Buffer) -> String {
    String::from_utf8(buffer.map_readable().unwrap().as_slice().to_vec()).unwrap()
}

/// The packets `rtpttmlpay` makes of a sequence of documents at the given
/// MTU, one list per document, numbered from sequence number 0.
fn packets(documents: &[(&str, gst::ClockTime)], mtu: u32) -> Vec<Vec<gst::Buffer>> {
    let mut h = Harness::new_parse(&format!(
        "rtpttmlpay mtu={mtu} timestamp-offset=0 seqnum-offset=0"
    ));
    h.set_src_caps(ttml_caps());
    h.play();

    documents
        .iter()
        .map(|(document, pts)| {
            h.push(document_buffer(document, *pts)).unwrap();
            (0..h.buffers_in_queue())
                .map(|_| h.pull().unwrap())
                .collect()
        })
        .collect()
}

fn packets_of_one(document: &str, pts: gst::ClockTime, mtu: u32) -> Vec<gst::Buffer> {
    packets(&[(document, pts)], mtu).remove(0)
}

fn with_ssrc(mut packet: gst::Buffer, ssrc: u32) -> gst::Buffer {
    {
        let mut rtp = gst_rtp::RTPBuffer::from_buffer_writable(packet.make_mut()).unwrap();
        rtp.set_ssrc(ssrc);
    }
    packet
}

fn with_seq(mut packet: gst::Buffer, seq: u16) -> gst::Buffer {
    {
        let mut rtp = gst_rtp::RTPBuffer::from_buffer_writable(packet.make_mut()).unwrap();
        rtp.set_seq(seq);
    }
    packet
}

fn seconds(s: u64) -> gst::ClockTime {
    gst::ClockTime::from_seconds(s)
}

fn depay_harness(ttmlparse_compatible: bool) -> Harness {
    let mut h = Harness::new("rtpttmldepay");
    h.element()
        .unwrap()
        .set_property("ttmlparse-compatible", ttmlparse_compatible);
    h.set_src_caps(rtp_caps());
    h.play();
    h
}

#[test]
fn pay_and_depay_round_trip() {
    init();
    let mut h = Harness::new_parse("rtpttmlpay ! rtpttmldepay ttmlparse-compatible=false");
    h.set_src_caps(ttml_caps());
    h.play();

    h.push(document_buffer(DOCUMENT, gst::ClockTime::from_seconds(10)))
        .unwrap();

    let out = h.pull().unwrap();
    assert_eq!(text_of(&out), DOCUMENT);
    assert_eq!(out.pts(), Some(gst::ClockTime::from_seconds(10)));
    assert_eq!(h.buffers_received(), 1);
}

#[test]
fn pay_sets_rtp_caps() {
    init();
    let mut h = Harness::new("rtpttmlpay");
    h.set_src_caps(ttml_caps());
    h.play();

    h.push(document_buffer(DOCUMENT, gst::ClockTime::ZERO))
        .unwrap();

    let caps = h.sinkpad().unwrap().current_caps().unwrap();
    let s = caps.structure(0).unwrap();
    assert_eq!(s.name(), "application/x-rtp");
    assert_eq!(s.get::<&str>("media").unwrap(), "application");
    assert_eq!(s.get::<&str>("encoding-name").unwrap(), "TTML+XML");
    assert_eq!(s.get::<i32>("clock-rate").unwrap(), CLOCK_RATE as i32);
    assert_eq!(s.get::<&str>("codecs").unwrap(), "im3t");
}

/// RFC 8759 section 11.2 requires the codecs parameter in the SDP, and
/// SMPTE ST 2110 receivers are set up from the SDP.
#[test]
fn pay_caps_give_codecs_in_the_sdp() {
    init();
    let mut h = Harness::new_parse("rtpttmlpay codecs=im1t pt=112");
    h.set_src_caps(ttml_caps());
    h.play();
    h.push(document_buffer(DOCUMENT, gst::ClockTime::ZERO))
        .unwrap();

    let caps = h.sinkpad().unwrap().current_caps().unwrap();
    let mut media = gst_sdp::SDPMedia::new();
    media.set_media_from_caps(&caps).unwrap();

    assert_eq!(media.media(), Some("application"));
    assert_eq!(media.attribute_val("rtpmap"), Some("112 TTML+XML/90000"));
    assert_eq!(media.attribute_val("fmtp"), Some("112 codecs=im1t"));
}

#[test]
fn pay_fragments_a_document_at_the_mtu() {
    init();
    let mtu = 100;

    let packets = packets_of_one(DOCUMENT, seconds(2), mtu);

    assert!(packets.len() > 1);
    let mut reassembled = Vec::new();
    for (index, packet) in packets.iter().enumerate() {
        assert!(packet.size() <= mtu as usize);
        let rtp = gst_rtp::RTPBuffer::from_buffer_readable(packet).unwrap();
        assert_eq!(rtp.seq(), index as u16);
        assert_eq!(rtp.timestamp(), 2 * CLOCK_RATE);
        assert_eq!(rtp.is_marker(), index == packets.len() - 1);

        let payload = rtp.payload().unwrap();
        assert_eq!(&payload[..2], &[0, 0], "reserved bits");
        let length = u16::from_be_bytes([payload[2], payload[3]]) as usize;
        assert_eq!(length, payload.len() - 4);
        let user_data = &payload[4..];
        assert!(
            std::str::from_utf8(user_data).is_ok(),
            "split inside a character"
        );
        reassembled.extend_from_slice(user_data);
    }
    assert_eq!(reassembled, DOCUMENT.as_bytes());
}

#[test]
fn depay_reassembles_fragments() {
    init();
    let mut h = depay_harness(false);

    for packet in packets_of_one(DOCUMENT, seconds(2), 100) {
        h.push(packet).unwrap();
    }

    assert_eq!(h.buffers_received(), 1);
    let out = h.pull().unwrap();
    assert_eq!(text_of(&out), DOCUMENT);
    assert_eq!(out.pts(), Some(gst::ClockTime::from_seconds(2)));
}

/// BBC R&D's rtpTTML gives every packet a new SSRC. RFC 8759 joins a
/// document's packets by timestamp and sequence number, so nothing is lost.
#[test]
fn depay_reassembles_documents_whose_packets_change_ssrc() {
    init();
    let mut h = depay_harness(false);
    let second = DOCUMENT.replace("caption 1", "caption 2");
    let documents = packets(&[(DOCUMENT, seconds(1)), (&second, seconds(2))], 100);

    for (ssrc, packet) in (1..).zip(documents.concat()) {
        h.push(with_ssrc(packet, ssrc)).unwrap();
    }

    assert_eq!(h.buffers_received(), 2);
    assert_eq!(text_of(&h.pull().unwrap()), DOCUMENT);
    assert_eq!(text_of(&h.pull().unwrap()), second);
}

#[test]
fn depay_drops_a_document_with_a_lost_middle_packet() {
    init();
    let mut h = depay_harness(false);
    let second = DOCUMENT.replace("caption 1", "caption 2");
    let [first_packets, second_packets] =
        packets(&[(DOCUMENT, seconds(1)), (&second, seconds(2))], 100)
            .try_into()
            .unwrap();

    for (index, packet) in first_packets.into_iter().enumerate() {
        if index != 1 {
            h.push(packet).unwrap();
        }
    }
    for packet in second_packets {
        h.push(packet).unwrap();
    }

    assert_eq!(h.buffers_received(), 1);
    assert_eq!(text_of(&h.pull().unwrap()), second);
}

/// Without the marker packet there is no telling where the next document
/// starts, so the depayloader skips packets until the next marker bit.
#[test]
fn depay_skips_to_the_next_marker_after_a_lost_last_packet() {
    init();
    let mut h = depay_harness(false);
    let second = DOCUMENT.replace("caption 1", "caption 2");
    let third = DOCUMENT.replace("caption 1", "caption 3");
    let [mut first_packets, second_packets, third_packets] = packets(
        &[
            (DOCUMENT, seconds(1)),
            (&second, seconds(2)),
            (&third, seconds(3)),
        ],
        100,
    )
    .try_into()
    .unwrap();
    first_packets.pop();

    for packet in [first_packets, second_packets, third_packets].concat() {
        h.push(packet).unwrap();
    }

    assert_eq!(h.buffers_received(), 1);
    assert_eq!(text_of(&h.pull().unwrap()), third);
}

/// A jitterbuffer reports loss with an event before the next packet.
#[test]
fn depay_drops_a_document_after_a_packet_lost_event() {
    init();
    let mut h = depay_harness(false);
    let second = DOCUMENT.replace("caption 1", "caption 2");
    let [first_packets, second_packets] =
        packets(&[(DOCUMENT, seconds(1)), (&second, seconds(2))], 100)
            .try_into()
            .unwrap();

    for (index, packet) in first_packets.into_iter().enumerate() {
        if index == 1 {
            let lost = gst::Structure::builder("GstRTPPacketLost")
                .field("seqnum", 1u32)
                .field("timestamp", seconds(1))
                .field("duration", gst::ClockTime::ZERO)
                .build();
            // The base class answers false until it has pushed a segment,
            // which it only does with the first output buffer.
            h.push_event(gst::event::CustomDownstream::new(lost));
        } else {
            h.push(packet).unwrap();
        }
    }
    for packet in second_packets {
        h.push(packet).unwrap();
    }

    assert_eq!(h.buffers_received(), 1);
    assert_eq!(text_of(&h.pull().unwrap()), second);
}

#[test]
fn depay_drops_a_packet_with_a_bad_length() {
    init();
    let mut h = depay_harness(false);
    let mut packet = packets_of_one(DOCUMENT, seconds(1), 1400).remove(0);
    {
        let mut rtp = gst_rtp::RTPBuffer::from_buffer_writable(packet.get_mut().unwrap()).unwrap();
        let payload = rtp.payload_mut().unwrap();
        payload[2..4].copy_from_slice(&u16::MAX.to_be_bytes());
    }

    h.push(packet).unwrap();

    assert_eq!(h.buffers_received(), 0);
}

#[test]
fn depay_makes_times_absolute() {
    init();
    let mut h = depay_harness(true);

    for packet in packets_of_one(DOCUMENT, seconds(10), 1400) {
        h.push(packet).unwrap();
    }

    let out = h.pull().unwrap();
    let text = text_of(&out);
    assert!(
        text.contains(r#"begin="00:00:10.000" end="00:00:11.500""#),
        "{text}"
    );
    assert!(
        text.contains("EN-GB caption 1 &amp; &lt;ünïcode&gt;<br/>second line"),
        "{text}"
    );
    assert_eq!(out.pts(), Some(gst::ClockTime::from_seconds(10)));
    assert_eq!(out.duration(), Some(gst::ClockTime::from_mseconds(1500)));
}

/// The documents `rtpttmldepay` reassembles from a capture.
fn documents_in_capture(capture: Vec<u8>, clock_rate: u32) -> Vec<String> {
    let mut h = Harness::new_parse(&format!(
        "pcapparse ts-offset=0 caps=\"application/x-rtp,media=application,clock-rate={clock_rate},encoding-name=TTML+XML\" \
         ! rtpttmldepay ttmlparse-compatible=false"
    ));
    h.set_src_caps_str("raw/x-pcap");
    h.play();

    h.push(gst::Buffer::from_slice(capture)).unwrap();
    h.push_event(gst::event::Eos::new());

    (0..h.buffers_in_queue())
        .map(|_| text_of(&h.pull().unwrap()))
        .collect()
}

/// BBC R&D's rtpTTML 0.0.2
/// (<https://github.com/bbc/rd-apmm-python-lib-rtpTTML>) sent these
/// documents, with its 1000 Hz clock and a new SSRC on every packet. The
/// fourth needs five packets.
#[test]
fn depay_handles_a_bbc_rtpttml_capture() {
    init();

    let documents = documents_in_capture(
        include_bytes!("../tests/data/bbc-rtpttml.pcap").to_vec(),
        1000,
    );

    let expected = [
        "Caption one",
        "Deuxième sous-titre, avec des caractères accentués: é è ê ë",
        "第三条字幕 — 中文字符测试 🎬",
        "Line 120 of a long caption with é and 字幕.",
        "Caption five",
    ];
    assert_eq!(documents.len(), expected.len());
    for (document, text) in documents.iter().zip(expected) {
        assert!(document.contains(text), "{document}");
        assert!(document.ends_with("</tt>"), "{document}");
    }
}

/// EBU LIST's test captures (<https://github.com/ebu/pi-list>), which
/// `scripts/fetch-ebu-captures.sh` downloads. Each packet carries its own
/// SSRC.
#[test]
#[ignore = "needs scripts/fetch-ebu-captures.sh"]
fn depay_handles_the_ebu_list_captures() {
    init();

    for (name, count) in [
        ("ttmlRTP_singlePacketDocs", 4),
        ("ttmlRTP_fourPacketDocs", 3),
        ("ttmlRTP-invalid-clock-timing", 3),
    ] {
        let path = format!("{}/tests/data/ebu/{name}.pcap", env!("CARGO_MANIFEST_DIR"));
        let capture = std::fs::read(&path).unwrap_or_else(|err| panic!("{path}: {err}"));

        let documents = documents_in_capture(capture, 1000);

        assert_eq!(documents.len(), count, "{name}");
        for document in documents {
            assert!(
                document.trim_end().ends_with("</tt:tt>"),
                "{name}: {document}"
            );
        }
    }
}

/// SMPTE ST 2110-43 section 4.3 lets a sender keep a flow alive between
/// documents with packets whose Length is zero and whose marker bit is set.
#[test]
fn depay_ignores_keep_alive_packets() {
    init();
    let mut h = depay_harness(false);
    let second = DOCUMENT.replace("caption 1", "caption 2");
    let [first_packets, second_packets] =
        packets(&[(DOCUMENT, seconds(1)), (&second, seconds(3))], 100)
            .try_into()
            .unwrap();
    let keep_alive = {
        let mut packet = gst::Buffer::new_rtp_with_sizes(4, 0, 0).unwrap();
        {
            let mut rtp =
                gst_rtp::RTPBuffer::from_buffer_writable(packet.get_mut().unwrap()).unwrap();
            rtp.set_marker(true);
            rtp.set_timestamp(2 * 90_000);
            rtp.payload_mut().unwrap().copy_from_slice(&[0, 0, 0, 0]);
        }
        packet
    };

    let stream = [first_packets, vec![keep_alive], second_packets].concat();
    for (seq, packet) in (0..).zip(stream) {
        h.push(with_seq(packet, seq)).unwrap();
    }

    assert_eq!(h.buffers_received(), 2);
    assert_eq!(text_of(&h.pull().unwrap()), DOCUMENT);
    assert_eq!(text_of(&h.pull().unwrap()), second);
}

/// EBU LIST's documents are timed by a dur on their body alone, which
/// ttmlparse ignores. With ttmlparse-compatible, each one shows for its 10 s from
/// its own arrival, a second apart.
#[test]
#[ignore = "needs scripts/fetch-ebu-captures.sh"]
fn ttmlparse_shows_each_ebu_list_document_for_its_duration() {
    init();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/ebu/ttmlRTP_singlePacketDocs.pcap"
    );
    let capture = std::fs::read(path).unwrap();
    let mut h = Harness::new_parse(
        "pcapparse ts-offset=0 caps=\"application/x-rtp,media=application,clock-rate=1000,encoding-name=TTML+XML\" \
         ! rtpttmldepay ! ttmlparse",
    );
    h.set_src_caps_str("raw/x-pcap");
    h.play();

    h.push(gst::Buffer::from_slice(capture)).unwrap();
    h.push_event(gst::event::Eos::new());

    let shown: Vec<_> = (0..h.buffers_in_queue())
        .map(|_| {
            let out = h.pull().unwrap();
            (out.pts().unwrap(), out.duration().unwrap())
        })
        .collect();
    assert_eq!(shown.len(), 4, "{shown:?}");
    for (index, (start, duration)) in shown.iter().enumerate() {
        // The rewritten times are in whole milliseconds.
        let ten_seconds = gst::ClockTime::from_seconds(10);
        assert!(
            duration.nseconds().abs_diff(ten_seconds.nseconds()) <= 1_000_000,
            "{shown:?}"
        );
        if index > 0 {
            let gap = *start - shown[index - 1].0;
            assert!(
                (gst::ClockTime::from_mseconds(990)..gst::ClockTime::from_mseconds(1010))
                    .contains(&gap),
                "{shown:?}"
            );
        }
    }
}

/// A small deterministic random number generator (xorshift64), so the
/// garbage below is the same on every run.
struct Xorshift(u64);

impl Xorshift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// An RTP packet with the given payload, sequence number, timestamp and
/// marker bit.
fn rtp_packet(payload: &[u8], seq: u16, timestamp: u32, marker: bool) -> gst::Buffer {
    let mut packet = gst::Buffer::new_rtp_with_sizes(payload.len() as u32, 0, 0).unwrap();
    {
        let mut rtp = gst_rtp::RTPBuffer::from_buffer_writable(packet.get_mut().unwrap()).unwrap();
        rtp.set_seq(seq);
        rtp.set_timestamp(timestamp);
        rtp.set_marker(marker);
        rtp.payload_mut().unwrap().copy_from_slice(payload);
    }
    packet
}

/// Random payloads, and valid payload headers around documents that are
/// truncated or have bytes changed, with and without the ttmlparse rewrite.
/// The depayloader may drop them, but must never panic or stop the stream.
#[test]
fn depay_survives_garbage() {
    init();
    let mut random = Xorshift(0x2110_0043);

    for ttmlparse_compatible in [true, false] {
        let mut h = depay_harness(ttmlparse_compatible);
        let mut seq: u16 = 0;
        for round in 0..4000u32 {
            let payload = if round % 2 == 0 {
                let len = random.below(1500) as usize;
                (0..len).map(|_| random.next() as u8).collect::<Vec<u8>>()
            } else {
                let mut document = DOCUMENT.as_bytes().to_vec();
                if random.below(2) == 0 {
                    document.truncate(random.below(document.len() as u64) as usize);
                } else {
                    for _ in 0..1 + random.below(8) {
                        let at = random.below(document.len() as u64) as usize;
                        document[at] = random.next() as u8;
                    }
                }
                let mut payload = vec![0, 0];
                payload.extend_from_slice(&(document.len() as u16).to_be_bytes());
                payload.extend_from_slice(&document);
                payload
            };
            seq = if random.below(20) == 0 {
                seq.wrapping_add(random.below(100) as u16)
            } else {
                seq.wrapping_add(1)
            };
            let timestamp = random.next() as u32;
            let marker = random.below(3) != 0;

            let result = h.push(rtp_packet(&payload, seq, timestamp, marker));

            assert!(result.is_ok(), "round {round}: {result:?}");
            while h.try_pull().is_some() {}
        }
    }
}

/// Random documents of up to 20,000 bytes, mixing one-, two-, three- and
/// four-byte UTF-8 characters, at random MTUs: each comes back from the
/// depayloader exactly as the payloader was given it.
#[test]
fn random_documents_survive_a_round_trip_at_any_mtu() {
    init();
    let mut random = Xorshift(0x8759);
    let alphabet = [
        'a',
        'Z',
        '<',
        '&',
        'é',
        'ü',
        'ب',
        '字',
        'こ',
        '🎬',
        '\u{10FFFF}',
    ];

    for round in 0..200u64 {
        let mtu = 60 + random.below(1440);
        let mut h = Harness::new_parse(&format!(
            "rtpttmlpay mtu={mtu} ! rtpttmldepay ttmlparse-compatible=false"
        ));
        h.set_src_caps(ttml_caps());
        h.play();
        let len = 1 + random.below(5000) as usize;
        let document: String = (0..len)
            .map(|_| alphabet[random.below(alphabet.len() as u64) as usize])
            .collect();

        h.push(document_buffer(&document, seconds(round))).unwrap();

        assert_eq!(h.buffers_received(), 1, "round {round}, MTU {mtu}");
        assert_eq!(
            text_of(&h.pull().unwrap()),
            document,
            "round {round}, MTU {mtu}"
        );
    }
}

/// A sender that never sets the marker bit must not grow the depayloader's
/// memory without bound. Past 8 MiB the document is dropped, and the next
/// one after a marker bit comes out.
#[test]
fn depay_drops_a_document_that_grows_past_its_limit() {
    init();
    let mut h = depay_harness(false);
    let chunk = vec![b'x'; 1400];
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&(chunk.len() as u16).to_be_bytes());
    payload.extend_from_slice(&chunk);
    let packets_past_limit = (8 * 1024 * 1024) / chunk.len() + 10;
    let mut seq = 0u16;

    for _ in 0..packets_past_limit {
        h.push(rtp_packet(&payload, seq, 90_000, false)).unwrap();
        seq = seq.wrapping_add(1);
    }
    h.push(rtp_packet(&payload, seq, 90_000, true)).unwrap();
    let mut document = vec![0, 0];
    document.extend_from_slice(&(DOCUMENT.len() as u16).to_be_bytes());
    document.extend_from_slice(DOCUMENT.as_bytes());
    h.push(rtp_packet(&document, seq.wrapping_add(1), 180_000, true))
        .unwrap();

    assert_eq!(h.buffers_received(), 1);
    assert_eq!(text_of(&h.pull().unwrap()), DOCUMENT);
}
