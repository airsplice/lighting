# airsplice-lighting

A cue-based lighting console with a dark, GPU-rendered UI, built on GPUI
like [airsplice-player](https://github.com/airsplice/player). It works the
way theatre consoles do (channels, a tracking cue list, GO and BACK) and
is meant to be easy to start with. It sends DMX over Art-Net, sACN or a USB
interface, drives fixtures that take OSC or MIDI and Philips Hue lights,
sends OSC and MIDI Show Control from cues, and takes GO and BACK over OSC.

```sh
cargo run --release
```

On an empty show the console offers **Open the demo show**: a small rig
(six dimmers, four RGBW washes, two moving heads) with three cues.

## How it works

**Patch.** Each fixture gets a channel number, the number you work with, and
where it listens. In the Patch tab, find its type by name in the library,
pick a mode, how many, the first channel and where they go, then **Add**.
Fixtures are numbered and addressed one after another. Names and where they
listen can be typed over, and overlapping DMX addresses are flagged.

The library has:

| Types | From |
|-------|------|
| Dimmer, RGB LED, RGB LED with dimmer, RGBW LED, Moving head, Airsplice Player, Philips Hue light | built in |
| 656 fixtures from 138 manufacturers | the [Open Fixture Library](https://open-fixture-library.org) (MIT licence), shipped with the console |
| GDTF files | **Import GDTF**: the format manufacturers publish |
| Your own | **New type**, the fixture editor |

A fixture listens on DMX (a universe and address), OSC (a host and port) or
MIDI (an output and channel), as its mode says, or is a light on a
[Philips Hue](#philips-hue) bridge. Universes count from 1, as
on desks: universe 1 is Art-Net 0 and sACN 1. An RGB or RGBW LED with no
dimmer of its own gets an Intensity that scales its colors. Patching the
Airsplice Player needs Control, Intensity and Volume switched on in the
player's DMX settings, with a one-channel clip select.

**Fixture editor.** For fixtures no library has, or to change one: a type
has a manufacturer, a model and modes. A mode speaks DMX, OSC or MIDI and
lists its controls:

| Protocol | A control is |
|----------|--------------|
| DMX | a channel from the address, 8, 16 or 24 bit (coarse first) |
| OSC | an address, sent a float from a minimum (level 0) to a maximum (level 1) |
| MIDI | a control change, note, program change or pitch bend |

Each control says what it does (intensity, red, pan, gobo and so on), its
default, and for DMX and MIDI, named ranges ("Strobe slow to fast"). Click a
fixture's type in the patch to edit it. The console's own and the Open
Fixture Library's types are edited as a copy, which the fixture's type moves
onto; cues keep their values, and follow a control that is renamed. Types
made or imported are kept in the configuration folder, beside the working
show.

**Live.** Every channel is a tile showing its intensity. Click to select,
shift-click to add to the selection, then use the programmer on the right.
Every value can be clicked and typed: a percentage (`75`, `33.5`, `full`),
or a level 0 to 255 for a clip or control channel. Tab moves to the next
value. With channels selected, typing a number sets their intensity, as on
a desk's keypad (`5` `0` Enter is 50%).

- **Intensity:** a slider, Out, 50 and Full.
- **Color:** Swatches; HSV, a saturation and brightness square with a hue
  strip, plus typed hue, saturation, brightness and hex; or RGB, a slider
  per emitter. An RGBW fixture makes the part of a color the three share
  with its white emitter.
- **Position:** a pad for pan and tilt. Drag the handle to move it from
  where it is (hold Shift for fine moves), or click elsewhere on the pad to
  jump there. Up is more tilt. Center points the head straight.
- **Named ranges:** a control whose type names its ranges, such as the
  Airsplice Player's Control or a gobo wheel, has a button for each (Loop,
  Pause, Stop, and so on), which sets the middle of the range.
- **Everything else** a fixture has (zoom, focus, a strobe) has a slider.

Intensity, color, pan and tilt act on every selected fixture that has them,
whatever its type calls them: one Intensity dims a dimmer's "Dimmer" and an
LED's "Intensity" together, and color reaches every pixel of a bar. Color
on a fixture with cyan, magenta and yellow filters sets those.

Values are colored by where they come from:

| Color | Meaning |
|-------|---------|
| Red | Set by hand (in the programmer) |
| Blue | Raised by the active cue |
| Green | Lowered by the active cue |
| Purple | Carried on from an earlier cue |

**Cues.** **Record** stores what you set by hand as a new cue after the
cue open in the cue editor on the left, or else after the active cue, or at
the end. **Update** adds it to an existing cue: the one open on the left, or
else the active cue. The button names the cue it will update. Neither
changes the stage: stored into the active cue (or a new cue straight after
it), what you set becomes the cue's and the programmer clears; stored
anywhere else, it stays on stage until you Clear. While a fade is running,
Record and Update leave it running: the new cue is where the fade is going
with what you set on it, what you set stays on stage until you Clear, and
GO plays the new cue. After you delete the active cue, its look stays on
stage until the next GO; Record then puts that look into the new cue
(Update leaves it held), so nothing on stage changes. Typing a new number
for a cue that moves it past the active cue (or the active cue past
others) holds the look on stage in the same way, rather than changing it at
once.

**Blind.** To change a cue without playing it, open it and click **Edit
blind** (Cmd-B). The channels show that cue's look, colored by where each
value comes from in it, and whatever you set goes straight into the cue,
cue only, so later cues keep their looks. The stage is not touched, unless
the cue is the one on stage. Opening another cue edits that one blind.
**Done** goes back to the stage.
The cue list tracks: a cue holds only what it changes, and everything else
carries on from the cues before it. Recording, updating and deleting never
change later cues. Where a later cue relied on a value carrying through, it
is given that value itself (recording "cue only"), so editing one look
cannot spoil the rest of the show.

Click a cue to edit its number, label, fade time, follow, OSC and MSC.
Double-click a cue, or use **Go to**, to play it.

Record numbers a cue between its neighbours (2.5 between 2 and 3), as point
cues are on desks: the cues already in the script keep their numbers.
**Renumber**, over the cue list, makes them 1, 2, 3 and on after asking.

| Field | Does |
|-------|------|
| Fade | Seconds to fade into the cue |
| Follow | Seconds after the cue starts that the next one goes by itself |
| OSC | Messages sent when the cue goes, such as `/airsplice/clip/2`; several separated by `;` |
| MSC | A MIDI Show Control command sent when the cue goes, such as `GO 2` |

OSC arguments: whole numbers are sent as ints, other numbers as floats, the
rest as strings (in double quotes when they contain spaces). MSC commands:
GO, STOP, RESUME, LOAD and GO_OFF take an optional cue number and cue list;
ALL_OFF and RESET take none; FIRE takes a macro number.

**Playback.** GO fades from whatever is on stage (even mid-fade) to the next
cue. BACK returns to the cue before in one second, sending no triggers.
Release fades the cue list out. The master scales every intensity, and
Blackout takes them to zero. Position and color hold. Clip and Control, color
and gobo wheels, macros and effects snap to their new values at the start of
a fade, as desks do.

## Keys

| Key | Does |
|-----|------|
| Space | GO |
| Shift-Space | BACK |
| F / O | Selected channels to full / out |
| Escape | Deselect (or close the settings) |
| Cmd-A | Select every channel |
| Cmd-R | Record |
| Cmd-U | Update |
| Cmd-Backspace | Clear what you set by hand |
| 0 to 9 | Type the selected channels' intensity |
| Tab / Shift-Tab | The next / previous value while typing one |
| Cmd-Shift-R | Renumber the cues |
| Cmd-B | Edit the open cue blind, or stop |
| Cmd-1 / Cmd-2 | Live / Patch |
| Cmd-, | Settings |
| Cmd-N, Cmd-O, Cmd-S, Cmd-Shift-S | New, open, save, save as |

Single keys do nothing while typing in a field, so Space types a space there.

## Remote control

Show software and control surfaces can run playback over OSC. Switch it on
in Settings > Show control > Remote control; it is off until you do. The
port is 8200 unless changed, so the console can run beside
airsplice-player (8000) and airsplice-graphics (8100). Whether it listens,
and the port, belong to this computer, not the show.

Everything is under `/airsplice/lighting`:

| Address | Arguments | Does |
|---|---|---|
| `/go` | none, or a button's press | GO |
| `/go/<cue>` | none, or a button's press | go to that cue: `/go/2`, `/go/2.5` |
| `/back` | none, or a button's press | BACK |
| `/release` | none, or a button's press | fade the cue list out |
| `/blackout` | 1 or 0; none flips it | Blackout on or off |
| `/master` | 0 to 1 | the grand master |

A button that sends 1 when pressed and 0 when released fires once, on the
press. A cue is named in the address, not as an argument, so a button's 1
on `/go` is GO and not cue 1. Anyone on the network who can reach the port
can run the show: there is no password, as with OSC everywhere.

## Output

Set in Settings (Cmd-,), which have four tabs, picked on the left: DMX,
Show control (OSC and MIDI Show Control), Philips Hue and Startup.

- **DMX:** Art-Net or sACN, 40 times a second. Leave **Send to** empty to
  broadcast Art-Net on every network this computer is on, or to send sACN to
  each universe's multicast group. Type an IP address (optionally with a
  port) to send to one node. On a computer with several networks, name the
  one to send from in **Network** (its name, such as `en0`, or its address);
  empty broadcasts on every network and leaves sACN multicast to the
  computer's routing. Or a USB interface, for one universe: **USB
  Pro** for an Enttec DMX USB Pro or another interface speaking its
  protocol, **Open DMX** for an FTDI Open DMX cable.
- **OSC and MIDI fixtures** are sent a control's value when it changes.
- **OSC:** the host and port each cue's messages go to (default
  127.0.0.1:8000).
- **MIDI Show Control:** the device ID (127, the default, reaches every
  device) and command format (All types by default, which every receiver
  answers). On macOS the console is a MIDI input named "airsplice-lighting"
  that other apps on the computer can listen to.

- **Philips Hue:** the bridges this computer is paired with, and how each
  is connected to: Standard, or one of its entertainment areas.
- **Startup:** Bring back the stage as you left it (on to begin with)
  brings the stage back as it was when the console was last open: the cue
  you were in, levels set by hand, the grand master and Blackout, at once
  and with no fade. A cue that was waiting to follow by itself waits for
  GO. Off, the console starts dark. This is the computer's setting, not the
  show's.

## Philips Hue

Hue lights are patched and cued like any other fixture, through their
bridge on the local network.

1. In Settings, type the bridge's IP address (the Hue app shows it in the
   bridge's settings) and click **Pair**. When asked, press the round button
   on the bridge; there are 30 seconds to.
2. In the Patch tab, find **Philips Hue light**. Its bridge's lights are
   listed: choose some, then **Add**. Each keeps its name, and gets the
   controls it has: Intensity with red, green and blue; Intensity with
   Color temperature (0% is warm, 100% cool); or Intensity alone.

Once patched, the console sets the light: with nothing set it is off, as a
dimmer would be. Clicking a fixture's light in the patch moves it to the next
light of its kind that is not patched, for a show opened with other lights.

Each bridge is connected to in one of two ways, chosen in Settings:

- **Standard** (to begin with): the bridge passes on about ten changes a
  second, shared by all its lights. Each light glides from one change to the
  next, so slow fades are smooth however many lights there are. A quick
  fade, a snap or a Blackout reaches many lights one after another: 20 take
  about two seconds. It works with every light.
- **Entertainment:** the lights of one entertainment area are streamed to
  together, 50 times a second, so snaps, quick fades and Blackout land at
  once. Make the area in the Hue app first (Settings, Entertainment areas);
  it then appears in Settings here, after a click on the refresh button if
  need be. An area takes a limited number of lights (the Hue app says how
  many), a bridge streams to one area at a time, and only one app can
  stream to it: if another takes the area, the console says so and tries
  again every few seconds. Lights outside the area, and all of them while
  the stream cannot be had, are sent the Standard way. A bridge paired
  before this version gave no key for streaming: forget it and pair it
  again.

The keys a bridge gives, and how it is connected to, are kept in the configuration folder (`hue.json`),
readable by you alone, and never in a show. If the bridge's address changes,
pair it again at the new one: shows know it by its ID.

## With airsplice-player

The defaults reach a player on the same computer:

- **OSC:** in the player, Settings > Remote > Listen for OSC (port 8000).
  The demo show's cues play clips 1 and 2, then stop.
- **MSC:** in the player, Listen for MIDI Show Control. Give a cue `GO 2`.
- **DMX:** in the player, Listen for DMX (Art-Net, universe 0, address 1)
  with Control, Intensity and Volume on. In the console, patch an
  Airsplice Player fixture at universe 1, address 1. Its Clip and Control
  then come from cues. The demo rig starts at address 101, clear of it.

## Shows

The show being worked on is kept between launches, in the configuration
folder (`~/Library/Application Support/airsplice-lighting` on macOS).
**Save**, by the show's name in the title bar (Cmd-S, or File > Save),
writes an `.airsplice` file with the show under `lighting`. A dot after
the show's name means changes not yet saved. New and Open ask before
replacing a show with unsaved changes.

The console's own files in that folder (the working show `working.json`,
the stage `stage.json`, the remote control settings `remote.json`, the
sACN id `sacn.json` and the paired Hue bridges `hue.json`) each name their
version. One that cannot be read, or that a newer version of the console
wrote, is never used as if it were empty and never written over: it is
set aside beside itself (`working.rejected.json`, then
`working.rejected-2.json`), the console starts without it, and the status
bar says which file and why.

Saving is done in the background, so the window and the lights never wait
for it. Two tools saving the same file take turns; if another one still
holds the file after 5 seconds, the save fails with a message in the
status bar (another Airsplice tool is saving this show) and the show stays
marked unsaved. A change made while a save is under way stays marked
unsaved.

**One file for the whole show.** Every Airsplice tool reads and writes
`.airsplice` files: the player's playlist under `player`, the graphics
project under `graphics`, this show under `lighting` and the monitors
under `display`. Each tool opens its own section and keeps the others
(and any key it does not know) when it saves, so one file carries the
whole show and can be opened in every tool. The file and each section
have a `version`; a section from a newer version is refused rather than
misread, and a file without a lighting show in it is not opened.

The format is described in [docs/file-format.md](docs/file-format.md).

## Known limitations

- One cue list, with one fade time per cue (no split up and down times).
- No undo.
- MIDI Show Control out is macOS only for now. MIDI fixtures work on macOS,
  Linux (ALSA) and Windows.
- USB DMX interfaces and MIDI fixtures have been tested against pseudo
  terminals and virtual MIDI ports, not real hardware. An Open DMX cable's
  break timing comes from the OS, so a busy computer can make fixtures
  flicker, as in other software. A USB interface sends one universe.
- GDTF: only a mode's first DMX address is read; a fixture that takes a
  second address (multi-break) loses those channels, and says so.
- Philips Hue has been tested against a stand-in bridge on this computer,
  not real hardware; the encrypted stream also against OpenSSL. Smart plugs
  are not supported, a gradient light is one color along its length, and
  bridges are not searched for. Quitting leaves a streamed area as it was
  lit until the bridge gives the stream up, about ten seconds later.
- Serial ports and MIDI out on Windows have been type-checked, not run.
- Typed fields add and delete at the end only (no cursor movement).
- Channels are selected with the mouse; there is no command line yet.

## Development

The crates shared with the other tools come from
[airsplice-common](https://github.com/airsplice/common), which Cargo fetches. How
to build, the checks to run before a push, and how the code is laid out
are in [docs/development.md](docs/development.md) and
[docs/architecture.md](docs/architecture.md).
