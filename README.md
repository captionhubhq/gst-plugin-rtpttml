# gst-plugin-rtpttml: 2110-43 captions in GStreamer

GStreamer elements that send and receive captions as SMPTE ST 2110-43
flows.

2110-43 carries captions and subtitles on a broadcast IP network
as TTML documents over RTP, in the payload format of
[RFC 8759](https://www.rfc-editor.org/rfc/rfc8759.html).

## The elements

### `rtpttmlpay`

Takes `application/ttml+xml` buffers in, one TTML document each. RTP packets
come out: one or more per document, split at character boundaries to fit the
MTU, with the marker bit on the last.

**Timestamp:** Each document's RTP timestamp comes from its buffer's PTS, and
RFC 8759 times the document from it. Input needs timestamps (note that `filesrc`
and `multifilesrc` set no timestamps).

### `rtpttmldepay`

RTP packets in. One `application/ttml+xml` buffer per document out, with
the packets' RTP timestamp as PTS.

The **`ttmlparse-compatible`** option (default on) rewrites each document so
that `ttmlparse` shows it when the sender meant it to. `ttmlparse` takes the
times as absolute, ignores `dur`, and outputs nothing for a document without an
XML declaration or with a prefixed root element, such as EBU-TT's `<tt:tt>`
(GStreamer 1.24).

The rewrite adds the PTS to every `begin` and `end`, turns a `dur` without an
`end` into an `end`, adds the declaration and unprefixes the root. It also sets
the buffer duration to the latest `end`. Turn it off to get each document
exactly as sent, with its times relative to the PTS as in RFC 8759.

### Pipelines

Show one language of a 2110-43 flow over a test picture:

```
udpsrc address=239.10.0.1 port=5004
    caps="application/x-rtp,media=application,clock-rate=90000,encoding-name=TTML+XML"
  ! rtpjitterbuffer ! rtpttmldepay ! ttmlparse ! render.text_sink
videotestsrc ! render.video_sink
ttmlrender name=render ! videoconvert ! autovideosink
```
