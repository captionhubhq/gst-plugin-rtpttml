#!/usr/bin/env bash
# Copyright (C) 2026 CaptionHub Ltd
# SPDX-License-Identifier: MIT
#
# Downloads the three TTML over RTP captures from EBU LIST's test suite
# (https://github.com/ebu/pi-list) into tests/data/ebu/, for the ignored
# tests that read them: cargo test -- --include-ignored
#
# Another implementation of RFC 8759 made these captures, so they check
# rtpttmldepay against more than our own reading of the RFC. They are
# GPL-3.0, so this repository downloads them instead of keeping a copy.
set -euo pipefail

EBU_COMMIT=ce5799a351e7f3796b58b10a69c5af6f5a97587f
DIR="$(cd "$(dirname "$0")/.." && pwd)/tests/data/ebu"
mkdir -p "$DIR"

for name in ttmlRTP_singlePacketDocs ttmlRTP_fourPacketDocs ttmlRTP-invalid-clock-timing; do
  [ -s "$DIR/$name.pcap" ] || curl -sfL -o "$DIR/$name.pcap" \
    "https://raw.githubusercontent.com/ebu/pi-list/$EBU_COMMIT/js/tests/pcaps/$name.pcap"
done
