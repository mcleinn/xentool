# CLAUDE.md

## Build & test

```bash
cargo check        # type-check
cargo test         # run unit tests
cargo build        # debug build
cargo run -- help  # run the CLI
```

## Architecture

This is a Rust CLI (`src/main.rs`, binary `xentool`) for the Intuitive Instruments Exquis MPE controller and for Wooting analog keyboards (xenwooting use case).

Top-level (cross-device or pure tooling):
- `src/main.rs` — thin dispatcher: parses CLI, routes `.wtn` → Wooting backend, `.ltn` → openxen backend, `.xtn` → Exquis backend, holds the multi-device `cmd_list`/`cmd_geometries`/`cmd_geometry`.
- `src/cli.rs` — clap command definitions.
- `src/journal.rs` — the serve screen's log lines also go to the systemd journal (Linux; one non-blocking datagram per line from the screen thread, `SYSLOG_IDENTIFIER=xentool`; elsewhere nothing). Read with `journalctl --user -u xentool-openxen`.
- `src/boards.rs` — `xentool boards` (check / change the order of a keyboard's boards; `order`, `pin`, `unpin`). `BOARD_COLOURS` is the one palette (position → colour). Pure part: `parse_seen` (colours or positions as seen, left to right) → `plan_order` / `merge_pins` (new serial → board pinning, pins of absent modules kept unless their board is taken). The dialogue `run` is a state machine over three traits, tested with scripted answers: `Keyboard` (`ApiKeyboard`: a running `serve --api`, lights = LED overlay, order applied live through `POST /api/boards`; `DirectKeyboard`: openxen modules opened over HID when nothing serves), `Prompt` (`TerminalPrompt`: y / n / the order, timeout, Ctrl+C) and `PinStore` (`SettingsFile`: `openxen.boards`, one backup `settings.json.before-boards-<stamp>` per run). `Lights` is the guard that restores the lighting exactly once on every exit path (`restore_for`: serving → layout colours, else LEDs off). A backend with a fixed order is listed and lit, not reordered.
- `src/config.rs` — device config (devices.json) for multi-Exquis logical board names + board sync.
- `src/edit.rs` — web-based visual editor (rouille HTTP server, embedded HTML/JS via include_str!) for every layout kind (.xtn / .wtn / .otn / .ltn). Device agnostic: `Editor` (open / geometry / save / import; the HTTP handlers and the tests use it) takes the keyboard from `geometry::layout_geometry(LayoutKind::of_path(file), boards)` and hands the page one description (`GeometryDto`: boards → keys with lattice position and optional keycap outline, orientation, directions). No keyboard is named in `edit.rs` or in the page; a further keyboard is a `LayoutKind` plus an arm in `layout_geometry`. Import: same geometry name → `ImportResponse::Direct` (key by key), else `Place` (lattice positions for the page to overlay).
- `src/layout_text.rs` — the INI dialect shared by all layout kinds: `LayoutDto` (what the editor works on), `LayoutDoc::parse` / `apply` (a save changes only the lines whose value differs, so an unchanged save is byte-identical and unknown entries survive; never deletes), `write_dto_string` (new files), `direct_import` (same-geometry import, Lumatone `KTyp` 0/4 → key off), `cmd_new_from` (`xentool new OUT --from IN`).
- `src/geometry.rs` — hex grid tuples for Exquis/LTN/WTN and hex rotation math; `layout_geometry(kind, boards)` is the one place that says which keyboard a layout file kind is drawn on (key numbers = indices of the file; `GeometryInfo::outlines` for keycaps that are not hexagons).
- `src/layouts.rs` — shared `.wtn` / `.xtn` discovery and cycle order.
- `src/logging.rs` — JSONL session logging.
- `src/mts.rs` — MTS-ESP FFI bindings via libloading (runtime-loaded LIBMTS.dll). Used by both backends.
- `src/midi_out.rs` — `MidiOutPort` (midir virtual/loopMIDI port, or `osc://host:port` → `/xentool/midi status d1 d2` UDP). OSC is the only transport on Android; `supercollider/xentool_osc_midi.scd` turns it back into MIDIdef callbacks.
- `src/settings.rs` — central settings.json (`exquis` section reserved; `wooting` section ports xenwooting defaults verbatim).
- `src/xtn.rs` — .xtn layout file parser (INI-style, compatible with .wtn/.ltn).

Exquis backend (`src/exquis/`):
- `commands.rs` — Exquis CLI command handlers (`cmd_dev`, `cmd_pads`, `cmd_pad_set`, `cmd_serve`, `cmd_new`, `cmd_load`, `cmd_control`, `cmd_highlight`, `cmd_midi`). In `cmd_serve` every paint goes through `Painter`: `Direct` (straight to the device) or, with `--api`, `Worker` (the LED worker of `overlay.rs`).
- `api_link.rs` — the serve loops' side of the local API (`serve --api`): setup from the `.xtn` layout (pitches taken from `TuningState::from_board`, octave shifts included), key events from pad notes (`midi_in`), `/api/notes` through the board's `TuningState` on a free MPE member channel, overlay and layout commands. Held in an `Rc<RefCell<..>>` like the HUD ctx, shared by the UI loop and the control-button closure.
- `overlay.rs` — pad LEDs with the API's overlay: `LedState` (pure, unit-tested; layout colours per board composed with the overlay through `wooting::overlay::Compositor`, one 61-pad snapshot per changed board, at most one per board every 50 ms) and the LED worker thread that sends them.
- `proto.rs` — Exquis SysEx message builders, Color type, zone bitmasks, control ID mapping.
- `midi.rs` — MIDI device discovery and I/O.
- `usb.rs` — USB enumeration for Exquis hardware.
- `usbmidi.rs` — Android/Termux only: USB-MIDI class driver over rusb on the fd exported by `termux-usb -E`; `bootstrap()` re-execs xentool under `termux-usb` (args via `XENTOOL_REEXEC_ARGS`), hidden `usb-probe` subcommand. `midi.rs` re-exports its `list_devices`/`open_inputs`/`send_to_outputs` on Android; midir is compiled out there.
- `mpe.rs` — MPE event decoding (pitch bend → X, CC74 → Y, pressure → Z).
- `tuning.rs` — pitch bend retuning engine (per-channel state, note remapping, bend injection).
- `ui.rs` — terminal UI for hybrid MIDI monitoring + serve (active-touches table, controls panel, scrolling event log).

Wooting backend (`src/wooting/`):
- `commands.rs` — Wooting CLI command handlers (`cmd_serve_wtn`, `cmd_load_wtn`, `cmd_new_wtn`, `list_wootings`).
- `serve.rs` — 1 kHz hot loop polling the Analog SDK, emitting MIDI + RGB + MTS-ESP. Time-critical: no I/O inside the loop. Layout switches (layout key or API) are deferred to one place after the scan (`pending_layout`).
- `overlay.rs` — `Compositor` (pure, unit-tested) inside the RGB worker: every `RgbCmd` paint is the base colour of its LED, the API's overlay (`OverlayFrame`, sent whole on a second channel) lies on top, `dim_base` dims the base of all keyboards while any overlay key is set. Painting code in `serve.rs`/`control_bar.rs` needs no knowledge of it.
- `api_link.rs` — the serve loop's side of the local API: lattice positions per `.wtn` cell index (`board_positions`; the tuples in `src/geometry.rs` number keys 0..52 instead), `LedTable` (cell → LED for upright/turned), setup with octave hold applied, `ApiLink` (key events, commands, overlay re-resolved when keyboards change).
- `ui.rs` — terminal UI for `serve` on Wooting (snapshots pushed every ~40 ms over a bounded crossbeam channel; runs on its own thread so the hot loop is never blocked).
- `hud_ctx.rs` — Wooting HUD ctx (mutable on layout cycle) and helpers that turn `KeyState::Held` into `LiveState`.
- `analog.rs`, `rgb.rs` — Wooting Analog and RGB SDK wrappers (libloading at runtime).
- `wtn.rs` — `.wtn` layout file parser.
- `hidmap.rs`, `geometry.rs`, `control_bar.rs`, `modes.rs` — HID-to-musical-key mapping, board geometry, control-bar key handling, velocity/aftertouch mode enums.

openxen backend (`src/openxen/`, experimental; not built on Android) — dispatched for `.ltn` files:
- `proto.rs` — openxen analog stream v1 (one 144-byte HID report per module scan, ~4 kHz: device µs timestamp, sequence, 56 raw values, rotating calibration). `Decoder` unwraps sequence/time, counts lost scans, converts to travel 0..1. Tests decode reports produced by the openxen firmware's own packing code (`testdata/*.hex`).
- `hid.rs` — hidapi discovery (usage page `0xFFAC`) and one reader thread per module; frames go to the hot loop over a bounded crossbeam channel (dropped + counted when full).
- `keys.rs` — per-key Idle → Tracking → Held machine like the Wooting one, but on device timestamps: velocity from peak key speed (default) or peak depth, rapid re-strike, aftertouch modes. Pure (returns actions), unit-tested with synthetic strikes.
- `serve.rs` — 1 kHz hot loop: drains frames in order, maps actions to MIDI via the `.ltn` cell resolved at note-on, MTS-ESP via `wooting::serve::publish_tuning`, TUI/HUD via the Wooting ui/hud_ctx helpers. Board assignment: `settings.openxen.boards` (serial → board), else lowest free board.
- `led.rs` — LED commands (openxen `docs/led-protocol.md`: 64-byte output reports — pixels staged + show, config, keepalive) and the LED worker (like the Wooting RGB worker: per-module desired frame, at most one frame per 16 ms, keepalive every 500 ms; `Scheduler` is pure and unit-tested). The module does gamma, press highlight, power budget and turns LEDs off when xentool stops. `serve` paints each board's `.ltn` colours on connect; `load` paints once with the timeout disabled. Settings: `openxen.leds` (brightness, power_budget_ma, highlight, timeout_ms).
- `commands.rs` — `serve`/`new`/`load` for `.ltn`, module listing for `xentool list`.
- Settings: `openxen` section in settings.json (thresholds in travel units, velocity window/source/speed max, aftertouch; `boards` = serial → board pins, written by `xentool boards`); `last_ltn` remembers the layout. `.ltn` = Lumatone layout (`[Board0..4]`, `Key_n/Chan_n/Col_n`, n = 0..55) plus xentool's `Edo=`/`PitchOffset=` header, parsed by the `.wtn` parser.
- Overlay: `led::Scheduler` keeps per module a base frame (layout colours; `Frame`/`Pixel`) and an overlay (`Option<Rgb>` per key; `LedMsg::Overlay`) and sends base-with-overlay-on-top. Layout repaints touch only the base; the screensaver (`LedMsg::Blank`) darkens base and overlay and keeps both for the wake. While a module has an overlay, its config is sent without the press highlight.

Local control API (`src/api.rs`, `serve --api`, all backends, 127.0.0.1):
- Backend-neutral shapes: `Setup` (geometry + layout joined per connected board: address, lattice position, pitch, colour, the six neighbour offsets from `Orientation`), `KeyEvent`, `Command::{Overlay, Notes}`. `ApiHub` is shared between the serve loop (publishes key events and board changes, receives commands over a channel) and the rouille threads (read state, queue commands).
- Events are a numbered log fetched by long poll (`/api/events?after=N&wait_ms=M`, `Condvar`), not SSE: tiny_http sends chunked bodies in 8 KB chunks, so a stream would hold single key events back.
- `openxen/serve.rs` `ApiLink`: emits events where `apply()` sends MIDI, applies overlay commands through the LED worker (and re-sends a board's overlay when it reconnects), sounds API notes on the normal MIDI output with their own release times, treats an API command as screensaver activity (an overlay alone is not: the screensaver blanks it too).
- Boards: `Setup.modules` (board, serial, pinned; openxen only, else empty), `GET /api/boards`, `POST /api/boards` → `Command::Boards { assign, pins }`. `api::reassigned` is the one check of a reassignment (the handler answers with it, `openxen/serve.rs` `reassign_modules` applies its result: moved modules release their notes, get their new board's frame and overlay; the serve loop's own copy of the settings takes the new pins). Only a backend that called `ApiHub::allow_reassign` accepts it; the others answer 501.
- Shared serve-side state in `api.rs`: `TimedNotes` (API notes and raw MIDI notes with their release times, sent through a `MidiSink`), `OverlayState` (overlay by key address, kept for reconnects).
- Wooting (`wooting/api_link.rs`, `wooting/overlay.rs`): key = `.wtn` cell index; a pair of keyboards is one lattice (first one turned), a lone one is upright; setup pitches include each keyboard's octave hold and a `setup` event follows every toggle and every hotplug change; events are emitted where the note-on/off is sent (`emit_peak_note_ons`, release paths).
- Exquis (`exquis/api_link.rs`, `exquis/overlay.rs`): key = pad 0..60, board = the N of `boardN` (non-contiguous when a pinned board is absent; the geometry's board stride places each board, a missing one leaves a gap). The two UI loops (`run_serve_ui`, `run_serve_retune_ui`) take an `Option<ApiHandle>`: per MIDI message `midi_in` (pad note → key event), per pass `apply_commands` + `tick_notes`; with `--api` they poll every 2 ms instead of 40. A layout the API asks for runs the Settings-button code of the control closure, called with `API_DEVICE`. Octave shift → `set_shift` → `setup` event. With `--mts-esp` there is no MIDI output: `ApiHub::refuse` makes `/api/notes` and `/api/midi` answer 501. Boards are enumerated once at start (no hotplug).
- Client: the openxen repo's `host/tutor/` (MCP server); its `docs/tutor.md` has the endpoint table.

Live HUD (`src/hud/`):
- `state.rs` — unified `LiveState` wire shape (layout/mode/pressed/layout_pitches). Both backends submit it.
- `publisher.rs` — `HudPublisher` wrapping `ArcSwap<LiveState>`. `submit()` is wait-free (single atomic pointer swap, no JSON, no I/O — JSON serialization is deferred to the SSE handler thread).
- `server.rs` — opt-in HTTP/SSE server (rouille). Serves `/`, `/live.css`, `/live.js`, `/Bravura.otf`, `/api/live/state`, `/api/live/stream`. Decorates the live state with chord names from `chordnam.par`, note glyphs from xenharm, and OSC params/events from external programs.
- `chordnam.rs` — Rust port of xenwooting's `chords.js`. Parses Manuel Op de Coul's `assets/chordnam.par` (embedded via `include_bytes!`) into per-EDO step-pattern lookups; projects ratio/cents templates into the target EDO with a 15 c rounding cap.
- `xenharm.rs` — optional client for the bundled `xenharm_service/` Python sidecar. Probes `/health` at startup; resolves note glyphs on a worker thread; cache misses fall back to numeric labels at the frontend. Failure backoff (30 s) + capped one-line status surfaced in the SSE wire shape — no console spam on outage.
- `osc.rs` — UDP listener (default 9000). Accepts `/xentool/param/<group>/<name> <value> [<unit>]` (sticky params) and `/xentool/event <text>` (~5 s TTL). Used by `supercollider/mpe_tanpura_xentool.scd` to push synth state to the HUD's right-edge strip.
- `tui_url.rs` — small helper for the `h` shortcut in the TUIs: opens the HUD URL in the browser **and** copies it to the clipboard (`arboard`), pushing a single status line into the events log.

Frontend assets:
- `assets/editor.{html,css,js}` — frontend for the visual editor (vanilla JS, SVG; one keyfield renderer for every keyboard). `assets/editor-core.js` holds the arithmetic without DOM (keyfield, generators: guess / verify / repair, direct import); the tests in `src/edit.rs` run it under Node through `scripts/editor_core_check.js` (skipped without Node).
- `assets/live.{html,css,js}` — Live HUD frontend (vanilla JS, port of xenwooting's `LivePage.tsx` — black canvas, auto-fit centered text, four tap-cycle views, Bravura font, OSC parameter strip, xenharm-error footer).
- `assets/chordnam.par` — Scala chord-name database (~30 KB, 844 chords) embedded into the binary.
- `assets/Bravura.otf` — SMuFL music font (~512 KB) embedded into the binary so users see microtonal accidentals without a separate install.

External integrations / sidecars:
- `xenharm_service/` — Python 3.10+ HTTP service (xenharmlib) that maps `(edo, abs_pitch)` to short ASCII + Bravura PUA Unicode. Auto-detected by the HUD; optional.
- `supercollider/mpe_tanpura_xentool.scd` — SC patch that listens on the loopMIDI/Midi-Through port and renders the MPE input as a microtonal tanpura. Sends OSC parameter updates to xentool's HUD.
- `supercollider/midi_piano_xentool.scd` — SC patch for the Wooting/classic-MIDI flow. Multi-voice (piano / Hammond organ / Rhodes EP), with press-driven sustain drone and a CC74-driven Y-axis effect (LPF / tremolo / Leslie / chorus / vibrato).
- `supercollider/tanpura_studio/` — Flask + python-osc relay (HTTP 9100, OSC 57121) and vanilla-JS touchscreen UI that tweaks the tanpura SynthDef live. Save/Load presets land in `presets/preset_<ts>.json`; a singleton `presets/_default.json` is auto-loaded at startup and used by the Reset button. Independent from the HUD.
- `supercollider/piano_studio/` — sister of `tanpura_studio/` for the piano patch (HTTP 9101, OSC 57123). Same shape; piano-specific SECTIONS and conditional `showWhen` controls (e.g. piano-tone sliders only when voice=piano; Leslie speed sliders only when yMode=Leslie).

Wire-shape summary for both studios — UI → relay → sclang:

```
browser (HTTP 9100/9101)
   │  POST /api/set {name,value} | /api/batch | /api/save | /api/load | /api/reset
   │  GET  /api/state | /api/presets
   ▼
Flask relay (server.py)              ─── tracks `state` dict in memory
   │  fire-and-forget UDP to sclang
   │  /tanpura/set <name> <float>    (or /piano/set ...)
   │  /tanpura/batch <name1> <v1> ...
   │  /tanpura/reset                  (handlers also push reset to SC)
   ▼
sclang (UDP 57121 / 57123)          ─── OSCdef updates ~kparams + Synth.set
   │                                     on every currently-held voice
   ▼
scsynth                              ─── audio out via ~xxxReverbSynth → ~xxxMasterSynth
```

User-default flow: clicking "Make default" POSTs `/api/save-default`, which writes `presets/_default.json`. On next `python server.py`, `_effective_defaults()` overlays that file on the hardcoded DEFAULTS, and `/api/reset` always returns to the user default if it exists. "Factory reset" POSTs `/api/clear-default` (deletes the file) then `/api/reset` (which then falls through to factory).

Linux install scripts (`scripts/`):
- `install-linux-common.sh` — sourced by both wrappers; defines `install_linux_main` (apt deps, Rust toolchain, build, optional xenharm venv, optional SuperCollider, optional studio web UI, systemd user units, tmux-wrapped xentool service).
- `install-linux-exquis.sh` / `install-linux-wooting.sh` — thin wrappers; the Wooting one additionally installs the Wooting Analog + RGB SDKs (logic inlined from the former `install-wooting-sdks.sh`).
- The xentool service runs inside `tmux -L xentool` so the TUI lives in a real pty; users attach via `xentool-tui` (a one-line wrapper installed at `~/.local/bin/`).
- `setup_studio()` is backend-aware: Exquis → tanpura_studio (HTTP 9100), Wooting → piano_studio (HTTP 9101). Reuses the xenharm venv when present (saves disk) and writes a `xentool-studio.service` unit that starts after `xentool-supercollider.service`.

Windows launchers (`scripts/`):
- `run-all-exquis.bat` / `run-all-wooting.bat` — open a single Windows Terminal window with up to 4 tabs (xentool, xenharm, supercollider, studio). The 4th tab is conditional on `STUDIO_SCRIPT` being set; exquis sets it to `_run-all-studio.bat` (tanpura), wooting sets it to `_run-all-piano-studio.bat`. Falls back to detached cmd windows when wt isn't installed.

## Critical design decision: snapshot-based LED control

**Problem:** The Exquis developer mode API requires taking over the pad zone (`0x01`) to set LED colors via SysEx cmd `04`. But taking over pads disables normal MPE output (no pitch bend, CC74, or aftertouch). Colors set via dev mode also reset instantly when dev mode exits.

**Solution:** Use the Snapshot command (`09h`) instead. Enter dev mode for non-pad zones only (mask `0x3A`), then send a 262-byte snapshot SysEx that encodes both MIDI note mappings and RGB colors for all 61 pads. Pads stay in normal mode, so MPE is preserved.

This technique was discovered by studying [PitchGridRack](https://github.com/peterjungx/PitchGridRack) by peterjungx, which uses the same approach (`exquis.hpp:sendCustomSnapshotMessage`).

**All pad color commands must use the snapshot approach by default.** The `--legacy` flag exists for direct dev-mode takeover when MPE is not needed.

### What does NOT work (tested on FW 3.0.0)

- SysEx cmd `04` for pad LEDs when only non-pad zones are in dev mode — firmware rejects it
- Palette + CC on ch16 for pad LEDs without pad zone takeover — no effect
- Colors set via dev mode takeover do NOT persist after `dev off` — reset in <1 second
- Channel 1 Note On highlighting works but only produces green (velocity does not change color)

## SysEx reference

All messages: `F0 00 21 7E 7F [cmd] [data...] F7`

- `00` — Setup dev mode (mask byte: `01`=pads, `02`=encoders, `04`=slider, `08`=up/down, `10`=settings, `20`=other)
- `04` — Set LED color (requires zone to be taken over)
- `09` — Snapshot (262 bytes: 17 header + 61×4 pad data + F7). Header prefix verified against fw 3.0.0 via GET-snapshot: device defaults to `00 01 01 0E 00 00 01 01 00 00 00`. PitchGridRack's `exquis.hpp:282` ships `00 01 00 0E ...` (older firmware); on fw 3.0.0 the byte-2 difference silently kills MPE per-note pitch bend (X axis) until the device is reset. We override byte 9 (`PBRange`, /48 of synth's bend range) from the default `0x0E` to `0x30` (= 48/48, max) so the player gets the Exquis's full X-slide output. Combined with `--pb-range 16` this yields ±1600 c at the synth; <2 % slide clipping in 31-EDO at the worst pads.

Dev mask `0x3A` = everything except pads and slider. This is the default for color commands.

## .xtn layout files

INI-style format with `[Board0]`/`[Board1]` sections. Per pad: `Key_N`, `Chan_N`, `Col_N`.
- Header fields `Edo=N` and `PitchOffset=M` go before the first `[Board]` section
- `Key_N` and `Chan_N` encode the abstract EDO pitch for frequency calculation: `virtual_pitch = (Chan-1)*Edo + Key + PitchOffset`
- `Col_N` is a 6-char hex RGB (8-bit, scaled to 7-bit for Exquis SysEx)
- MIDI notes in snapshots always equal the pad ID (pad 0 → note 0)
- Format is compatible with xenwooting `.wtn` and Lumatone `.ltn` files

## Microtonal tuning — two modes

### Pitch bend retuning (default, `xentool serve`)
Intercepts MIDI from Exquis, remaps note numbers to nearest 12-TET, injects per-channel pitch bend to reach exact microtonal frequency, forwards to a virtual MIDI port (loopMIDI). MPE expression (X/Y/Z) is preserved — player X bends are added to the tuning offset. Each board has independent tuning state. Scales to 4+ boards.

Key constraint: the synth's per-note pitch bend range must match `--pb-range` (default 16 semitones = ±1600 c). Set Pianoteq's MIDI per-note PB to ±1600 c, or pass `--pb-range 2` for Pianoteq's default and accept a weaker X-axis expression.

### MTS-ESP (`xentool serve --mts-esp`)
Registers as MTS-ESP master via runtime-loaded `LIBMTS.dll` (at `C:\Program Files\Common Files\MTS-ESP\LIBMTS.dll`). Broadcasts a global 128-note tuning table. Limited to one master, one table, max 128 unique notes.

## Multi-Exquis device config

`devices.json` at `%LOCALAPPDATA%\xentool\config\` maps logical board names to USB serial numbers. Auto-created/updated by `sync_boards()` on every `load`/`serve` command. Board sections in `.xtn` files are matched to physical devices via this config. All connected devices are always assigned to board0..boardN; the config is only a hint for preferred ordering.
