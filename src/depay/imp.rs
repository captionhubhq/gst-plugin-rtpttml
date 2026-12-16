// Copyright (C) 2026 CaptionHub Ltd
// SPDX-License-Identifier: MIT

/**
 * SECTION:element-rtpttmldepay
 * @see_also: rtpttmlpay, ttmlparse
 *
 * Reassembles TTML documents from RTP packets as defined in RFC 8759, the
 * payload format SMPTE ST 2110-43 uses for captions.
 *
 * Each document comes out as one `application/ttml+xml` buffer with the
 * RTP timestamp of its packets as PTS. A document whose packets were lost
 * is dropped.
 *
 * RFC 8759 makes the document's media times relative to that timestamp.
 * With #rtpttmldepay:ttmlparse-compatible (the default) the depayloader rewrites
 * each document so that #ttmlparse shows it when the sender meant it to.
 * ttmlparse takes the times as absolute and ignores `dur`, so the depayloader
 * adds the PTS to every `begin` and `end`, and turns a `dur` without an `end`
 * into an `end`. ttmlparse also skips a document without an XML declaration
 * or with a prefixed root element, as in EBU-TT, so it adds the declaration
 * and unprefixes the root.
 *
 * ## Example pipeline
 * |[
 * gst-launch-1.0 udpsrc address=239.10.0.1 port=5004 caps="application/x-rtp,media=application,clock-rate=90000,encoding-name=TTML+XML" ! rtpjitterbuffer ! rtpttmldepay ! ttmlparse ! ttmlrender name=render ! videoconvert ! autovideosink videotestsrc ! render.
 * ]|
 *
 * Since: 0.1.0
 */
use std::sync::{LazyLock, Mutex};

use gst::{glib, subclass::prelude::*};
use gst_rtp::{prelude::*, subclass::prelude::*};

use crate::{framing, timing};

/// Reserved (16 bits) and Length (16 bits), RFC 8759 section 4.
const PAYLOAD_HEADER_BYTES: usize = 4;

/// The longest document the depayloader reassembles. Without a limit, a
/// sender that never sets the marker bit would grow it without bound. Text
/// documents are a few kilobytes, but IMSC's image profile can embed
/// pictures, so the limit is generous.
const MAX_DOCUMENT_BYTES: usize = 8 * 1024 * 1024;

static CAT: LazyLock<gst::DebugCategory> = LazyLock::new(|| {
    gst::DebugCategory::new(
        "rtpttmldepay",
        gst::DebugColorFlags::empty(),
        Some("RTP TTML Depayloader"),
    )
});

#[derive(Clone, Copy)]
struct Settings {
    ttmlparse_compatible: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ttmlparse_compatible: true,
        }
    }
}

/// A document whose last packet has not arrived yet.
struct Pending {
    timestamp: u32,
    pts: Option<gst::ClockTime>,
    data: Vec<u8>,
}

#[derive(Default)]
struct State {
    pending: Option<Pending>,
    seen_packet: bool,
    last_seq: Option<u16>,
    /// Packets were lost. RFC 8759 has no start-of-document flag, so the
    /// next document start is the packet after the next marker bit.
    resyncing: bool,
}

#[derive(Default)]
pub struct RtpTtmlDepay {
    settings: Mutex<Settings>,
    state: Mutex<State>,
}

#[glib::object_subclass]
impl ObjectSubclass for RtpTtmlDepay {
    const NAME: &'static str = "GstRtpTtmlDepay";
    type Type = super::RtpTtmlDepay;
    type ParentType = gst_rtp::RTPBaseDepayload;
}

impl ObjectImpl for RtpTtmlDepay {
    fn properties() -> &'static [glib::ParamSpec] {
        static PROPERTIES: LazyLock<Vec<glib::ParamSpec>> = LazyLock::new(|| {
            vec![
                glib::ParamSpecBoolean::builder("ttmlparse-compatible")
                    .nick("ttmlparse compatible")
                    .blurb(
                        "Rewrite each document for ttmlparse: add the buffer PTS to its begin \
                         and end times, turn a dur into an end, and add an XML declaration \
                         and an unprefixed root element where they are missing. Off, the \
                         document goes out as sent, with its times relative to the PTS as \
                         in RFC 8759",
                    )
                    .default_value(Settings::default().ttmlparse_compatible)
                    .mutable_ready()
                    .build(),
            ]
        });

        PROPERTIES.as_ref()
    }

    fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
        match pspec.name() {
            "ttmlparse-compatible" => {
                self.settings.lock().unwrap().ttmlparse_compatible = value.get().unwrap();
            }
            _ => unimplemented!(),
        }
    }

    fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
        match pspec.name() {
            "ttmlparse-compatible" => self
                .settings
                .lock()
                .unwrap()
                .ttmlparse_compatible
                .to_value(),
            _ => unimplemented!(),
        }
    }
}

impl GstObjectImpl for RtpTtmlDepay {}

impl ElementImpl for RtpTtmlDepay {
    fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
        static ELEMENT_METADATA: LazyLock<gst::subclass::ElementMetadata> = LazyLock::new(|| {
            gst::subclass::ElementMetadata::new(
                "RTP TTML Depayloader (SMPTE ST 2110-43)",
                "Codec/Depayloader/Network/RTP",
                "Depayload TTML documents from RTP packets (RFC 8759, SMPTE ST 2110-43)",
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
                &gst::Caps::builder("application/x-rtp")
                    .field("media", gst::List::new(["application", "text"]))
                    .field("clock-rate", gst::IntRange::new(1, i32::MAX))
                    .field("encoding-name", "TTML+XML")
                    .build(),
            )
            .unwrap();

            let src_pad_template = gst::PadTemplate::new(
                "src",
                gst::PadDirection::Src,
                gst::PadPresence::Always,
                &gst::Caps::builder("application/ttml+xml").build(),
            )
            .unwrap();

            vec![src_pad_template, sink_pad_template]
        });

        PAD_TEMPLATES.as_ref()
    }

    fn change_state(
        &self,
        transition: gst::StateChange,
    ) -> Result<gst::StateChangeSuccess, gst::StateChangeError> {
        if matches!(transition, gst::StateChange::ReadyToPaused) {
            self.reset();
        }

        let ret = self.parent_change_state(transition);

        if matches!(transition, gst::StateChange::PausedToReady) {
            self.reset();
        }

        ret
    }
}

impl RTPBaseDepayloadImpl for RtpTtmlDepay {
    fn set_caps(&self, _caps: &gst::Caps) -> Result<(), gst::LoggableError> {
        let element = self.obj();
        let src_pad = element.src_pad();
        let caps = src_pad.pad_template_caps();
        src_pad.push_event(gst::event::Caps::new(&caps));

        Ok(())
    }

    fn handle_event(&self, event: gst::Event) -> bool {
        if matches!(
            event.view(),
            gst::EventView::Eos(_) | gst::EventView::FlushStop(_)
        ) {
            self.reset();
        }

        self.parent_handle_event(event)
    }

    fn packet_lost(&self, event: &gst::EventRef) -> bool {
        self.lose_packets("packet loss");

        self.parent_packet_lost(event)
    }

    fn process_rtp_packet(
        &self,
        rtp: &gst_rtp::RTPBuffer<gst_rtp::rtp_buffer::Readable>,
    ) -> Option<gst::Buffer> {
        // The base class marks a packet discontinuous after a gap in the
        // sequence numbers, and also when the SSRC changes. Some senders,
        // such as BBC R&D's rtpTTML
        // (<https://github.com/bbc/rd-apmm-python-lib-rtpTTML>), give every
        // packet a new SSRC. RFC 8759 joins a document's packets by timestamp
        // and consecutive sequence numbers, so only a gap loses packets.
        let is_discont = rtp.buffer().flags().contains(gst::BufferFlags::DISCONT);
        let (seen_packet, follows_last_packet) = {
            let state = self.state.lock().unwrap();
            let follows = state
                .last_seq
                .is_some_and(|last| rtp.seq() == last.wrapping_add(1));
            (state.seen_packet, follows)
        };
        if is_discont && seen_packet && !follows_last_packet {
            self.lose_packets("discontinuity");
        }

        let user_data = match user_data_words(rtp.payload().unwrap_or(&[])) {
            Ok(user_data) => user_data,
            Err(problem) => {
                gst::warning!(
                    CAT,
                    imp = self,
                    "Dropping packet {} with a bad payload header: {problem}",
                    rtp.seq()
                );
                self.lose_packets("bad packet");
                return None;
            }
        };

        let timestamp = rtp.timestamp();
        let mut state = self.state.lock().unwrap();
        state.seen_packet = true;
        state.last_seq = Some(rtp.seq());

        if state.resyncing {
            gst::log!(
                CAT,
                imp = self,
                "Skipping packet {} with timestamp {timestamp} after packet loss",
                rtp.seq()
            );
            state.resyncing = !rtp.is_marker();
            return None;
        }

        match &mut state.pending {
            Some(pending)
                if pending.timestamp == timestamp
                    && pending.data.len() + user_data.len() > MAX_DOCUMENT_BYTES =>
            {
                gst::warning!(
                    CAT,
                    imp = self,
                    "Dropping document with timestamp {timestamp}: longer than {MAX_DOCUMENT_BYTES} bytes"
                );
                state.pending = None;
                state.resyncing = !rtp.is_marker();
                return None;
            }
            Some(pending) if pending.timestamp == timestamp => {
                pending.data.extend_from_slice(user_data);
            }
            pending => {
                if let Some(incomplete) = pending.take() {
                    gst::warning!(
                        CAT,
                        imp = self,
                        "Dropping incomplete document with timestamp {}: timestamp changed to {timestamp} before its last packet",
                        incomplete.timestamp
                    );
                }
                // rtpjitterbuffer sets the PTS from the RTP timestamp.
                // Without one, as straight after udpsrc or pcapparse, a
                // packet has only its arrival time as DTS.
                let pts = rtp.buffer().pts().or(rtp.buffer().dts());
                *pending = Some(Pending {
                    timestamp,
                    pts,
                    data: user_data.to_vec(),
                });
            }
        }

        if !rtp.is_marker() {
            return None;
        }

        let document = state.pending.take().unwrap();
        drop(state);

        self.finish_document(document)
    }
}

impl RtpTtmlDepay {
    fn reset(&self) {
        *self.state.lock().unwrap() = State::default();
    }

    /// Drops whatever was being reassembled and waits for the next marker
    /// bit before taking a packet as the start of a document again.
    fn lose_packets(&self, reason: &str) {
        let mut state = self.state.lock().unwrap();
        state.resyncing = true;
        if let Some(pending) = state.pending.take() {
            gst::warning!(
                CAT,
                imp = self,
                "Dropping incomplete document with timestamp {} after {reason}",
                pending.timestamp
            );
        } else {
            gst::debug!(CAT, imp = self, "Waiting for a marker bit after {reason}");
        }
    }

    fn finish_document(&self, document: Pending) -> Option<gst::Buffer> {
        if document.data.is_empty() {
            gst::warning!(
                CAT,
                imp = self,
                "Dropping empty document with timestamp {}",
                document.timestamp
            );
            return None;
        }

        let ttmlparse_compatible = self.settings.lock().unwrap().ttmlparse_compatible;
        let (data, duration) = if ttmlparse_compatible {
            let offset = document.pts.unwrap_or(gst::ClockTime::ZERO);
            let readable = timing::shift_times(&document.data, offset).and_then(|shifted| {
                Ok((
                    framing::frame_for_ttmlparse(&shifted.document)?,
                    shifted.end,
                ))
            });
            match readable {
                Ok((data, end)) => {
                    let duration = end.and_then(|end| end.checked_sub(offset));
                    (data, duration)
                }
                Err(err) => {
                    gst::warning!(
                        CAT,
                        imp = self,
                        "Dropping document with timestamp {}: {err}",
                        document.timestamp
                    );
                    return None;
                }
            }
        } else {
            (document.data, None)
        };

        gst::log!(
            CAT,
            imp = self,
            "Document with timestamp {} at {:?}, {} bytes",
            document.timestamp,
            document.pts,
            data.len()
        );

        let mut buffer = gst::Buffer::from_mut_slice(data);
        {
            let buffer = buffer.get_mut().unwrap();
            buffer.set_pts(document.pts);
            buffer.set_duration(duration);
        }

        Some(buffer)
    }
}

/// The User Data Words of a payload, or what is wrong with its header. A
/// sender that leaves out the 16-bit Reserved field before the Length shows
/// as a Length made of the document's first two bytes.
fn user_data_words(payload: &[u8]) -> Result<&[u8], String> {
    let (header, user_data) = payload
        .split_at_checked(PAYLOAD_HEADER_BYTES)
        .ok_or_else(|| format!("{} bytes, shorter than the 4-byte header", payload.len()))?;
    let length = usize::from(u16::from_be_bytes([header[2], header[3]]));

    user_data.get(..length).ok_or_else(|| {
        format!(
            "Length {length}, but only {} bytes follow the header",
            user_data.len()
        )
    })
}
