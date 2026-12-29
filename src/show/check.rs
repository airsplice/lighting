//! Checking a show that came from outside (a file, or the working copy kept
//! between launches). The console's own fields refuse bad values as they
//! are typed; a file has no such guard, and its numbers reach arithmetic on
//! the DMX thread, so they are looked at once, when the show is read.

use std::collections::BTreeSet;

use airsplice_fixture::Destination;

use super::{Show, MAX_UNIVERSE};

impl Show {
    /// Make a show read from outside safe to use, or say why it cannot be.
    ///
    /// Refused, with a message naming what is wrong: a DMX fixture whose
    /// universe is not 1 to 63999 or whose address is not 1 to 512, a MIDI
    /// channel outside 1 to 16, and a fixture type that fails its own
    /// check (a channel outside 1 to 512 would index outside the universe).
    /// Where a fixture was meant to be is not known, and moving it would
    /// put a light on another's channels, so nothing is guessed.
    ///
    /// Put right, and listed in what is returned: a USB universe outside 1
    /// to 63999 becomes 1, an MSC device above 127 becomes the all-call
    /// (127), a fade that is negative or not a number becomes 0, a follow
    /// that is negative or not a number is dropped, and a level that is not
    /// a number is dropped (the cue then does not set it), and an effect's
    /// rate, size, spread and phase are brought into range (`Effect::check`).
    /// A custom preset's points are held to their ranges and put in order,
    /// ones that are not numbers are dropped, and each preset is given an id
    /// and a name of its own (`Show::check_presets`).
    ///
    /// Said, and left as it is: a cue that starts a custom preset the show
    /// does not have. That effect does nothing, and the preset may yet be
    /// put back.
    ///
    /// Left alone: a fixture whose footprint runs past address 512. An
    /// edited fixture type can legitimately grow into it, the channels past
    /// 512 are not sent, and the patch view shows the conflict.
    pub fn checked(mut self) -> Result<(Show, Vec<String>), String> {
        let mut channels = BTreeSet::new();
        for f in &self.patch {
            if !channels.insert(f.channel) {
                return Err(format!("channel {} is patched twice", f.channel));
            }
            match &f.at {
                Destination::Dmx { universe, address } => {
                    if !(1..=MAX_UNIVERSE).contains(universe) {
                        return Err(format!("channel {} is patched to universe {universe}; universes are 1 to {MAX_UNIVERSE}", f.channel));
                    }
                    if !(1..=512).contains(address) {
                        return Err(format!("channel {} is patched to address {address}; addresses are 1 to 512", f.channel));
                    }
                }
                Destination::Midi { channel, .. } if !(1..=16).contains(channel) => {
                    return Err(format!("channel {} is patched to MIDI channel {channel}; MIDI channels are 1 to 16", f.channel));
                }
                _ => {}
            }
        }
        if let Some(problem) = self.types.iter().find_map(|t| t.problem().map(|p| format!("fixture type {}: {p}", t.key))) {
            return Err(problem);
        }
        let mut fixed = Vec::new();
        if !(1..=MAX_UNIVERSE).contains(&self.output.usb_universe) {
            fixed.push(format!("the USB universe {} is outside 1 to {MAX_UNIVERSE}: now 1", self.output.usb_universe));
            self.output.usb_universe = 1;
        }
        if self.output.msc_device > 127 {
            fixed.push(format!("the MSC device {} is above 127: now 127, every device", self.output.msc_device));
            self.output.msc_device = 127;
        }
        for cue in &mut self.cues {
            if !(cue.fade.is_finite() && cue.fade >= 0.0) {
                fixed.push(format!("cue {}: the fade {} is not a time: now 0", cue.number, cue.fade));
                cue.fade = 0.0;
            }
            if cue.follow.is_some_and(|s| !(s.is_finite() && s >= 0.0)) {
                fixed.push(format!("cue {}: the follow time is not a time: dropped", cue.number));
                cue.follow = None;
            }
            for levels in cue.moves.values_mut() {
                let before = levels.len();
                levels.retain(|_, v| v.is_finite());
                if levels.len() != before {
                    fixed.push(format!("cue {}: values that are not numbers were dropped", cue.number));
                }
            }
            let mut put_right = false;
            let before = cue.effects.len();
            cue.effects.retain_mut(|started| started.check().inspect(|fixed| put_right |= fixed).is_some());
            put_right |= cue.effects.len() != before;
            if put_right {
                fixed.push(format!("cue {}: an effect had numbers or channels no effect can have: put right", cue.number));
            }
        }
        self.check_presets(&mut fixed);
        self.stamp();
        Ok((self, fixed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::show::CueNumber;

    fn hostile(change: impl FnOnce(&mut Show)) -> Result<(Show, Vec<String>), String> {
        let mut show = Show::demo();
        change(&mut show);
        show.checked()
    }

    fn at(show: &mut Show, universe: u16, address: u16) {
        show.patch[0].at = Destination::Dmx { universe, address };
    }

    #[test]
    fn the_demo_show_is_fine_as_it_is() {
        let (show, fixed) = Show::demo().checked().unwrap();
        assert_eq!((show, fixed), (Show::demo(), Vec::<String>::new()));
    }

    #[test]
    fn a_fixture_where_nothing_can_be_is_refused_by_name() {
        let universe0 = hostile(|s| at(s, 0, 1)).unwrap_err();
        assert!(universe0.contains("universe 0") && universe0.contains("channel 1"), "{universe0}");
        assert!(hostile(|s| at(s, 64000, 1)).unwrap_err().contains("universe 64000"));
        assert!(hostile(|s| at(s, 1, 0)).unwrap_err().contains("address 0"));
        assert!(hostile(|s| at(s, 1, 513)).unwrap_err().contains("address 513"));
        assert!(hostile(|s| at(s, u16::MAX, u16::MAX)).is_err());
        assert!(hostile(|s| s.patch[1].channel = s.patch[0].channel).unwrap_err().contains("patched twice"));
        assert!(hostile(|s| s.patch[0].at = Destination::Midi { port: "x".into(), channel: 0 }).unwrap_err().contains("MIDI channel 0"));
        // The last universe and address are fine.
        assert!(hostile(|s| at(s, MAX_UNIVERSE, 512)).is_ok());
    }

    #[test]
    fn a_fixture_type_with_a_channel_outside_the_universe_is_refused() {
        let bad = hostile(|s| {
            let airsplice_fixture::Address::Dmx(ch) = &mut s.types[0].modes[0].controls[0].address else { panic!("a DMX control") };
            ch[0] = 0;
        });
        assert!(bad.unwrap_err().contains("uses channel 0"));
    }

    #[test]
    fn numbers_that_are_not_times_or_levels_are_put_right_and_said() {
        let (show, fixed) = hostile(|s| {
            s.output.usb_universe = 0;
            s.output.msc_device = 200;
            s.cues[0].fade = f64::NAN;
            s.cues[0].follow = Some(-1.0);
            s.cues[1].fade = -5.0;
            let levels = s.cues[1].moves.values_mut().next().unwrap();
            *levels.values_mut().next().unwrap() = f32::INFINITY;
        })
        .unwrap();
        assert_eq!((show.output.usb_universe, show.output.msc_device, show.cues[0].fade, show.cues[0].follow, show.cues[1].fade), (1, 127, 0.0, None, 0.0));
        assert!(show.cues.iter().flat_map(|c| c.moves.values()).flat_map(|m| m.values()).all(|v| v.is_finite()));
        assert_eq!(fixed.len(), 6, "{fixed:?}");
        assert!(fixed.iter().any(|f| f.contains(&format!("cue {}", CueNumber::whole(1)))));
    }

    #[test]
    fn a_hostile_show_file_is_refused_at_load_and_wild_addresses_do_not_wrap() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-hostile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("bad.airsplice");
        let mut show = Show::demo();
        at(&mut show, 0, 600);
        show.save(&path).unwrap();
        let message = Show::load(&path).unwrap_err().to_string();
        assert!(message.starts_with("bad.airsplice: channel 1 is patched to universe 0"), "{message}");
        // A wild footprint with an address near the top neither panics nor wraps.
        let mut wild = Show::demo();
        at(&mut wild, 1, 512);
        wild.patch[0].at = Destination::Dmx { universe: 1, address: u16::MAX };
        assert_eq!(wild.last_address(&wild.patch[0].clone()), Some(u16::MAX));
        assert!(wild.conflicts().len() < 100);
        assert_eq!(wild.next_address(1, u16::MAX), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
