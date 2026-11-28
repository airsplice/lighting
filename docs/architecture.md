# Architecture

airsplice-lighting is one crate in four layers. Each depends only on the
layers below it.

| Layer | Path | Depends on | Does |
|---|---|---|---|
| UI | `src/ui/` | everything below, GPUI | the window: state, what the user does, drawing |
| Output | `src/output/` | `show` | sends DMX, OSC and MIDI Show Control |
| Playback | `src/engine.rs` | `show` | tracking, fades, GO and BACK, recording, DMX levels |
| Show | `src/show/` | `airsplice-file` | the show itself, and its file |

Rules that hold the layers apart:

- `show` and `engine` never touch the network, MIDI, the clock or GPUI.
  The engine takes the time (`now`, in seconds) as an argument, so
  playback is exact and testable without waiting.
- `output` knows nothing of cues or the UI: it sends what it is handed.
- Only `src/ui/` uses GPUI.
- The `.airsplice` file format belongs to airsplice-player's
  `crates/file`, shared by both tools; `show::file` only fills in the
  `lighting` section.

## Threads

| Thread | Runs |
|---|---|
| UI (GPUI's main thread) | the window, and a 25 ms ticker that advances playback (fades, follows), fires cue triggers and hands the DMX thread a new frame |
| `dmx-out` | sends the last frame it was handed 40 times a second over Art-Net or sACN, as desks do, so receivers never time out; refreshes the network interface list every 2 s |

OSC and MIDI Show Control are sent from the UI thread when a cue goes: one
UDP datagram, or one MIDI message through a virtual CoreMIDI source.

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
| `mod.rs` | `Show`: the patch, the cues and the output settings, and patching |
| `param` | `Param`: what a fixture can do; how a value is typed and shown |
| `library` | `FixtureKind`: each kind's DMX channels in order (`Slot`), and named ranges (`Range`) |
| `cue_number` | `CueNumber`: 1, 2.5, 10.25, kept in thousandths so it sorts exactly |
| `file` | reading and writing the `lighting` section of an `.airsplice` file; first-version JSON shows |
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
| `mod.rs` | `Output`: the DMX thread, destinations (broadcast, multicast, one host), OSC and MSC sending |
| `packets` | Art-Net, sACN, OSC and MSC packets, and parsing a cue's OSC and MSC text |
| `midi` | the virtual CoreMIDI source on macOS; a stub elsewhere |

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
| `selection` | how a click changes which channels are selected; the color mode |

The models need no window: their tests are plain unit tests. What acts
across the show, the engine and the models is `impl Console`, one module
per area: `playback`, `blind`, `programmer`, `drag`, `cues`, `typing`,
`patch` and `files`.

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
| `src/ui/console/tests/` | the whole window on GPUI's test platform, driven by clicks, keys and drags, by area |
| `src/output/mod.rs` | DMX and OSC reaching a socket on this computer, on ports of their own |
