# Contributing

Thank you for helping. This plugin is maintained by CaptionHub and is not
part of the GStreamer project.

## Reporting a problem

Open an issue on GitHub. When a sender or receiver doesn't work with these
elements, the most useful things to attach are:

- a capture of the flow, as a classic pcap (convert a pcapng with
  `editcap -F pcap`);
- the flow's SDP file;
- what `rtpttml-recv` printed, including any warnings;
- the GStreamer version, and the make and version of the other kit.

## Pull requests

Keep each pull request to one change, and say what it fixes or adds and
why. New behaviour needs a test. A capture from kit the tests don't cover
yet is welcome as test data, if you can share it under this repository's
licence.

Before opening one, run:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
scripts/fetch-ebu-captures.sh && cargo test -- --include-ignored
```

## Build

Needs Rust 1.92 or later and GStreamer 1.20 or later with `gstreamer-rtp`
development files (Homebrew's `gstreamer` package is enough on macOS).

```sh
cargo build --release
export GST_PLUGIN_PATH=$PWD/target/release
gst-inspect-1.0 rtpttmldepay
```

## Tests

```sh
cargo test
scripts/fetch-ebu-captures.sh && cargo test -- --include-ignored
```

The elements have been checked against two RFC 8759 implementations
besides their own. The tests replay a capture from each:

- `tests/data/bbc-rtpttml.pcap`: five documents sent by
  [BBC R&D's rtpTTML](https://github.com/bbc/rd-apmm-python-lib-rtpTTML) (2023)
  0.0.2, with a new SSRC on every packet, one document over five packets. BBC's
  receiver also reassembles what `rtpttmlpay` sends.
- [EBU LIST](https://github.com/ebu/pi-list)'s three TTML captures, ten documents in all, which
  `scripts/fetch-ebu-captures.sh` downloads. They are GPL-3.0, so this
  repository doesn't keep a copy, and their tests are ignored by default.
