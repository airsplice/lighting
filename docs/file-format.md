# File format

Shows are saved in `.airsplice` files: the versioned YAML documents
AirSplice tools share, described in airsplice-player's
`crates/file/README.md`. The show is the `lighting` section. One file can
hold airsplice-player's playlist (`player`) too, and each tool keeps the
other's section, and any key it does not know, when it writes the file
back.

```yaml
version: 1
lighting:
  version: 1               # the lighting section's version
  output:
    protocol: artnet       # or sacn
    osc_host: 127.0.0.1
    osc_port: 8000
    msc_device: 127
    msc_format: all        # lighting, video or all
  patch:
  - channel: 21
    name: Spot 1
    kind: moving_head      # dimmer, rgb, rgb_dimmer, rgbw, moving_head, player
    universe: 1
    address: 141
  cues:
  - number: 2.5
    label: Night
    fade: 5                # seconds
    follow: 2              # seconds after it starts, optional
    moves:                 # only what the cue changes, 0 to 1
      21: {intensity: 0.8, pan: 0.35, tilt: 0.6}
    osc: /airsplice/clip/2
    msc: GO 2
```

## `lighting`

| Key | Meaning |
|---|---|
| `version` | the section's version, 1 |
| `output` | where DMX, OSC and MIDI Show Control go |
| `patch` | the fixtures, by channel |
| `cues` | the cues, in order |

The section's `version` changes only when one of its keys changes meaning
or shape; adding an optional key does not change it. A show from a newer
version is refused before anything else in it is read. A section without
one is version 1.

### `output`

| Key | Meaning |
|---|---|
| `protocol` | `artnet` or `sacn` |
| `dmx_host` | an IP address (optionally with a port) to send DMX to; absent to broadcast Art-Net or multicast sACN |
| `osc_host`, `osc_port` | where cues' OSC goes |
| `msc_device` | 0 to 111, or 127 for every device |
| `msc_format` | `lighting`, `video` or `all` |

### `patch`

| Key | Meaning |
|---|---|
| `channel` | the number the designer works with |
| `name` | the fixture's name |
| `kind` | `dimmer`, `rgb`, `rgb_dimmer`, `rgbw`, `moving_head` or `player` |
| `universe` | from 1, as desks count (Art-Net 0, sACN 1) |
| `address` | 1 to 512 |

### `cues`

| Key | Meaning |
|---|---|
| `number` | 1, 2.5, 10.25: up to three decimals |
| `label` | optional |
| `fade` | seconds to fade into the cue |
| `follow` | seconds after the cue starts that the next goes by itself; optional |
| `moves` | by channel, the values the cue changes, 0 to 1: `intensity`, `red`, `green`, `blue`, `white`, `pan`, `tilt`, `clip`, `control`, `volume` |
| `osc` | OSC messages sent when the cue goes, separated by `;` |
| `msc` | a MIDI Show Control command sent when the cue goes |

A cue holds only what it changes; every other value carries on from the
cues before it.

## Older shows

Shows saved as `.airlight` (JSON) by the console before its first release
still open. Saving one writes an `.airsplice` file.
