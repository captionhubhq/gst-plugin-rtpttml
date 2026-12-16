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
