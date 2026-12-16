#!/usr/bin/env bash
# Copyright (C) 2026 CaptionHub Ltd
# SPDX-License-Identifier: MIT
#
# Plays one SMPTE ST 2110-43 caption flow (one language) over a picture.
#
#   examples/rtpttml-play.sh 239.10.0.1 5004 [interface-ip]   a live multicast flow
#   examples/rtpttml-play.sh capture.pcap                     a capture (classic pcap, not pcapng)
#
# Environment:
#   LATENCY   jitter buffer latency in ms (default 200)
#   VIDEO     the picture, a pipeline fragment ending in raw video
#             (default: videotestsrc; or, for example, a receiver for a 2110-20 flow)
#   FRAMES    write PNG frames at two per second into this directory instead
#             of opening a window; for a capture, DURATION seconds of them
#   DURATION  seconds of test picture when replaying a capture (default 12)
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
TARGET="$HERE/target"
for build in release debug; do
  if [ -f "$TARGET/$build/libgstrtpttml.dylib" ] || [ -f "$TARGET/$build/libgstrtpttml.so" ]; then
    export GST_PLUGIN_PATH="$TARGET/$build${GST_PLUGIN_PATH:+:$GST_PLUGIN_PATH}"
    break
  fi
done

LATENCY=${LATENCY:-200}
DURATION=${DURATION:-12}
CAPS="application/x-rtp,media=application,clock-rate=90000,encoding-name=TTML+XML"

if [ $# -eq 0 ]; then
  sed -n '2,13p' "$0"
  exit 1
fi

if [ -f "$1" ]; then
  SOURCE="filesrc location=$1 ! pcapparse caps=$CAPS"
  VIDEO=${VIDEO:-"videotestsrc pattern=blue num-buffers=$((DURATION * 25)) ! video/x-raw,width=1280,height=720,framerate=25/1"}
else
  IFACE=${3:+multicast-iface=$3}
  SOURCE="udpsrc address=$1 port=$2 $IFACE caps=$CAPS"
  VIDEO=${VIDEO:-"videotestsrc is-live=true pattern=blue ! video/x-raw,width=1280,height=720,framerate=25/1"}
fi

if [ -n "${FRAMES:-}" ]; then
  mkdir -p "$FRAMES"
  SINK="videorate ! video/x-raw,framerate=2/1 ! pngenc ! multifilesink location=$FRAMES/t%03d.png"
else
  SINK="autovideosink"
fi

exec gst-launch-1.0 \
  $SOURCE ! rtpjitterbuffer latency="$LATENCY" ! rtpttmldepay ! ttmlparse ! render.text_sink \
  $VIDEO ! render.video_sink \
  ttmlrender name=render ! videoconvert ! $SINK
