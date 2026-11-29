//! The demo show: a small rig and three cues to try the console with.

use airsplice_fixture::Destination;

use super::{Cue, CueNumber, Moves, Param, Show, library};

impl Show {
    /// A small rig and three cues to try the console with. The rig starts
    /// at address 101, clear of airsplice-player's own default (1), and
    /// the cues send it OSC.
    pub fn demo() -> Show {
        let mut show = Show::default();
        let types = library::builtin();
        let mut add = |key: &str, count: u32, channel: u32, address: u16| {
            let t = types.iter().find(|t| t.key == key).expect("a built-in type");
            show.add_fixtures(t, &t.modes[0].name, count, channel, Destination::Dmx { universe: 1, address }).expect("fits");
        };
        add("airsplice/dimmer", 6, 1, 101);
        add("airsplice/rgbw", 4, 11, 121);
        add("airsplice/moving-head", 2, 21, 141);
        for (i, name) in ["Front L", "Front C", "Front R", "Back L", "Back C", "Back R"].iter().enumerate() {
            show.patch[i].name = (*name).into();
        }
        let set = |moves: &mut Moves, channels: &[u32], values: &[(Param, f32)]| {
            for c in channels {
                moves.entry(*c).or_default().extend(values.iter().copied());
            }
        };
        let mut warm = Moves::new();
        set(&mut warm, &[1, 2, 3], &[(Param::INTENSITY, 0.7)]);
        set(&mut warm, &[11, 12, 13, 14], &[(Param::INTENSITY, 0.5), (Param::RED, 1.0), (Param::GREEN, 0.55), (Param::BLUE, 0.1), (Param::WHITE, 0.2)]);
        let mut night = Moves::new();
        set(&mut night, &[1, 2, 3], &[(Param::INTENSITY, 0.2)]);
        set(&mut night, &[4, 5, 6], &[(Param::INTENSITY, 0.6)]);
        set(&mut night, &[11, 12, 13, 14], &[(Param::RED, 0.15), (Param::GREEN, 0.25), (Param::BLUE, 1.0), (Param::WHITE, 0.0)]);
        set(&mut night, &[21, 22], &[(Param::INTENSITY, 0.8), (Param::PAN, 0.35), (Param::TILT, 0.6)]);
        let mut out = Moves::new();
        set(&mut out, &[1, 2, 3, 4, 5, 6, 11, 12, 13, 14, 21, 22], &[(Param::INTENSITY, 0.0)]);
        show.cues = vec![
            Cue { number: CueNumber::whole(1), label: "Warm open".into(), moves: warm, osc: "/airsplice/clip/1".into(), ..Cue::default() },
            Cue { number: CueNumber::whole(2), label: "Night".into(), fade: 5.0, moves: night, osc: "/airsplice/clip/2".into(), ..Cue::default() },
            Cue { number: CueNumber::whole(3), label: "Blackout".into(), moves: out, osc: "/airsplice/stop".into(), ..Cue::default() },
        ];
        show
    }
}
