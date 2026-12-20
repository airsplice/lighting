# Architecture

airsplice-lighting is one crate in four layers. Each depends only on the
layers below it.

| Layer | Path | Depends on | Does |
|---|---|---|---|
| UI | `src/ui/` | everything below, GPUI | the window: state, what the user does, drawing |
| Output | `src/output/` | `show` | sends DMX (network or USB), fixtures' OSC and MIDI, Philips Hue lights' states, and cues' OSC and MIDI Show Control |
| Remote | `src/remote.rs` | `show` | hears OSC and turns it into playback commands; its settings, kept on this computer |
| Playback | `src/engine.rs` | `show` | tracking, fades, GO and BACK, recording, what goes on the wire (DMX levels, OSC and MIDI values, Hue states) |
| Show | `src/show/` | `airsplice-file`, `crates/fixture` | the show itself, its fixture library, and its file |
| Fixture types | `crates/fixture/` | nothing in this repository | fixture types (DMX, OSC, MIDI and Hue modes and their controls), the Open Fixture Library converted and bundled, GDTF import |

Rules that hold the layers apart:

- `show` and `engine` never touch the network, MIDI, the clock or GPUI.
  The engine takes the time (`now`, in seconds) as an argument, so
  playback is exact and testable without waiting.
- `output` knows nothing of cues or the UI: it sends what it is handed.
- Only `src/ui/` uses GPUI.
- The `.airsplice` file format belongs to airsplice-player's
  `crates/file`, shared by both tools; `show::file` only fills in the
  `lighting` section.
- Fixture types (modes, controls, the Open Fixture Library and GDTF import)
  are `crates/fixture`, which knows nothing of the console. `show::library`
  adds the console's own types and keeps the ones made here.

## Threads

| Thread | Runs |
|---|---|
| UI (GPUI's main thread) | the window, and a 25 ms ticker that advances playback (fades, follows), fires cue triggers and hands the DMX thread a new frame |
| `dmx-out` | sends the last frame it was handed 40 times a second over Art-Net or sACN, as desks do, so receivers never time out; refreshes the network interface list every 2 s |
| `dmx <port>` | with a USB interface: sends its universe about 40 times a second (a Pro message, or an Open DMX break, mark and frame), reopening the port every 2 s while it fails |
| `hue` | one for each paired Philips Hue bridge: lists its lights and entertainment areas, sends one light at a time its latest state, at most ten a second, and starts, watches and stops the stream |
| `hue stream` | while a bridge is streamed to: sends its entertainment area's lights their states 50 times a second |
| `remote-osc` | while remote control is on: reads OSC from its UDP port and queues the commands; the UI's ticker carries out at most 32 a tick |
| `hue pairing` | while pairing: asks the bridge for a key each second until its button is pressed |

OSC and MIDI Show Control are sent from the UI thread when a cue goes: one
UDP datagram, or one MIDI message through a virtual CoreMIDI source. OSC and
MIDI fixtures are sent from the UI thread too, each tick, only what changed.

## From a key press to the stage

1. GPUI dispatches the key to an action (`Go`) bound in `console::bind_keys`.
2. `Console::go` asks the engine to start the next cue at `now`, and sends
   that cue's OSC and MSC through `Output`.
3. Each tick, `Console::push_frame` asks the engine for every universe's
   levels at `now` (fade, programmer, grand master and blackout applied)
   and hands them to the DMX thread.
4. The view redraws from the same state.

## The show (`src/show/`)

| Module | Holds |
|---|---|
| `mod.rs` | `Show`: the patch, the cues, the fixture types the patch uses and the output settings; patching, and each fixture's parameters |
| `param` | `Param`: a control's name, copied freely; `Info`: how a control's values are typed, shown, faded and homed |
| `library` | the console's own types (and the kinds of version 1 shows), and `Library`: searching them with the Open Fixture Library and the types made or imported here |
| `cue_number` | `CueNumber`: 1, 2.5, 10.25, kept in thousandths so it sorts exactly |
| `file` | reading and writing the `lighting` section of an `.airsplice` file, keeping the other tools' sections |
| `demo` | the demo show |

## Playback (`src/engine.rs`)

The cue list tracks: a cue stores only what it changes. `tracked` plays
the cues up to one to get its look. `Engine` holds the programmer (values
set by hand), the active cue, the fade in progress, the follow time, a
held look (after the active cue is deleted), the grand master and
blackout. Recording, updating and deleting are cue only: `write` gives the
next cue any value it relied on carrying through, so later cues keep their
looks.

## Output (`src/output/`)

| Module | Holds |
|---|---|
| `mod.rs` | `Output`: the DMX thread, destinations (broadcast, multicast, one host), the USB interface, OSC and MIDI fixtures, cues' OSC and MSC |
| `packets` | Art-Net, sACN, OSC and MSC packets, and parsing a cue's OSC and MSC text |
| `hue` | Philips Hue bridges: HTTPS with the bridge's own certificate pinned, pairing, and a thread for each bridge; `hue::stream`, streaming to an entertainment area; `hue::dtls`, the encrypted connection a stream goes over (DTLS 1.2 with a pre-shared key, the client's side only) |
| `midi` | the virtual CoreMIDI source on macOS for MSC; a stub elsewhere |
| `midi_out` | MIDI outputs by name, for MIDI fixtures: CoreMIDI, the ALSA sequencer, WinMM |
| `serial` | serial ports, at any speed, with break: termios (custom speeds through `IOSSIOSPEED` or `termios2`), Win32 |
| `usb` | USB DMX interfaces on a thread each: the Enttec Pro protocol, and Open DMX |

## The UI (`src/ui/`)

The UI follows the model and view split GPUI apps use.

**State and actions, `ui/console/`.** `Console` is the root entity. It owns
the show, the engine, the output and these models, and coordinates
between them:

| Model | Holds |
|---|---|
| `document` | the show's file, unsaved changes, and the working show kept between launches |
| `field` | the fields that can be typed in, and the text of the one being typed in |
| `pointer` | the drag under way, where draggable controls were drawn, and pad geometry |
| `stage` | what was on stage, kept in `stage.json` beside the working show a second at most after it changes and on quitting, and whether it is brought back at launch |
| `hue` | the Philips Hue bridges paired (kept in `hue.json`, beside the working show, with how each is connected to), their lights and entertainment areas, and pairing |
| `selection` | how a click changes which channels are selected; the color mode |

The models need no window: their tests are plain unit tests. What acts
across the show, the engine and the models is `impl Console`, one module
per area: `playback`, `blind`, `programmer`, `drag`, `cues`, `typing`,
`patch`, `hue` and `files`.

**Views, `ui/view/`.** One module per region of the window, each rendering
from the console's state and sending what the user does back to it:
`title_bar`, `cues`, `live`, `programmer`, `color_picker`, `pan_tilt`,
`patch`, `playback`, `status_bar` and `settings`. `view/mod.rs` lays them
out and binds the actions.

**Shared pieces.** `widgets` (buttons, pills, fields, sliders), `theme`,
`icons` and `color` (hue, saturation and brightness; hex; RGB to RGBW).
`theme.rs`, and most of `icons.rs` and `widgets.rs`, are copies of
airsplice-player's: change them in both repositories together.

## Tests

| Where | What |
|---|---|
| beside the code, `#[cfg(test)] mod tests` | the show, the engine, packets, the models |
| `src/remote.rs` | OSC decoded, malformed packets, and the listener on a port of its own |
| `src/ui/console/tests/` | the whole window on GPUI's test platform, driven by clicks, keys and drags, by area |
| `src/output/mod.rs` | DMX and OSC reaching a socket on this computer, on ports of their own |
| `src/output/hue/` | pairing, fades and streaming against a stand-in bridge on this computer, over TLS and DTLS; with `cargo test -- --ignored openssl`, the DTLS handshake against OpenSSL's server |
