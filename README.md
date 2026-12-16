# gst-plugin-rtpttml: 2110-43 captions in GStreamer

![rtpttml-send writes its SDP to flow.sdp on the left, and rtpttml-recv reads it and prints the French test captions as they arrive on the right](docs/rtpttml-send-recv.gif)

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

## Testing a 2110-43 sender or receiver

The Docker image holds two test tools, `rtpttml-recv` and `rtpttml-send`.

```sh
docker build -t rtpttml .
```

To see what a 2110-43 sender sends, give `rtpttml-recv` its SDP file, or its
multicast group and port:

```sh
docker run --rm --network host -v $PWD:/work rtpttml rtpttml-recv flow.sdp
docker run --rm --network host rtpttml rtpttml-recv 239.10.0.1 5004
```

It prints each document as it arrives:

```
Listening on 239.10.0.1:5004 at 90000 Hz
    0       0.067 s     734 bytes  en     Test caption 2 & <ünïcode> / こんばんは مساء الخير ދިވެހި
    1       1.067 s     734 bytes  en     Test caption 3 & <ünïcode> / こんばんは مساء الخير ދިވެހި
```

To test a 2110-43 receiver, send test captions with `rtpttml-send`. It also
writes the SDP file to set the receiver up with:

```sh
docker run --rm --network host -v $PWD:/work rtpttml \
  env SDP_FILE=flow.sdp SOURCE_ADDRESS=192.168.1.10 INTERFACE=eth0 rtpttml-send 239.10.0.1 5004
```

`rtpttml-send` sends a numbered caption every second, in the language
`LANGUAGE` names, until stopped. Each has
"& <ünïcode>" and a line in Japanese, Arabic and Dhivehi. Give TTML files after
the port to send those instead, one a second. It writes the flow's SDP, with
the language as `a=lang`, to `SDP_FILE`, or to STDOUT.

```sh
SDP_FILE=flow.sdp SOURCE_ADDRESS=192.168.1.10 INTERFACE=eth0 \
  cargo run --example rtpttml-send -- 239.10.0.1 5004
```

| Variable | Default | What it sets |
| --- | --- | --- |
| `INTERVAL_MS` | `1000` | Time between documents |
| `PT` | `96` | RTP payload type |
| `CLOCK_RATE` | `90000` | RTP clock rate |
| `CODECS` | `im3t` | The SDP's `codecs` parameter |
| `SDP_FILE` | standard output | Where the SDP goes |
| `SOURCE_ADDRESS` | | This host's address, for the SDP's origin and source filter |
| `INTERFACE` | | The network interface to send multicast from |
| `LANGUAGE` | `en` | The captions' language and the SDP's `a=lang`: `en`, `fr`, `de`, `es`, `nl`, `it`, `pt`, `ru`, `ar`, `hi`, `ja`, `ko` or `zh` |
| `CLOCK` | `local` | `tai` for RTP timestamps on PTP time |
| `TAI_UTC_OFFSET` | `37` | Seconds added to TAI when the kernel doesn't know them |

`rtpttml-recv` reads a sender's SDP file, or a group, port and clock rate. It
prints each document with its time, size, language and text, and a warning
for each packet that breaks RFC 8759. `DOCUMENTS=<dir>` saves each document,
and `INTERFACE` picks the network interface.

```sh
cargo run --example rtpttml-recv -- flow.sdp
cargo run --example rtpttml-recv -- 239.10.0.1 5004 90000
```


## Known limits

- **The payloader's RTP timestamps are on PTP time only when the pipeline
  is.** Like GStreamer's other RTP payloaders, it stamps a buffer with a
  random offset plus its running time. A 2110 receiver lines captions up with
  the picture by RTP timestamps on PTP time (SMPTE ST 2110-43 section 5.2).
  For those, run the pipeline on a TAI clock with base time 0 and
  `timestamp-offset=0`, as `rtpttml-send` does with `CLOCK=tai`.
  Without `CLOCK=tai`, its SDP says `a=ts-refclk:local`.
