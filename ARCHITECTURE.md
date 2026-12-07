# Architecture

chirp-rs is split so that any number of frontends can sit on the same
radio logic without the logic knowing about any UI toolkit.

```
  frontends     chirp-cli (rchirp)    chirp-cosmic    (future: GTK, TUI, web, ...)
                        \                  |                 /
  application              ---------  chirp-session  ---------
                                           |
  radio logic              chirp-drivers ──┴── chirp-core
```

## Layers

| Crate | Knows about | Must not know about |
|---|---|---|
| `chirp-core` | memory model, `.img` format, CSV, `Radio`/`Transport` traits, serial ports | drivers, sessions, UIs |
| `chirp-drivers` | radio protocols and memory maps (ported from CHIRP) | sessions, UIs |
| `chirp-session` | open/save, undo/redo, table columns as text, background clone jobs | any UI toolkit or async runtime |
| frontends | their toolkit, plus `chirp-session` | `chirp-core`/`chirp-drivers` directly |

## Rules

1. **No UI toolkit below the frontends.** `chirp-core`, `chirp-drivers` and
   `chirp-session` never depend on libcosmic, iced, winit, gtk, qt, egui,
   ratatui, etc.
2. **Frontends depend on `chirp-session` only.** Everything they need is
   re-exported from it (`Memory`, `Column`, `CloneJob`, `models()`,
   `serial_ports()`, ...).
3. **No async runtime in the shared crates.** Clone jobs run on a plain
   thread and report over `std::sync::mpsc`. Each frontend bridges that into
   its own event loop: the CLI blocks on `CloneJob::wait`, and the COSMIC app
   forwards events into an iced stream in `chirp-cosmic/src/bridge.rs`.
4. **Frontends render strings and send strings back.** `Column::display`,
   `Column::choices` and `Session::edit_cell` do formatting, parsing and
   validation once, so every frontend behaves the same.

`tools/check-isolation.sh` enforces rules 1 and 2 in CI.

## Adding a frontend

1. Create `crates/chirp-<name>` and depend on `chirp-session` only.
2. Show `Session::rows()` as a table with `Session::columns()` as headers.
3. Edit with `Session::edit_cell(location, column, text)`; offer
   `Session::choices(column)` as a dropdown where it returns `Some`.
4. Run `CloneJob::download` / `CloneJob::upload`, then feed `JobEvent`s into
   your event loop (or call `wait` if blocking is fine).
5. Add the crate to the workspace `members` (not `default-members` if it
   needs system libraries), and to the frontend list in
   `tools/check-isolation.sh`.

## Adding a radio driver

Port the CHIRP driver into `chirp-drivers`, implement `chirp_core::Radio`,
and add its `ModelInfo` to `chirp_drivers::models()`. Generate reference data
with `tools/refdump.py` from CHIRP's test image and add a compatibility test
like `crates/chirp-drivers/tests/compat.rs`. All frontends pick the new
driver up automatically.
