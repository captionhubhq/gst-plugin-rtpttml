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
