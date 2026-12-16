# Changelog

## Unreleased

- `rtpttmlpay` and `rtpttmldepay`: TTML documents over RTP (RFC 8759), the
  payload format SMPTE ST 2110-43 uses for captions.
- `rtpttmldepay` keeps a document whose packets change SSRC, as BBC R&D's
  rtpTTML sends them. Only a gap in the sequence numbers drops a document.
- `rtpttmlpay` puts a `codecs` field in its caps (default `im3t`), so an SDP
  written from them has the `a=fmtp` line RFC 8759 requires, and warns once
  about input without timestamps.
