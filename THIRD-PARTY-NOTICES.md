# Third-party notices

Kinodisc is licensed under the GNU GPL, version 3 or later (see `LICENSE`).
It also contains material from the projects below, used under their own
licenses.

## tsMuxeR

- Project: tsMuxeR, <https://github.com/justdan96/tsMuxer> (version 2.7.0).
- License: Apache License 2.0. A copy is in `LICENSES/Apache-2.0-tsMuxer.txt`.
- Copyright: the tsMuxeR authors and contributors.

The native AVCHD/Blu-ray muxer (`crates/kinodisc-hdmv/src/bdav.rs` and
`crates/kinodisc-hdmv/src/native.rs`) writes the same on-disc structures as
tsMuxeR. A PS4 plays tsMuxeR's AVCHD discs and refused the ones Kinodisc
1.2.5 wrote, so Kinodisc now follows tsMuxeR's output. Taken from tsMuxeR:

- the AVCHD index extension data ("IDEX" block of `index.bdmv`), copied
  byte for byte (`AVCHD_INDEX_EXTENSION`);
- the Selection Information Table section (`SIT_SECTION`), copied byte for
  byte;
- the layout of the PMT HDMV and AC-3 descriptors, of the clip info
  (ClipInfo, SequenceInfo, ProgramInfo, CPI with its EP map) and of the
  playlist AppInfoPlayList, following tsMuxeR's `tsPacket.cpp` and
  `blurayHelper.cpp`. Kinodisc's code is its own Rust implementation.

Kinodisc changed the material above: it is used inside a different program,
and the EP map is built from FFmpeg's output instead of tsMuxeR's own muxer.

The test fixtures `crates/kinodisc-hdmv/tests/fixtures/tsmuxer-avchd-*` are
files tsMuxeR 2.7.0 wrote (a 24-second test clip), kept to check that
Kinodisc's output matches them byte for byte.

## Inter

- Project: Inter, <https://github.com/rsms/inter>, taken from the npm package
  `@fontsource-variable/inter` 5.3.0.
- License: SIL Open Font License 1.1. A copy is in `LICENSES/OFL-1.1-Inter.txt`.
- Copyright: 2016 The Inter Project Authors.

The typeface of the modern interface (1.3.7). The font files are shipped
unchanged inside the application, so that the interface has the same sizes on
every system.
