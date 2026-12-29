# File format

Shows are saved in `.airsplice` files: the versioned YAML documents
Airsplice tools share, described in airsplice-common's
`crates/file/README.md`. The show is the `lighting` section. One file can
hold the whole show: airsplice-player's playlist (`player`),
airsplice-graphics' project (`graphics`) and airsplice-display's monitors
(`display`) too. Each tool opens its own section and keeps the others, and
any key it does not know, when it writes the file back.

```yaml
version: 1
lighting:
  version: 1               # the lighting section's version
  output:
    protocol: artnet       # sacn, usb_pro or open_dmx
    osc_host: 127.0.0.1
    osc_port: 8000
    msc_device: 127
    msc_format: all        # lighting, video or all
  patch:
  - channel: 21
    name: Spot 1
    type: airsplice/moving-head
    mode: 8 channels
    at:
      dmx:
        universe: 1
        address: 141
  cues:
  - number: 2.5
    label: Night
    fade: 5                # seconds
    follow: 2              # seconds after it starts, optional
    moves:                 # only what the cue changes, 0 to 1
      21: {Intensity: 0.8, Pan: 0.35, Tilt: 0.6}
    effects:               # the effects the cue starts, optional
    - preset: circle       # pulse, wave, chase, flicker, rainbow, circle, pan_sweep or tilt_sweep
      rate: 0.25           # cycles a second
      size: 0.1            # how far it swings, 0 to 1
      channels: [21]       # the fixtures it runs across, in order
    - preset: 1            # a custom preset, by its id under presets
      drives: intensity    # which of the things it has a track for
      channels: [21]
    release:               # the effects from earlier cues it stops, optional
      intensity: [21]      # by what they drive: intensity, color or position
    osc: /airsplice/clip/2
    msc: GO 2
  presets:                 # the custom presets, optional
  - id: 1
    name: Breathe
    rate: 0.5              # what an effect running it starts with
    size: 0.2
    intensity:             # a track: its points through one cycle
    - {at: 0.25, value: 1}
    - {at: 0.75, value: -1, curve: linear}
  types:
  - key: airsplice/moving-head
    manufacturer: ''
    model: Moving head
    modes:
    - name: 8 channels
      protocol: dmx
      controls:
      - {name: Pan, attribute: pan, dmx: [1, 2], default: 0}
      - {name: Tilt, attribute: tilt, dmx: [3, 4], default: 0}
      - {name: Intensity, attribute: intensity, dmx: [5], default: 0}
      - {name: Red, attribute: red, dmx: [6], default: 0}
      - {name: Green, attribute: green, dmx: [7], default: 0}
      - {name: Blue, attribute: blue, dmx: [8], default: 0}
```

## `lighting`

| Key | Meaning |
|---|---|
| `version` | the section's version, 1 |
| `output` | where DMX, OSC and MIDI Show Control go |
| `patch` | the fixtures, by channel |
| `cues` | the cues, in order |
| `presets` | the [custom presets](#presets): effects drawn in this show; optional |
| `types` | the fixture types the patch uses |

The section's `version` changes only when one of its keys changes meaning
or shape; adding an optional key does not change it. A show from a newer
version is refused before anything else in it is read. A section without
one is version 1.

A show that is read is checked first (`Show::checked`). It is refused,
naming what is wrong, when a DMX fixture has a universe outside 1 to
63999 or an address outside 1 to 512, a MIDI fixture a channel outside 1
to 16, two fixtures one channel number, or a fixture type fails its own
check (such as a DMX channel outside 1 to 512). A `usb_universe` outside
1 to 63999 becomes 1, an `msc_device` above 127 becomes 127, a negative or
non-numeric `fade` becomes 0, a `follow` like that is dropped, and a
level that is not a number is dropped; each is logged. A fixture that
runs past address 512 is kept: the channels past 512 are not sent. The
same checks apply to the working show kept between launches; one that
fails is set aside as `working.rejected.json` (`working.rejected-2.json`
when that name is taken) and the console starts empty, saying so.

### `output`

| Key | Meaning |
|---|---|
| `protocol` | `artnet`, `sacn`, `usb_pro` (an Enttec DMX USB Pro or an interface speaking its protocol) or `open_dmx` (an FTDI Open DMX cable) |
| `dmx_host` | an IP address (optionally with a port) to send Art-Net or sACN to; absent to broadcast Art-Net or multicast sACN |
| `dmx_interface` | the network interface Art-Net broadcast and sACN multicast go out of, by name (`en0`) or IPv4 address; absent for Art-Net on every network and sACN where the computer routes multicast |
| `usb_port` | the USB interface's serial port |
| `usb_universe` | the universe the USB interface sends; absent for 1 |
| `osc_host`, `osc_port` | where cues' OSC goes |
| `msc_device` | 0 to 111, or 127 for every device |
| `msc_format` | `lighting`, `video` or `all` |

### `patch`

| Key | Meaning |
|---|---|
| `channel` | the number the designer works with |
| `name` | the fixture's name |
| `type` | its type's `key`, among `types` |
| `mode` | the name of one of its type's modes |
| `at` | where it listens: `dmx` with `universe` (from 1, as desks count: Art-Net 0, sACN 1) and `address` (1 to 512); `osc` with `host` and `port`; `midi` with `port` (a MIDI output's name) and `channel` (1 to 16); or `hue` with `bridge` (a Philips Hue bridge's ID) and `light` (the light's ID on it). The bridge's address and key are not in the show |

### `cues`

| Key | Meaning |
|---|---|
| `number` | 1, 2.5, 10.25: up to three decimals |
| `label` | optional |
| `fade` | seconds to fade into the cue |
| `follow` | seconds after the cue starts that the next goes by itself; optional |
| `moves` | by channel, the values the cue changes, 0 to 1, by the name of the fixture's control (`Intensity`, `Red`, `Gobo wheel`) |
| `effects` | the [effects](#effects) the cue starts; optional |
| `release` | the effects from earlier cues the cue stops: the channels, under what the effects drive (`intensity`, `color` or `position`); optional |
| `osc` | OSC messages sent when the cue goes, separated by `;` |
| `msc` | a MIDI Show Control command sent when the cue goes |

A cue holds only what it changes; every other value carries on from the
cues before it. A fixture with colors and no dimmer of its own also has an
`Intensity`, which scales its colors.

### Effects

An effect is a waveform run on some fixtures' intensity, color or pan and
tilt, around the values they have. A cue lists the ones it starts under
`effects`:

| Key | Meaning |
|---|---|
| `preset` | `pulse`, `wave`, `chase` or `flicker` (on intensity), `rainbow` (on color), `circle`, `pan_sweep` or `tilt_sweep` (on position); or a number, the `id` of one of the show's [custom presets](#presets) |
| `drives` | with a custom preset, which of the things it has a track for this effect drives: `intensity`, `color` or `position` (its pan and tilt tracks together). Required with one, and not written with a built-in preset. A custom preset with tracks for several things is started as one effect for each |
| `rate` | cycles a second, 0 to 10; absent for 1 |
| `size` | how far it swings either side of the fixture's own value, as a part of the parameter's range, 0 to 1 (for `rainbow`, how much of the color is the rainbow's); absent for 1 |
| `spread` | how much of a cycle the fixtures are apart, from the first to the end of the list: 0 all together, 1 one wave across them, negative the other way, -16 to 16; absent for 0 |
| `phase` | where in its cycle it starts, in cycles, 0 to 1; absent for 0 |
| `channels` | the fixtures it runs across, in order: a fixture's place in the list is its place in the spread |
| `only` | the channels of `channels` the cue starts it on, when not all of them; absent for all. The console writes it when a cue has to put back part of an effect, so those fixtures keep their places in the whole list |

What an effect does at a moment follows from these, a fixture's place in
`channels` and the time since the cue went, and nothing else. An effect
tracks like a value: it runs on through later cues until one starts
another effect driving the same thing on a fixture, or lists the fixture
under `release`. Two effects with the same keys are the same effect: a cue
that starts what is already running leaves it running, in step. A fixture
that has not got what a preset drives is passed over.

A rate, size, spread or phase outside its range, or not a number, is
brought into range when the show is read, a channel listed twice is kept
once, and an effect whose `only` names none of its `channels` is dropped;
each is logged.

### `presets`

The show's custom presets: effects drawn in the console's timeline. Each
is one cycle of motion, as points on tracks. The key is absent in a show
with none.

| Key | Meaning |
|---|---|
| `id` | the number effects refer to it by (`preset: 1`). It stays when the preset is renamed; no two presets share one |
| `name` | what it is called in the console; no two presets share one, nor a built-in preset's |
| `rate`, `size`, `spread` | what an effect running it starts with, as an effect's own; absent for 1, 1 and 0. A cue's effect keeps its own once recorded |
| `intensity`, `color`, `pan`, `tilt` | a track each: its points, in the order they come in the cycle. Absent when the preset has no such track; `pan` and `tilt` both drive position |

A point:

| Key | Meaning |
|---|---|
| `at` | where in the cycle, 0 to 1 |
| `value` | on `intensity`, `pan` and `tilt`: how far from the fixture's own value, -1 to 1, which the effect's `size` scales; the result is held to the parameter's range |
| `color` | on `color`: red, green and blue, each 0 to 1. The effect's `size` is how much of the fixture's color becomes it, as with `rainbow` |
| `curve` | how it gets to the next point: `smooth` (eased, as half a sine wave is), `linear` (at an even pace) or `step` (held, then a jump); absent for `smooth` |

The cycle loops: the last point goes on to the first, so there is no jump
unless a `step` asks for one. A track with one point is that value all the
time, and a track with no points does nothing. Colors blend in red, green
and blue.

When the show is read, a point whose `at`, `value` or `color` is not a
number, or that has a `color` on a level track or a `value` on `color`, is
dropped; the rest are held to their ranges and put in order of `at`; a
track keeps its first 256 points; a preset whose `id` is missing or
another's is given a new one, and one whose name is missing or another's
is renamed; each is logged. An effect whose `preset` is a number the show
has no preset for is kept and does nothing, and the console says which cue
starts it when the show is opened.

### `types`

The fixture types the patch uses, written out so the show opens without
the library it was made with. They are airsplice-fixture's types (airsplice-common's `crates/fixture`):

| Key | Meaning |
|---|---|
| `key` | unique: `airsplice/...` for the console's own types, `ofl/<manufacturer>/<fixture>` for the Open Fixture Library's, `gdtf/<file>` for imported ones, `own/<id>` for those made here |
| `manufacturer`, `model` | its name |
| `modes` | each with a `name`, a `protocol` (`dmx`, `osc`, `midi` or `hue`) and its `controls` |

A control has a `name` (unique in its mode), an `attribute` (what it does:
`intensity`, `red`, `pan`, `gobo` and so on), its address, a `default` and
optional `ranges`. Its address is one of:

| Key | Meaning |
|---|---|
| `dmx` | channels from the fixture's address (1 is the address itself), coarse first: one for 8 bit, two for 16, three for 24 |
| `osc` | `path`, and the float sent at level 0 (`min`) and 1 (`max`) |
| `midi` | `{cc: n}`, `{note: n}`, `program` or `pitch`, on the fixture's channel |
| `hue` | the part of a Philips Hue light's state: `brightness`, `red`, `green`, `blue` or `temperature` (a white, warm to cool) |

`default` and each range's `from` and `to` are in the control's own steps
(0 to 255 for an 8-bit channel). A range also has a `label`.
