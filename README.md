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

A tile marked **FX** has an effect running on it: red when it was started
by hand, blue when it is a cue's.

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

**Effects.** An effect moves a look by itself: a waveform run on the
intensity, the color or the pan and tilt of some fixtures, around the
values they have. Intensity at 50% with a Pulse of size 20% goes from 30%
to 70% and back, and never past 0% or 100%. With channels selected, the
programmer's **Effects** section offers the presets those fixtures can run:

| Preset | Does | On fixtures with |
|--------|------|------------------|
| Pulse | Intensity up and down smoothly, every fixture together | intensity |
| Wave | The same, each fixture a little behind the one before: one wave across them | intensity |
| Chase | One fixture up at a time, the rest down, stepping along them | intensity |
| Flicker | Intensity wandering at random, smoothly, each fixture its own way | intensity |
| Rainbow | The color going round the color wheel, one rainbow across the fixtures | color mixing (red, green and blue, with or without white, or cyan, magenta and yellow) |
| Circle | Pan and tilt going round where the head points | pan and tilt |
| Pan sweep, Tilt sweep | Pan, or tilt, from side to side | pan, or tilt |

Click a preset to start it on the selected fixtures that can run it, in
channel order; a fixture without the parameter is left out. It runs at
once, with no cue: this is how to busk. Click it again, or **Stop**, to stop
it. Wheels, macros and a fixture's own strobe and effect channels have no
effects run on them. A fixture runs one effect on its intensity, one on its
color and one on its position at a time; starting another takes the place
of the one before.

Each running effect has three values, clicked and typed like any other:

| Value | Means |
|-------|-------|
| Rate | Cycles a second, 0 to 10: `0.5` is one cycle every two seconds. Type the seconds a cycle takes with an `s`: `4s` |
| Size | How far it swings either side of the fixture's own value, as a percentage of the whole range. For Rainbow, how much of the color is the rainbow's: at 50% it is half way from the fixture's own color |
| Spread | How much of a cycle the fixtures are apart, from the first to the end of the line: `0` is all together, `1` one whole wave across them, `2` two waves, and a negative number runs the other way. A Chase with a spread of 1 has one fixture up at a time |

Changing a value changes the effect on every fixture running it, and the
effect carries on from where it is in its cycle.

An effect started by hand is a programmer value like a level: it shows in
red, **Clear** clears it, and **Record** and **Update** store it in a cue.
Stopping a cue's effect by hand is one too, and is recorded as the cue
stopping it. In a cue, an effect starts when the cue goes, grows to its
size over the cue's fade, and tracks: it runs on, in step, through later
cues until one starts another effect on the same fixtures or stops it,
and then it goes out over that cue's fade. BACK brings back whatever the
cue before had running, and Release fades effects out with everything
else. Recording, updating and deleting are cue only for effects as for
values: a later cue that relied on an effect carrying through is given it.
The cue editor says what a cue starts and stops, and effects can be set
blind. The grand master and Blackout apply to an effect on intensity as
to any intensity.

**Custom presets and the timeline.** Beside the built-in presets a show
keeps presets of your own, drawn on a timeline. In the Effects section,
**+ New** makes one and opens it in the timeline, which lies across the
window over the playback bar; the slider button beside a custom preset's
name opens that one. **Copy to edit**, beside a running Pulse, Wave, Chase,
Circle, Pan sweep or Tilt sweep, makes a custom preset that does the same
(with the rate, size and spread it is running at) to change from there. A
Chase is copied for the number of fixtures it is running on. Flicker is
random and Rainbow goes round the color wheel, which points cannot say, so
those two have no copy.

A custom preset is one cycle of motion. It has a **track** for each thing
it drives: Intensity, Color, Pan and Tilt, one of each at most. A track has
**points** along the cycle, and each point has:

| | Means |
|---|---|
| At | Where in the cycle, 0 to 1 |
| Value | On Intensity, Pan and Tilt: how far from the fixture's own value, -1 to 1. The effect's Size scales it (a point at 1 with a Size of 20% is 20% up), and the result never passes the ends of the range. On Color: a color, typed as hex; Size is how much of the fixture's color becomes it, as with Rainbow |
| Curve | How it gets to the next point: **Smooth** (eased), **Linear** (at an even pace) or **Step** (held, then a jump) |

The cycle loops: after the last point a track goes on to the first, so
nothing jumps unless a Step asks for it. One point alone is that value all
the time, and a track with no points does nothing. Two smooth points, one
up and one down, are a sine wave.

In the timeline the ruler is one cycle, with the seconds at the preset's
rate, and each track is a row with its name at the left:

| To | Do |
|----|----|
| Add a track, or take one off | Click its name under the rows; click the cross beside a row's name |
| Add a point | Click on a row. It starts at the value the curve has there |
| Move a point | Drag it sideways for its time and up or down for its value. It keeps to the ruler's ticks (sixteenths of the cycle, finer when zoomed in) and steps of 0.05; hold Shift for small steps. It cannot pass the points either side of it |
| Type a point's numbers | Click the point, then its At, Value (or Hex) and curve in the row over the ruler |
| Pick a color point's color | Click the point, then its swatch in the row over the ruler (or double-click the point): a picker opens with a saturation and brightness square, a hue strip, the hex and swatches, among them the colors the preset already uses. The stage follows as you drag. Escape or a click outside closes it, and the color stays |
| Zoom in on the cycle | The **+** and **-** buttons double and halve it, from 100% (the whole cycle) to 1600%, and **Fit** shows the whole cycle again. Control and the wheel (Command on macOS) zooms about the pointer. The ruler's ticks and seconds fill in as you go, and a dragged point keeps to the ticks you see |
| Move along a zoomed cycle | Scroll sideways, or hold Shift and turn the wheel. The track names stay where they are. The view does not follow the playhead |
| Remove a point | Click it and press Delete or Backspace, or click **Remove** |
| Name it, and set what it starts with | Type its Name, Rate, Size and Spread over the ruler. They are what an effect running it starts with; a cue's effect keeps its own |
| See it run | Select fixtures and click **Play**: it runs on them as an effect by hand, so the stage and the tiles show it, and the playhead keeps step with the first fixture. **Stop** takes off what Play started and leaves what the cues run |
| Look at one moment | Press or drag on the ruler: the preview is held at that moment of the cycle. Let go and it runs on if it was running; if it was not, it stays held until you click Play |
| Put it back | **Revert** puts the preset back as it was when the timeline was opened on it |
| Copy or delete it | **Duplicate** and **Delete**. Deleting one that cues start asks first, and takes it out of those cues |

Drag the timeline's top edge to make it taller, and click **Timeline** to
fold it down to its heading. A preset changed while it runs changes on
stage at once. There is no undo: a drag is one change, and Revert is the
way back.

A custom preset's button starts and stops it on the selection as a
built-in one's does, and it is recorded, tracked, released and brought
back by BACK the same way. One with tracks for several things (intensity
and pan, say) runs on each of them, started together; each then has its
own Rate, Size and Spread in the programmer. Cues refer to a custom preset
by a number of its own, so renaming it changes nothing in them. Presets are
saved in the show file.

**Playback.** GO fades from whatever is on stage (even mid-fade) to the next
cue. BACK returns to the cue before in one second, sending no triggers.
Release fades the cue list out. The master scales every intensity, and
Blackout takes them to zero. Position and color hold. Clip and Control, color
and gobo wheels, macros and a fixture's own effect channels snap to their new
values at the start of a fade, as desks do.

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

[Effects](#how-it-works) on Hue lights look coarser the Standard way: a
bridge still passes on about ten changes a second however fast the levels
move, so each light is sent where the effect has got to when its turn
comes, and a quick chase across many lights skips steps. Slow effects on a
few lights read well. In an entertainment area effects run as they do on
DMX.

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
- Effects run across the selection in channel order, and remote control
  does not start or stop them except through the cues they are in.
- A custom preset is one cycle on tracks for intensity, color, pan and
  tilt: no other parameters, no cycles of different lengths in one preset,
  and colors blend in red, green and blue. Flicker and Rainbow cannot be
  copied into one. Zoomed in, the timeline does not follow the playhead
  or scroll by itself when a point is dragged to its edge.
- No undo. In the timeline, Revert puts a preset back as it was when it
  was opened.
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
