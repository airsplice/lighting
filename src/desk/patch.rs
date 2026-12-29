//! The patch on the desk: adding and removing fixtures, where the output
//! goes, and putting a changed fixture type in place of the one patched,
//! with its fixtures and the values cues and the programmer hold for them.

use airsplice_fixture::{Destination, FixtureType};

use super::*;
use crate::show::{Param, Protocol};

/// The names of a type's modes or of a mode's controls, in order.
fn names<T>(of: &[T], name: impl Fn(&T) -> &String) -> Vec<&str> {
    of.iter().map(|t| name(t).as_str()).collect()
}

/// The names that changed between two lists of the same things, old then
/// new. A name counts as changed only when the lists are the same length
/// and it is in the same place, gone from the new list, with a name in its
/// place the old list did not have. So taking one out, adding one or moving
/// one renames nothing: what was called Red is still Red.
fn renamed<'a>(before: &[&'a str], after: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    if before.len() != after.len() {
        return Vec::new();
    }
    before.iter().zip(after).filter(|(b, a)| !after.contains(b) && !before.contains(a)).map(|(b, a)| (*b, *a)).collect()
}

impl Desk {
    /// Patch `count` fixtures of `t` in `mode` from `channel`, at `at`; the
    /// notice says what was patched or why not.
    pub fn add_fixtures(&mut self, t: &FixtureType, mode: &str, count: u32, channel: u32, at: Destination) -> bool {
        match self.show.add_fixtures(t, mode, count, channel, at) {
            Ok(()) => {
                let title = t.title();
                self.set_notice(if count == 1 { format!("Patched channel {channel}: {title}") } else { format!("Patched channels {channel} thru {}: {title}", channel + count - 1) }, false);
                true
            }
            Err(e) => {
                self.set_notice(e.to_string(), true);
                false
            }
        }
    }

    /// Take a fixture out of the patch, the selection and the programmer.
    pub fn remove_fixture(&mut self, channel: u32) {
        self.show.remove_fixture(channel);
        self.selected.remove(&channel);
        self.engine.programmer.retain(|(c, _), _| *c != channel);
        self.engine.effects.retain(|(c, _), _| *c != channel);
        self.push_frame();
    }

    /// The MIDI output a MIDI fixture is sent to.
    pub fn set_fixture_midi_port(&mut self, channel: u32, port: String) {
        if let Some(Destination::Midi { port: p, .. }) = self.show.patch.iter_mut().find(|f| f.channel == channel).map(|f| &mut f.at) {
            *p = port;
        }
    }

    /// Send DMX by `protocol`; a USB interface starts on `first_port` if
    /// none was chosen.
    pub fn set_protocol(&mut self, protocol: Protocol, first_port: Option<String>) {
        self.show.output.protocol = protocol;
        if protocol.is_usb() && self.show.output.usb_port.is_empty() {
            self.show.output.usb_port = first_port.unwrap_or_default();
        }
    }

    /// Put `t`, a changed copy of the type with key `old_key` (as it was:
    /// `original`), in its place in the patch. Its fixtures keep their mode
    /// if it still has it or it was renamed, else take the first; cue and
    /// programmer values follow controls that were renamed, and stay where
    /// they are when one was added, removed or moved. Whether any fixture
    /// had the type.
    pub fn retype(&mut self, old_key: &str, t: &FixtureType, original: Option<&FixtureType>) -> bool {
        let moved: Vec<u32> = self.show.patch.iter().filter(|f| f.type_key == old_key).map(|f| f.channel).collect();
        if moved.is_empty() {
            return false;
        }
        let first = t.modes[0].name.clone();
        let mut renames: Vec<(u32, Param, Param)> = Vec::new();
        for f in self.show.patch.iter_mut().filter(|f| moved.contains(&f.channel)) {
            let before = original.and_then(|o| o.mode(&f.mode));
            // A fixture follows its mode through a rename.
            if t.mode(&f.mode).is_none()
                && let Some(o) = original
                && let Some((_, to)) = renamed(&names(&o.modes, |m| &m.name), &names(&t.modes, |m| &m.name)).into_iter().find(|(from, _)| *from == f.mode)
            {
                f.mode = to.to_owned();
            }
            if let (Some(b), Some(a)) = (before, t.mode(&f.mode)) {
                for (from, to) in renamed(&names(&b.controls, |c| &c.name), &names(&a.controls, |c| &c.name)) {
                    renames.push((f.channel, Param::named(from), Param::named(to)));
                }
            }
            f.type_key = t.key.clone();
            if t.mode(&f.mode).is_none() {
                f.mode = first.clone();
            }
        }
        // Every value is taken out before any is put back, so one rename
        // can never land on another's.
        for cue in &mut self.show.cues {
            let taken: Vec<_> = renames.iter().filter_map(|(channel, from, to)| Some((*channel, *to, cue.moves.get_mut(channel)?.remove(from)?))).collect();
            for (channel, to, v) in taken {
                cue.moves.entry(channel).or_default().insert(to, v);
            }
        }
        let taken: Vec<_> = renames.iter().filter_map(|(channel, from, to)| Some(((*channel, *to), self.engine.programmer.remove(&(*channel, *from))?))).collect();
        for (key, v) in taken {
            self.engine.programmer.insert(key, v);
        }
        self.show.put_type(t.clone());
        self.show.drop_unused_types();
        self.set_notice(format!("Saved {}", t.title()), false);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_name_changed_in_place_is_a_rename() {
        let was = ["Intensity", "Red", "Green", "Blue"];
        assert_eq!(renamed(&was, &["Dimmer", "Red", "Green", "Blue"]), [("Intensity", "Dimmer")]);
        assert_eq!(renamed(&was, &["Level", "R", "Green", "Blue"]), [("Intensity", "Level"), ("Red", "R")]);
        // One taken out: the rest moved up a place and are who they were.
        assert_eq!(renamed(&was, &["Red", "Green", "Blue"]), []);
        // One added, at either end.
        assert_eq!(renamed(&was, &["Intensity", "Red", "Green", "Blue", "White"]), []);
        // Moved about, and two that swapped names.
        assert_eq!(renamed(&was, &["Red", "Intensity", "Green", "Blue"]), []);
        // One taken out and another added in the same edit: Intensity is
        // not Red, and Blue is not White.
        assert_eq!(renamed(&was, &["Red", "Green", "Blue", "White"]), []);
    }
}
