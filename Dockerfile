# Copyright (C) 2026 CaptionHub Ltd
# SPDX-License-Identifier: MIT
#
# rtpttml-send and rtpttml-recv, for testing one side of an SMPTE ST 2110-43 caption
# flow without building anything. They run on Ubuntu 24.04's GStreamer, with
# rtpttmlpay and rtpttmldepay built in.
#
#   docker build -t rtpttml .
#   docker run --rm --network host rtpttml rtpttml-recv 239.10.0.1 5004

FROM ubuntu:24.04 AS build
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl build-essential pkg-config \
      libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
    && rm -rf /var/lib/apt/lists/*
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.92
WORKDIR /src
COPY . .
RUN /root/.cargo/bin/cargo build --release --examples

FROM ubuntu:24.04
RUN apt-get update && apt-get install -y --no-install-recommends \
      gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/examples/rtpttml-send /src/target/release/examples/rtpttml-recv /usr/local/bin/
WORKDIR /work
CMD ["rtpttml-recv"]
