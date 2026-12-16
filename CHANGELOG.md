# Changelog

## Unreleased

- `rtpttmlpay` and `rtpttmldepay`: TTML documents over RTP (RFC 8759), the
  payload format SMPTE ST 2110-43 uses for captions.
- `rtpttmldepay` keeps a document whose packets change SSRC, as BBC R&D's
  rtpTTML sends them. Only a gap in the sequence numbers drops a document.
- `rtpttml-send` and `rtpttml-recv` examples: a test sender with its SDP, and a
  receiver that prints each document, to test the other side of a flow.
- `rtpttmlpay` puts a `codecs` field in its caps (default `im3t`), so an SDP
  written from them has the `a=fmtp` line RFC 8759 requires, and warns once
  about input without timestamps.
- `rtpttmldepay`'s `ttmlparse-compatible` property (default on) rewrites each
  document for `ttmlparse`.
  It adds the PTS to `begin` and `end`, turns a `dur` into an `end`
  and adds an XML declaration and an unprefixed root where missing, as
  `ttmlparse` needs. Without a PTS on a packet, the depayloader times the
  document by arrival.
