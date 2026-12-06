# chirp-rs

A Rust port of [CHIRP](https://chirpmyradio.com), the radio programming tool,
aiming at a native [COSMIC](https://system76.com/cosmic) desktop app for Linux.

Status: **milestone 1**, which covers the core library, the Baofeng UV-9R family
driver and a command-line tool (`rchirp`). The COSMIC GUI comes next.

## Supported radios

Ported from CHIRP's `baofeng_wp970i.py` driver:

| Model | Notes |
|---|---|
| Baofeng UV-9R | also UV-9R Plus, UV-9R+, UV-S9 Plus |
| Baofeng BF-A58 | also UV-9R Pro, Rugged RH5X |
| Baofeng UV-82WP, GT-3WP, WP970I, UV-9G | |
| Baofeng BF-A58S, UV-S9X3, 5RX | tri-band, High/Low power |
| Retevis RT6 | |

Images are fully interchangeable with Python CHIRP. `.img` files written by
`rchirp` open in CHIRP and vice versa, and CSV exports use CHIRP's column format.

## Usage

```sh
cargo build --release
./target/release/rchirp ports                       # find the cable, e.g. /dev/ttyUSB0
./target/release/rchirp download -p /dev/ttyUSB0 -m "UV-9R Plus" -o radio.img
cp radio.img radio-original.img                     # keep an untouched backup!
./target/release/rchirp list radio.img
./target/release/rchirp set radio.img 10 --freq 145.725 --name PI3UTR \
      --duplex - --offset 0.6 --tmode Tone --rtone 77 --power Low --mode NFM
./target/release/rchirp export radio.img channels.csv  # edit in a spreadsheet...
./target/release/rchirp import radio.img channels.csv  # ...and bring it back
./target/release/rchirp upload -p /dev/ttyUSB0 radio.img
```

Your user needs access to the serial device (`sudo usermod -aG dialout $USER`,
then log in again).

Uploads only write the radio's calibration area when it already matches the
image, so an image from another radio can't overwrite this radio's
calibration. CHIRP has the same safeguard.

## Layout

```
crates/
  chirp-core     memory model, .img format, CSV, Radio trait, serial transport
  chirp-drivers  radio drivers + an emulated Baofeng for protocol tests
  chirp-cli      the `rchirp` binary
tools/refdump.py dumps channels with Python CHIRP, to generate reference data
```

## Testing

`cargo test` checks that the driver decodes CHIRP's own test images exactly
the way Python CHIRP does, channel for channel. It also checks that every
channel survives a write/read round trip, and runs a full download and upload
against an emulated radio, including the calibration-protection rule.

## Roadmap

1. ~~Core + UV-9R driver + CLI~~
2. COSMIC app (libcosmic): channel table editor, download/upload with progress,
   serial port picker
3. Radio settings (squelch, VOX, display, ...) via a generic settings tree
4. More drivers (UV-5R family, Quansheng UV-K5, ...) ported from CHIRP
5. Flatpak packaging

## License

GPL-3.0-or-later. Drivers are ported from CHIRP (GPL), and the credit for
reverse-engineering these radios goes to the CHIRP authors, in particular
Jim Unroe KC9HI for the Baofeng drivers.
