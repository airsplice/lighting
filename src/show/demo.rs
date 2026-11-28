//! The demo show: a small rig and three cues to try the console with.

use super::{Cue, CueNumber, FixtureKind, Moves, Param, Show};

impl Show {
    /// A small rig and three cues to try the console with. The rig starts
    /// at address 101, clear of airsplice-player's own default (1), and
    /// the cues send it OSC.
    pub fn demo() -> Show {
        let mut show = Show::default();
        show.add_fixtures(FixtureKind::Dimmer, 6, 1, 1, 101).expect("fits");
        for (i, name) in ["Front L", "Front C", "Front R", "Back L", "Back C", "Back R"].iter().enumerate() {
            show.patch[i].name = (*name).into();
        }
        show.add_fixtures(FixtureKind::Rgbw, 4, 11, 1, 121).expect("fits");
        show.add_fixtures(FixtureKind::MovingHead, 2, 21, 1, 141).expect("fits");
        let set = |moves: &mut Moves, channels: &[u32], values: &[(Param, f32)]| {
            for c in channels {
                moves.entry(*c).or_default().extend(values.iter().copied());
            }
        };
        let mut warm = Moves::new();
        set(&mut warm, &[1, 2, 3], &[(Param::Intensity, 0.7)]);
        set(&mut warm, &[11, 12, 13, 14], &[(Param::Intensity, 0.5), (Param::Red, 1.0), (Param::Green, 0.55), (Param::Blue, 0.1), (Param::White, 0.2)]);
        let mut night = Moves::new();
        set(&mut night, &[1, 2, 3], &[(Param::Intensity, 0.2)]);
        set(&mut night, &[4, 5, 6], &[(Param::Intensity, 0.6)]);
        set(&mut night, &[11, 12, 13, 14], &[(Param::Red, 0.15), (Param::Green, 0.25), (Param::Blue, 1.0), (Param::White, 0.0)]);
        set(&mut night, &[21, 22], &[(Param::Intensity, 0.8), (Param::Pan, 0.35), (Param::Tilt, 0.6)]);
        let mut out = Moves::new();
        set(&mut out, &[1, 2, 3, 4, 5, 6, 11, 12, 13, 14, 21, 22], &[(Param::Intensity, 0.0)]);
        show.cues = vec![
            Cue { number: CueNumber::whole(1), label: "Warm open".into(), moves: warm, osc: "/airsplice/clip/1".into(), ..Cue::default() },
            Cue { number: CueNumber::whole(2), label: "Night".into(), fade: 5.0, moves: night, osc: "/airsplice/clip/2".into(), ..Cue::default() },
            Cue { number: CueNumber::whole(3), label: "Blackout".into(), moves: out, osc: "/airsplice/stop".into(), ..Cue::default() },
        ];
        show
    }
}
