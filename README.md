# chirp-rs

A Rust port of [CHIRP](https://chirpmyradio.com), the radio programming tool,
aiming at a native [COSMIC](https://system76.com/cosmic) desktop app for Linux.

Status: **milestone 2**. The core library, the Baofeng UV-9R family driver, a
command-line tool (`rchirp`) and a first COSMIC desktop app all work. The
radio logic is kept separate from any UI, so more frontends can be added; see
[ARCHITECTURE.md](ARCHITECTURE.md).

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

## COSMIC app

```sh
# build dependencies (Debian/Ubuntu/Pop!_OS)
sudo apt install libxkbcommon-dev libwayland-dev libudev-dev libinput-dev pkg-config
cargo run --release -p chirp-cosmic            # or: ... -p chirp-cosmic -- radio.img
```

Click **Radio** to download from or upload to a radio. Click a channel to edit
it in the side panel; dropdowns offer only what the radio supports, and
invalid input is refused with a reason. Shortcuts: Ctrl+O open, Ctrl+S save,
Ctrl+Shift+S save as, Ctrl+Z undo, Ctrl+Shift+Z / Ctrl+Y redo. CSV import and
export are in the File menu. Set `CHIRP_DEBUG=1` to log UI messages.

## Command line

```sh
cargo build --release                              # builds the CLI, not the GUI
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
  chirp-session  frontend-agnostic app layer: open/save, undo, table, clone jobs
  chirp-cli      the `rchirp` binary          (frontend)
  chirp-cosmic   the COSMIC desktop app       (frontend)
tools/
  check-isolation.sh  CI guard: no UI toolkit below the frontends
  refdump.py          dumps channels with Python CHIRP, for reference data
```

Frontends only depend on `chirp-session`. A plain `cargo build`/`cargo test`
skips the GUI, so the core builds without desktop libraries installed.

## Testing

`cargo test` checks that the driver decodes CHIRP's own test images exactly
the way Python CHIRP does, channel for channel. It also checks that every
channel survives a write/read round trip, and runs a full download and upload
against an emulated radio, including the calibration-protection rule. The
session tests cover editing, undo/redo, CSV round trips, and background jobs
with progress and cancellation.

## Roadmap

1. ~~Core + UV-9R driver + CLI~~
2. ~~COSMIC app: channel table, editor, download/upload with progress, port picker~~
   (next: multi-select, copy/paste, drag to reorder)
3. Radio settings (squelch, VOX, display, ...) via a generic settings tree
4. More drivers (UV-5R family, Quansheng UV-K5, ...) ported from CHIRP
5. Flatpak packaging

## License

GPL-3.0-or-later. Drivers are ported from CHIRP (GPL), and the credit for
reverse-engineering these radios goes to the CHIRP authors, in particular
Jim Unroe KC9HI for the Baofeng drivers.
