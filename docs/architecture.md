# Architecture

airsplice-lighting is one crate in layers. Each depends only on the
layers below it.

| Layer | Path | Depends on | Does |
|---|---|---|---|
| UI | `src/ui/` | everything below, GPUI | the window: its own state, what the user does, drawing |
| Desk | `src/desk/` | `engine`, `output`, `playback`, `show`, `color` | the show, the engine and the output, the selection, the cue open and blind, and everything the operator does to them: playback, Record and Update, the programmer, the patch; no window, so tests drive it directly |
| Playback's time | `src/playback.rs` | `engine`, `output`, `remote`, `show` | plays a copy of the engine and the show on the DMX thread: fades, follows and their triggers, the remote's commands, the levels at each interval |
| Output | `src/output/` | `show`, `airsplice-remote`, `airsplice-midi` | sends DMX (network or USB), fixtures' OSC and MIDI, Philips Hue lights' states, and cues' OSC and MIDI Show Control |
| Remote | `src/remote.rs` | `show`, `airsplice-remote` | hears OSC and turns it into playback commands; its settings, kept on this computer |
| Playback | `src/engine.rs` | `show` | tracking, fades, GO and BACK, recording, what goes on the wire (DMX levels, OSC and MIDI values, Hue states) |
| Show | `src/show/` | `airsplice-file`, `airsplice-fixture` | the show itself, its fixture library, and its file |
| Fixture types | airsplice-common's `crates/fixture/` | nothing in this repository | fixture types (DMX, OSC, MIDI and Hue modes and their controls), the Open Fixture Library converted and bundled, GDTF import |
| Remote messages | airsplice-common's `crates/remote/` | nothing in this repository | OSC written and read, a cue's OSC text, MIDI Show Control from a cue's text; shared with Player and Graphics |
| MIDI | airsplice-common's `crates/midi/` | nothing in this repository | MIDI outputs by name (CoreMIDI, the ALSA sequencer, WinMM) and the virtual CoreMIDI source |

Rules that hold the layers apart:

- `show` and `engine` never touch the network, MIDI, the clock or GPUI.
  The engine takes the time (`now`, in seconds) as an argument, so
  playback is exact and testable without waiting.
- `output` knows nothing of cues or the UI: it sends what it is handed.
  Its DMX thread asks whoever drives it (`Output::drive`) for the levels
  before each send; that is `playback`.
- What goes out never waits for the window. The UI owns the show and the
  engine and edits them; `playback` has a copy of both, which the UI
  replaces whenever anything changes (`Desk::push_frame`), and moves it
  on by the same clock. When the copy moves by itself (a follow, a
  remote's GO), the UI takes where it has got to at its next tick, and
  before anything of its own that moves playback (`Desk::playing`).
- Only `src/ui/` uses GPUI.
- The `.airsplice` file format belongs to airsplice-common's
  `crates/file`, shared by every tool; `show::file` only fills in the
  `lighting` section.
- Fixture types (modes, controls, the Open Fixture Library and GDTF import)
  are airsplice-common's `crates/fixture`, which knows nothing of the console. `show::library`
  adds the console's own types and keeps the ones made here.

## Threads

| Thread | Runs |
|---|---|
| UI (GPUI's main thread) | the window, and a 25 ms ticker that takes in what playback did by itself (so the window redraws), hands it the engine and the show as they are, and keeps the stage for the next launch. While an effect runs with nothing else moving, the window is redrawn at every third tick, so the levels shown move without the window being drawn 40 times a second all night. Nothing on the wire waits for it |
| `dmx-out` | 40 times a second: steps playback (`Playback::step`: finishes fades, starts the follow that is due, carries out at most 32 of the remote's commands, renders the levels at that moment), then sends the levels over Art-Net or sACN, as desks do, so receivers never time out; refreshes the network interface list every 2 s |
| `dmx-beside` | sends what the DMX thread must not wait for: OSC and MIDI fixtures' values that changed (the newest only) and Hue lights' states |
| `dmx-cues` | sends cues' OSC and MSC, in order, as they go (GO from the window, a follow, a remote's GO); apart from `dmx-beside`, so a cue's host name being looked up never holds fixtures' values back |
| `working-show` | writes the working show kept between launches: takes the newest copy the UI hands it (one clone, no waiting), so an edit or a blind drag never waits for the write; the quit hook and dropping the document wait for the last one. `stage` and `remote-settings` do the same for `stage.json` and `remote.json` (`kept::Keeper`). Opening a show file and converting GDTF files run on GPUI's background executor |
| `dmx <port>` | with a USB interface: sends its universe about 40 times a second (a Pro message, or an Open DMX break, mark and frame), reopening the port every 2 s while it fails. A write the port takes nothing of for a second (or waiting a second for one to go out) is given up on, and the port is closed and opened again; dropping the interface waits up to 2 s for the thread, then leaves it, so quitting is not held up |
| `hue` | one for each paired Philips Hue bridge: lists its lights and entertainment areas, sends one light at a time its latest state, at most ten a second, and starts, watches and stops the stream |
| `hue stream` | while a bridge is streamed to: sends its entertainment area's lights their states 50 times a second |
| `remote-osc` | while remote control is on: reads OSC from its UDP port and queues the commands, which the DMX thread carries out |
| `fixture-types` | started at the first type made, changed or deleted here: writes and deletes the files in `fixtures/` in the order asked, through the store: each to a temporary file, synced, then renamed into place. A write that fails is said in the status bar at the next tick; quitting waits for what is left |
| `fixture-library` | once, at launch: reads the Open Fixture Library that ships with the console. A library search before it is done finds the console's own types and the ones made here, and is made again when it is |
| `hue pairing` | while pairing: asks the bridge for a key each second until its button is pressed |

sACN is sent as source `output::cid` (a UUID made once and kept in `sacn.json`
beside the working show, not in the show). When a universe leaves the
patch, or the protocol or host changes, its sACN stream is terminated:
three packets, each with its own sequence number. Broadcast and multicast
go out of the network interface the show names (`dmx_interface`: Art-Net
to that interface's broadcast address only, sACN with `IP_MULTICAST_IF`
set to it); with none named, Art-Net goes to every network and sACN where
the system routes multicast. An interface that is not there is reported. Art-Net universes go to
32768 and sACN's to 63999 (`Protocol::max_universe`); a universe a protocol
cannot carry is reported and the others are still sent.

If `dmx-out` or `dmx-beside` ends before the output is stopped (it
panicked), the status bar says so (`Wire::dmx_error`, `fixture_problems`)
in place of the last status it stored; the locks they shared stay usable,
so the window and quitting carry on. `dmx-out` also marks each time round
its loop; if it goes a second without (alive but held up, so nothing is
sent), the status bar says it is stuck until it goes round again. The
window redraws when that status changes, with nothing else moving.

OSC and MIDI Show Control are sent when a cue goes, always from the `dmx-cues`
thread (`Playback::trigger` for GO from a key or a button,
`Playback::step` for a follow or a remote's GO), so looking a host name up
never holds up the window or the levels. It is one UDP datagram, or one MIDI
message through a virtual CoreMIDI source. OSC and MIDI fixtures are sent
from the thread beside the DMX thread, each interval, only what changed.
What was last sent is forgotten when a show is loaded, a MIDI output that
was missing is opened again (it is sent its state afresh), and an OSC value
that has not changed is sent again after ten seconds (32 at most a call),
since UDP loses datagrams. OSC host names are looked up once and kept for a minute; one that does not resolve is not tried again for ten seconds. A cue's OSC looks its host up once for all its messages.

## From a key press to the stage

1. GPUI dispatches the key to an action (`Go`) bound in `console::bind_keys`.
2. `Desk::go` (called by the console's `go`) asks the engine to start the next cue at `now`, has that
   cue's OSC and MSC sent from the `dmx-cues` thread
   (`Playback::trigger`), and hands playback the engine as it now is
   (`Desk::push_frame`).
3. Every 25 ms the DMX thread asks playback's copy of the engine for every
   universe's levels at that moment (fade, programmer, grand master and
   blackout applied) and sends them.
4. The view redraws from the UI's own engine, which is in the same state.

## The show (`src/show/`)

| Module | Holds |
|---|---|
| `mod.rs` | `Show`: the patch, the cues, the fixture types the patch uses and the output settings; patching, and each fixture's parameters |
| `param` | `Param`: a control's name, copied freely; `Info`: how a control's values are typed, shown, faded and homed |
| `effect` | `Effect`: a preset with its rate, size, spread, phase and fixtures in order, and `Effect::at`, what it does to the fixture at a place in that list a time after it started; how a cue starts and stops effects (`Cue::effects`, `Cue::release`) |
| `custom` | `Custom`: a preset drawn in the show, its tracks (`Track`) and their points (`Point`, `Curve`); `sample`, what a track is at a moment of the cycle; `Custom::check`, and the show's list of them (ids, names, the cues that start one, ones that are missing) |
| `library` | the console's own types (and the kinds of version 1 shows), and `Library`: searching them with the Open Fixture Library and the types made or imported here |
| `cue_number` | `CueNumber`: 1, 2.5, 10.25, kept in thousandths so it sorts exactly |
| `file` | reading and writing the `lighting` section of an `.airsplice` file, keeping the other tools' sections |
| `demo` | the demo show |

## Playback (`src/engine.rs`)

The cue list tracks: a cue stores only what it changes. `tracked` plays
the cues up to one to get its look. `Engine` holds the programmer (values
set by hand), the active cue, the fade in progress, the follow time, a
held look (after the active cue is deleted), the grand master and
blackout. Record and Update never end a fade that is running or a held look: they leave the stage as it is (Record while a held look is on stage puts the look into the new cue). Renumbering a cue across the active one holds the stage's look. Recording, updating and deleting are cue only: `write` gives the
next cue any value it relied on carrying through, so later cues keep their
looks.

Effects are plain data in the show (`show::effect`) and the engine keeps
nothing for them from one moment to the next. `Engine::look` is the stage
without them: what they swing around, and what the programmer's values are
read from. `Engine::animated` puts them on it, and is what is rendered and
what the channel tiles show. Which effects are on stage is worked out as
values are: `tracked_effects` plays the cues' starts and stops up to the
active cue (kept with its look), a fade keeps the effects that were on
stage when it began with how much of its size each had, and from the two
`playback_effects` gives each effect its share of its size at a time: one
the cue starts grows with the fade, one it stops or replaces shrinks, one
that runs through it is left alone. Effects set by hand (`Engine::effects`:
one started, or playback's stopped, by slot) go over playback's at full
size. The only thing remembered is when each effect started
(`Engine::started`, by an id made from the effect's data), set when a cue
goes or an effect is started by hand, so the same effect in a later cue
runs on in step and a copy of the engine on the DMX thread gives the same
levels at the same time. `write_effects` is `write` for effects: cue only.

A custom preset (`show::custom`) is more data of the same kind: points on
tracks, kept in `Show::presets`. An effect runs one as `Preset::Custom(id,
drives)`: the id, which survives a rename, and which slot of the fixture
this effect drives, so everything that works a slot at a time (tracking,
cue only, the programmer) needs to know nothing about them. A preset with
tracks for several slots is started as one effect for each, at the same
moment, which keeps them in step. `Effect::at_with` takes the show's
presets and `animate` passes them; they travel to the DMX thread inside
the copy of the show it already plays from, so nothing is locked to read
them, and an edit reaches the output with the next `publish`. A preset
that is not there, or a track with no points, moves nothing.

## Output (`src/output/`)

| Module | Holds |
|---|---|
| `mod.rs` | `Output`: the DMX thread, destinations (broadcast, multicast, one host), the USB interface, OSC and MIDI fixtures, cues' OSC and MSC |
| `devices` | what opens the devices beside the network, handed to `Wire`: `Real` opens USB interfaces, MIDI outputs, the MIDI source and Hue bridges, lists serial ports and MIDI outputs, and pairs; `StandIns` (a manual output's) opens nothing, keeps the MIDI it is given (`Wire::take_midi`), and pairs at once with a bridge at the host typed |
| `hue` | Philips Hue bridges: HTTPS with the bridge's own certificate pinned, pairing, and a thread for each bridge; `hue::stream`, streaming to an entertainment area; `hue::dtls`, the encrypted connection a stream goes over (DTLS 1.2 with a pre-shared key, the client's side only) |
| `midi` | Lighting's names for MIDI: the virtual source for MSC (macOS only) and MIDI outputs by name for MIDI fixtures, both from airsplice-midi |
| `serial` | serial ports, at any speed, with break: termios (custom speeds through `IOSSIOSPEED` or `termios2`), Win32 |
| `usb` | USB DMX interfaces on a thread each: the Enttec Pro protocol, and Open DMX |

## The UI (`src/ui/`)

The UI follows the model and view split GPUI apps use.

**The desk, `src/desk/`.** `Desk` holds the show, the engine, the
output, the output side's playback, the clock, the status bar's notice,
the selected channels, the cue open in the cue editor and blind. It has
no GPUI in it, and does what the operator does to those:

| Module | Does |
|---|---|
| `mod.rs` | GO, GO to a cue, BACK, Release, `playing` (the hold that keeps playback from starting anything by itself across a change), the tick's side of playback, Record, Update, Clear, blackout and the master, deleting and renumbering cues, blind, the look and value sources shown |
| `effects` | which presets the selected channels can run, and starting, adjusting and stopping effects by hand or in the cue edited blind; a custom preset as an effect for each thing it drives, and taking one out of the show |
| `programmer` | which controls a value reaches on the selected channels (shared parameters such as Intensity stand for every control doing that), setting values by hand or into the cue edited blind, the colors shown |
| `patch` | adding and removing fixtures, where the output goes, and `retype`: a changed fixture type put in place of the patched one, its fixtures, cue values and programmer values following renamed modes and controls |

A method that changes the show says so (or the caller knows it does), and
the console then keeps the working show (`Console::changed`). Making one with an output
that has a DMX thread starts that thread driving playback; with
`Output::manual` (tests) nothing runs by itself, `Desk::tick` does the DMX
thread's step and send, and the datagrams the output would have put on
the network are kept for the test to read (`Wire::take_sent`): real
Art-Net, sACN and OSC bytes, with no socket.

**State and actions, `ui/console/`.** `Console` is the root entity. It holds
the desk as an `Entity<Desk>` and observes it, turns what the user does
into calls on it, and draws it; it owns the window's own
state (the view shown, the field being typed in, the add form, the type
editor, menus, the drag) and these models, and coordinates between them:

| Model | Holds |
|---|---|
| `document` | the show's file, unsaved changes (and how many changes and replacements there have been, so a save that finishes late does not clear a newer change), and the working show kept between launches |
| `field` | the fields that can be typed in, and the text of the one being typed in |
| `pointer` | the drag under way, where draggable controls were drawn, and pad geometry |
| `stage` | what was on stage, kept in `stage.json` beside the working show a second at most after it changes and on quitting, and whether it is brought back at launch |
| `hue` | the Philips Hue bridges paired (kept in `hue.json`, beside the working show, with how each is connected to), their lights and entertainment areas, and pairing |
| `remote` | the OSC listener, whether it is on and its port, kept in `remote.json` |
| `selection` | how a click changes which channels are selected; the color mode |
| `patch`'s `AddForm` | the add form: the type and mode chosen, how many and where, following the next free channel and address, and the Hue lights chosen, patched all or none |
| `type_editor` | the fixture type being made or changed and every edit to it: modes, controls, channels and widths, MIDI kinds, ranges, and the typed fields, checked |
| `timeline` | the custom preset open in the timeline, as it was when it was opened (for Revert), the point selected, the drag, and the preview: the effects Play started and where in the cycle it is |

**The timeline, `ui/console/timeline.rs` and `ui/view/timeline.rs`.** The
editor for a custom preset, laid out as Airsplice Graphics lays out its
own (a heading that folds, a ruler, rows with a name at the left, a
playhead, a top edge that drags), from this console's own widgets. Every
edit goes into the show through `edit_preset`, which runs `Custom::check`
on the result, so what a drag makes is held to the same ranges as what a
file says. A drag changes the show at every move (the output follows) and
marks it changed once, when the button comes up. The rows are drawn from
`custom::sample`, the function the engine plays from: a level track as a
stroked path in a `canvas` (a vertex every other device pixel, and one at
each point and just before it, so steps are square), a color track as a
strip a device pixel at a time. `Timeline::zoom` and `Timeline::scroll`
say which part of the cycle is in view, and `Timeline::place` and
`Timeline::time_at` are the one mapping between moments and pixels that
drawing, pressing, dragging and the wheel all use; the names column is
outside what they map, so it stays put. A color point's picker is the
programmer's square and strip (`view::color_picker`) over the window, with
the timeline's own drag. The
preview is nothing new to the engine: `Desk::custom_effects` makes the
effects the preset's button would, `Engine::start_effect` starts them by
hand, and `Engine::end_effect` takes those off and nothing else. Holding
the playhead starts them with no rate and a phase. There is no undo
anywhere in the console, so none here: Revert writes back the copy taken
when the preset was opened.

**Kept files, `kept`.** What the console keeps for itself beside the
working show is read and written through `airsplice_file::store::Store`
at version 1: `working.json`, `stage.json`, `remote.json`, `sacn.json` and the fixture types in `fixtures/`.
A file with no `version` key is version 1. A file that cannot be read,
names a newer version, or (the working show) fails `Show::checked` is set
aside as `<name>.rejected.json` and its notice goes to the status bar
(`Console::report`). A write is made to a temporary file, synced and
renamed, on a `kept::Keeper` thread that writes the newest document only;
`sacn.json` is written once, at the first launch, before the window
opens. `hue.json` holds the bridges' keys, so its store is a private one: the
file is readable by this user alone. The bare list it was before is still
read (`hue::read`). The fixture types in
`fixtures/` are kept this way too, one file each, with one difference: a
type keeps every key it does not know, a `version` of its own among them,
so their store keeps its version under `kept_version` (`Store::keyed`), and
the type drops that key when it is read. A file from before, with no
`kept_version`, is version 1. One that cannot be read or is from a newer
version is set aside as `<name>.rejected.json` and said in the status bar;
listing the folder skips set-aside names. They are written on the
`fixture-types` thread.

The models need no window: their tests are plain unit tests. Turning
input into calls on the desk and the models is `impl Console`, one module
per area: `playback`, `blind`, `programmer`, `drag`, `cues`, `typing`,
`patch`, `hue` and `files`. Hue pairing (`Bridges`) and the remote
settings (`Remote`) are on their models; the console only hands what
they change to the output and to playback. Opening and saving files are
still the console's, as they need the window's prompts and executor.

`Desk` itself knows nothing of GPUI; the console wraps it in an
`Entity<Desk>` and observes it. A change goes through `desk.as_mut(cx)`,
which tells observers when it is dropped, so the window redraws because
the desk changed and not because each caller remembered to redraw. The
tick goes through `desk.update` and says the desk changed only when
playback moved or is moving, so an idle desk does not redraw the window
every 40th of a second. Reads go through `desk.read(cx)`; a view borrows
the desk once at its top. The view helpers take a shared `&Context`, so
that borrow can be held while they make listeners.

The output opens its devices (a USB interface, MIDI outputs and the MIDI
source, Hue bridges) through the `output::devices::Devices` it was made
with, and the console lists serial ports and MIDI outputs and pairs with
a bridge through it too. `Output::start` has the real ones; a manual
output (`Output::manual`, tests) has stand-ins that open nothing and keep
the MIDI bytes that would have gone out, so the same code runs in tests
with no hardware, as it does for the network.

**Views, `ui/view/`.** One module per region of the window, each rendering
from the console's state and sending what the user does back to it:
`title_bar`, `cues`, `live`, `programmer`, `color_picker`, `pan_tilt`,
`patch`, `playback`, `status_bar` and `settings`. `view/mod.rs` lays them
out and binds the actions.

**Shared pieces.** `widgets` (buttons, pills, fields, sliders), `theme`
and `icons` are `airsplice-ui`'s, in the airsplice-common repository, and
every Airsplice app uses them: change them there. `color` (hue,
saturation and brightness; hex; RGB to RGBW) is this app's own.

## Tests

| Where | What |
|---|---|
| beside the code, `#[cfg(test)] mod tests` | the show, the engine, packets, the models (the console's among them: the type editor, the add form, Hue pairing, the remote listener) |
| `src/desk/` | GO, fades, follows, cues' OSC and MSC, the master and blackout, Record, blind, effects by hand and blind, the programmer's colors and retyping a patched fixture, driven on a desk with a manual output at chosen times and checked on the show and on the Art-Net, sACN, OSC and MIDI Show Control bytes it would send |
| `src/remote.rs` | OSC addresses and their commands, malformed packets, and the listener on a port of its own |
| airsplice-common's `crates/remote/`, `crates/midi/` | OSC and MSC written and read; MIDI outputs |
| `src/ui/console/tests/` | the whole window on GPUI's test platform, driven by clicks, keys and drags, by area, on a manual output: DMX levels are read from the Art-Net packets it would send |
| `src/output/mod.rs` | DMX and OSC reaching a socket on this computer, on ports of their own |
| `src/output/hue/` | pairing, fades and streaming against a stand-in bridge on this computer, over TLS and DTLS; with `cargo test -- --ignored openssl`, the DTLS handshake against OpenSSL's server |
