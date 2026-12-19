//! Playback: what is on stage, and how it gets there.
//!
//! The cue list tracks, as on theatre consoles: a cue stores only the values
//! it changes, and everything else carries on from the cues before it. GO
//! fades from whatever is on stage (even mid-fade) to the next cue's look.
//!
//! Recording, updating and deleting never change later cues: where a later
//! cue relied on a value carrying through, it is given that value itself
//! (recording "cue only"). Editing one look cannot ruin the
//! rest of the show.
//!
//! The programmer holds what the designer sets by hand. Its values are on
//! stage over playback until recorded or cleared.
//!
//! Every function takes the time (`now`, in seconds) rather than reading a
//! clock, so playback is exact and testable.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use airsplice_fixture::Attribute;

use crate::show::{Cue, CueNumber, Param, Show};

/// A channel's parameter.
pub type Key = (u32, Param);
/// Values by channel and parameter.
pub type Look = BTreeMap<Key, f32>;

/// Seconds BACK and RELEASE take.
pub const BACK_TIME: f64 = 1.0;

/// The look with cues up to `active` played (none: nothing set).
pub fn tracked(show: &Show, active: Option<CueNumber>) -> Look {
    let mut look = show.home();
    let Some(active) = active else { return look };
    for cue in show.cues.iter().take_while(|c| c.number <= active) {
        apply(&mut look, cue);
    }
    look
}

/// Write `values` into the cue at `at`, cue only: the next cue is given
/// any value it relied on carrying through, so later cues keep their looks.
pub fn write(show: &mut Show, at: usize, values: &Look) {
    let before = tracked(show, Some(show.cues[at].number));
    if let Some(next) = show.cues.get_mut(at + 1) {
        for key in values.keys() {
            let moves = next.moves.entry(key.0).or_default();
            if !moves.contains_key(&key.1)
                && let Some(v) = before.get(key)
            {
                moves.insert(key.1, *v);
            }
        }
        next.moves.retain(|_, m| !m.is_empty());
    }
    let cue = &mut show.cues[at];
    for ((channel, param), v) in values {
        cue.moves.entry(*channel).or_default().insert(*param, *v);
    }
}

/// Where a value in cue `number`'s look comes from: the cue itself (up or
/// down from before it), an earlier cue, or nothing.
pub fn cue_source(show: &Show, key: Key, number: CueNumber) -> Source {
    let moved = |c: &Cue| c.moves.get(&key.0).and_then(|m| m.get(&key.1)).copied();
    let mut before = show.home().get(&key).copied().unwrap_or(0.0);
    let mut tracked = false;
    for cue in show.cues.iter().take_while(|c| c.number <= number) {
        if let Some(v) = moved(cue) {
            if cue.number == number {
                return if v >= before { Source::Up } else { Source::Down };
            }
            before = v;
            tracked = true;
        }
    }
    if tracked { Source::Tracked } else { Source::Home }
}

fn apply(look: &mut Look, cue: &Cue) {
    for (channel, values) in &cue.moves {
        for (param, value) in values {
            if let Some(v) = look.get_mut(&(*channel, *param)) {
                *v = *value;
            }
        }
    }
}

/// Where a value on stage comes from, which its color shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Set by hand, in the programmer.
    Manual,
    /// Raised by the active cue.
    Up,
    /// Lowered by the active cue.
    Down,
    /// Carried on from an earlier cue.
    Tracked,
    /// Nothing has set it.
    Home,
}

/// What is on stage, to keep between launches: the cue gone to, what is
/// set by hand, and the masters. A fade under way is kept as where it was
/// going.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stage {
    active: Option<CueNumber>,
    programmer: Vec<(u32, Param, f32)>,
    hold: Option<Vec<(u32, Param, f32)>>,
    grand_master: f32,
    blackout: bool,
}

impl Default for Stage {
    /// Nothing on stage.
    fn default() -> Self {
        Stage { active: None, programmer: Vec::new(), hold: None, grand_master: 1.0, blackout: false }
    }
}

struct Fade {
    from: Look,
    start: f64,
    time: f64,
}

#[derive(Default)]
pub struct Engine {
    /// Values set by hand.
    pub programmer: Look,
    /// The cue last gone to.
    active: Option<CueNumber>,
    fade: Option<Fade>,
    /// When the next cue goes by itself.
    follow_at: Option<f64>,
    /// A look held on stage in place of the active cue's (after the active
    /// cue is deleted), until the next GO, BACK or RELEASE.
    hold: Option<Look>,
    /// 0 to 1: scales every intensity.
    pub grand_master: f32,
    pub blackout: bool,
}

impl Engine {
    pub fn new() -> Self {
        Engine { grand_master: 1.0, ..Default::default() }
    }

    pub fn stage(&self) -> Stage {
        let list = |look: &Look| look.iter().map(|((channel, param), v)| (*channel, *param, *v)).collect();
        Stage { active: self.active, programmer: list(&self.programmer), hold: self.hold.as_ref().map(list), grand_master: self.grand_master, blackout: self.blackout }
    }

    /// `show` with `stage` on it again, at once: as much of it as the show
    /// still has. A cue that was to follow by itself waits for GO.
    pub fn restore(show: &Show, stage: Stage) -> Self {
        let home = show.home();
        let look = |list: Vec<(u32, Param, f32)>| -> Look { list.into_iter().map(|(channel, param, v)| ((channel, param), v.clamp(0.0, 1.0))).filter(|(key, _)| home.contains_key(key)).collect() };
        Engine {
            programmer: look(stage.programmer),
            active: stage.active.filter(|a| show.cues.iter().any(|c| c.number == *a)),
            hold: stage.hold.map(look),
            grand_master: stage.grand_master.clamp(0.0, 1.0),
            blackout: stage.blackout,
            ..Default::default()
        }
    }

    pub fn active(&self) -> Option<CueNumber> {
        self.active
    }

    pub fn active_cue<'a>(&self, show: &'a Show) -> Option<&'a Cue> {
        show.cues.iter().find(|c| Some(c.number) == self.active)
    }

    /// The cue GO plays.
    pub fn pending<'a>(&self, show: &'a Show) -> Option<&'a Cue> {
        match self.active {
            None => show.cues.first(),
            Some(a) => show.cues.iter().find(|c| c.number > a),
        }
    }

    /// How far through its fade the active cue is, while fading.
    pub fn progress(&self, now: f64) -> Option<f32> {
        let f = self.fade.as_ref()?;
        let p = if f.time <= 0.0 { 1.0 } else { ((now - f.start) / f.time).clamp(0.0, 1.0) };
        (p < 1.0).then_some(p as f32)
    }

    pub fn is_fading(&self, now: f64) -> bool {
        self.progress(now).is_some()
    }

    /// Whether anything is waiting for time to pass: a fade or a follow.
    pub fn is_busy(&self, now: f64) -> bool {
        self.is_fading(now) || self.follow_at.is_some()
    }

    /// Playback's look at `now`, without the programmer.
    pub fn playback(&self, show: &Show, now: f64) -> Look {
        let mut target = tracked(show, self.active);
        if let Some(hold) = &self.hold {
            for (key, v) in target.iter_mut() {
                *v = hold.get(key).copied().unwrap_or(*v);
            }
            return target;
        }
        let Some(fade) = &self.fade else { return target };
        let p = if fade.time <= 0.0 { 1.0 } else { ((now - fade.start) / fade.time).clamp(0.0, 1.0) as f32 };
        target
            .into_iter()
            .map(|(key, to)| {
                let from = fade.from.get(&key).copied().unwrap_or(to);
                let v = if show.snaps(key.0, key.1) { to } else { from + (to - from) * p };
                (key, v)
            })
            .collect()
    }

    /// What is on stage at `now`: the programmer over playback. Levels
    /// before the grand master and blackout.
    pub fn look(&self, show: &Show, now: f64) -> Look {
        let mut look = self.playback(show, now);
        for (key, v) in &self.programmer {
            if let Some(slot) = look.get_mut(key) {
                *slot = *v;
            }
        }
        look
    }

    pub fn source(&self, show: &Show, key: Key) -> Source {
        if self.programmer.contains_key(&key) {
            return Source::Manual;
        }
        match self.active {
            Some(active) => cue_source(show, key, active),
            None => Source::Home,
        }
    }

    fn fade_to(&mut self, show: &Show, active: Option<CueNumber>, time: f64, now: f64) {
        let from = self.playback(show, now);
        self.active = active;
        self.hold = None;
        self.fade = Some(Fade { from, start: now, time });
    }

    fn start(&mut self, show: &Show, number: CueNumber, now: f64) -> Option<CueNumber> {
        let cue = show.cues.iter().find(|c| c.number == number)?;
        let (fade, follow) = (cue.fade, cue.follow);
        self.fade_to(show, Some(number), fade, now);
        self.follow_at = follow.map(|f| now + f.max(0.0));
        Some(number)
    }

    /// Play the next cue; the cue gone to, if there is one.
    pub fn go(&mut self, show: &Show, now: f64) -> Option<CueNumber> {
        let next = self.pending(show)?.number;
        self.start(show, next, now)
    }

    /// Play `number` from wherever the stage is.
    pub fn go_to(&mut self, show: &Show, number: CueNumber, now: f64) -> Option<CueNumber> {
        self.start(show, number, now)
    }

    /// Back to the cue before, in `BACK_TIME`; before the first cue,
    /// nothing set. Back sends no triggers.
    pub fn back(&mut self, show: &Show, now: f64) {
        let Some(active) = self.active else { return };
        let previous = show.cues.iter().rev().find(|c| c.number < active).map(|c| c.number);
        self.follow_at = None;
        self.fade_to(show, previous, BACK_TIME, now);
    }

    /// Fade the cue list out, back to nothing set.
    pub fn release(&mut self, show: &Show, now: f64) {
        self.follow_at = None;
        if self.active.is_some() {
            self.fade_to(show, None, BACK_TIME, now);
        }
    }

    /// Move time on: finishes fades and starts follows. The cue a follow
    /// went to.
    pub fn tick(&mut self, show: &Show, now: f64) -> Option<CueNumber> {
        if self.fade.as_ref().is_some_and(|_| !self.is_fading(now)) {
            self.fade = None;
        }
        if self.follow_at.is_some_and(|at| now >= at) {
            self.follow_at = None;
            return self.go(show, now);
        }
        None
    }

    /// Record the programmer as a new cue after cue `after`; with none
    /// given, after the active cue, or at the end with none active. Later
    /// cues keep their looks, and the stage does not change: recorded
    /// straight after what is on stage, the new cue becomes active and the
    /// programmer clears (its values are the cue's now); recorded anywhere
    /// else, the programmer stays on stage until cleared.
    pub fn record(&mut self, show: &mut Show, after: Option<CueNumber>) -> Result<CueNumber> {
        let anchor = after.or(self.active);
        let at = match anchor {
            None => show.cues.len(),
            Some(a) => show.cues.iter().position(|c| c.number > a).unwrap_or(show.cues.len()),
        };
        let after = at.checked_sub(1).map(|i| show.cues[i].number);
        let before = show.cues.get(at).map(|c| c.number);
        let Some(number) = CueNumber::between(after, before) else {
            bail!("no cue number left between {} and {}", after.map_or("0".into(), |n| n.to_string()), before.map_or("".into(), |n| n.to_string()));
        };
        // Straight after the active cue (or first, with none active): the
        // new cue plus the programmer is what is on stage now.
        let live = match self.active {
            Some(active) => anchor == Some(active),
            None => at == 0,
        };
        show.cues.insert(at, Cue { number, ..Cue::default() });
        self.store(show, at, live);
        Ok(number)
    }

    /// Add the programmer to cue `number`, or to the active cue. Later cues
    /// keep their looks. The programmer clears when the cue is active;
    /// otherwise it stays on stage until cleared.
    pub fn update(&mut self, show: &mut Show, number: Option<CueNumber>) -> Result<CueNumber> {
        let Some(number) = number.or(self.active) else {
            bail!("no cue to update: go to a cue or select one");
        };
        let Some(at) = show.cues.iter().position(|c| c.number == number) else { bail!("no cue {number}") };
        if self.programmer.is_empty() {
            bail!("nothing to update: set some values first");
        }
        let activate = self.active == Some(number);
        self.store(show, at, activate);
        Ok(number)
    }

    /// Number every cue 1, 2, 3 and on, in order. The active cue follows
    /// its new number. Returns the old and new numbers of those that moved.
    pub fn renumber_all(&mut self, show: &mut Show) -> Vec<(CueNumber, CueNumber)> {
        let mut moved = Vec::new();
        for (i, cue) in show.cues.iter_mut().enumerate() {
            let to = CueNumber::whole(i as u32 + 1);
            if cue.number != to {
                moved.push((cue.number, to));
                if self.active == Some(cue.number) {
                    self.active = Some(to);
                }
                cue.number = to;
            }
        }
        moved
    }

    /// Store the programmer into the cue at `at`. Made active, the cue is
    /// what is on stage, so the programmer clears; otherwise it is kept.
    fn store(&mut self, show: &mut Show, at: usize, activate: bool) {
        let values = if activate { std::mem::take(&mut self.programmer) } else { self.programmer.clone() };
        write(show, at, &values);
        if !activate {
            return;
        }
        self.active = Some(show.cues[at].number);
        // What was on stage is the cue now: no fade.
        self.fade = None;
        self.hold = None;
        self.follow_at = None;
    }

    pub fn delete(&mut self, show: &mut Show, number: CueNumber, now: f64) {
        let Some(at) = show.cues.iter().position(|c| c.number == number) else { return };
        let on_stage = self.playback(show, now);
        let cue = show.cues.remove(at);
        if let Some(next) = show.cues.get_mut(at) {
            for (channel, values) in &cue.moves {
                let moves = next.moves.entry(*channel).or_default();
                for (param, v) in values {
                    moves.entry(*param).or_insert(*v);
                }
            }
        }
        if self.active == Some(number) {
            // The cue before is active, so GO plays the one after; the
            // stage holds until then.
            self.active = at.checked_sub(1).map(|i| show.cues[i].number);
            self.fade = None;
            self.hold = Some(on_stage);
            self.follow_at = None;
        }
    }

    /// Set a cue's number, keeping the list in order. The active cue
    /// follows its new number.
    pub fn renumber(&mut self, show: &mut Show, from: CueNumber, to: CueNumber) -> Result<()> {
        if from == to {
            return Ok(());
        }
        if show.cues.iter().any(|c| c.number == to) {
            bail!("cue {to} already exists");
        }
        let Some(cue) = show.cues.iter_mut().find(|c| c.number == from) else { bail!("no cue {from}") };
        cue.number = to;
        show.cues.sort_by_key(|c| c.number);
        if self.active == Some(from) {
            self.active = Some(to);
        }
        Ok(())
    }

    /// DMX levels by universe (numbered from 1) at `now`, with the grand
    /// master and blackout applied to intensity.
    pub fn universes(&self, show: &Show, now: f64) -> BTreeMap<u16, [u8; 512]> {
        self.render(show, now).universes
    }

    /// What is on stage at `now`, as sent: DMX by universe, each OSC
    /// and MIDI fixture's messages, and each Hue light's state. The grand master and blackout scale
    /// intensity; a fixture dimmed by its colors has them scaled too.
    pub fn render(&self, show: &Show, now: f64) -> Rendered {
        let look = self.look(show, now);
        let master = if self.blackout { 0.0 } else { self.grand_master.clamp(0.0, 1.0) };
        let mut out = Rendered::default();
        let mut wire = airsplice_fixture::Rendered::default();
        for f in &show.patch {
            let Some(mode) = show.mode_of(f) else { continue };
            // This fixture's values, by control name.
            let values: Vec<(&str, f32)> = look.range((f.channel, Param::FIRST)..).take_while(|((c, _), _)| *c == f.channel).map(|((_, p), v)| (p.name(), *v)).collect();
            let get = |name: &str, home: f32| values.iter().find(|(n, _)| *n == name).map_or(home, |(_, v)| *v).clamp(0.0, 1.0);
            let dimmed_by_colors = crate::show::virtual_intensity(mode);
            let intensity = if dimmed_by_colors { get(Param::INTENSITY.name(), 0.0) * master } else { 1.0 };
            mode.render(
                &f.at,
                |c| {
                    let v = get(&c.name, crate::show::param::home(c));
                    let v = if c.attribute == Attribute::Intensity {
                        v * master
                    } else if dimmed_by_colors && crate::show::is_emitter(c.attribute) {
                        v * intensity
                    } else {
                        v
                    };
                    // To a millionth: 0.7 as typed (an f32 0.699999988)
                    // is level 179, not 178.
                    (v as f64 * 1e6).round() / 1e6
                },
                &mut wire,
            );
            if let Some((universe, _)) = f.dmx() {
                out.universes.entry(universe).or_insert([0; 512]);
            }
        }
        for (universe, slot, v) in wire.dmx {
            out.universes.entry(universe).or_insert([0; 512])[slot] = v;
        }
        out.osc = wire.osc;
        out.midi = wire.midi;
        out.hue = wire.hue;
        out
    }
}

/// What is on stage, as sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rendered {
    /// Levels by universe, numbered from 1.
    pub universes: BTreeMap<u16, [u8; 512]>,
    /// (host, port, address, value).
    pub osc: Vec<(String, u16, String, f32)>,
    /// (MIDI output, message).
    pub midi: Vec<(String, Vec<u8>)>,
    /// (Philips Hue bridge, light, state).
    pub hue: Vec<(String, String, airsplice_fixture::hue::State)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::show::Moves;
    use crate::show::tests::add;

    fn rig() -> Show {
        let mut show = Show::default();
        add(&mut show, "airsplice/dimmer", 2, 1, 1, 1);
        add(&mut show, "airsplice/rgb", 1, 11, 1, 10);
        show
    }

    fn cue(n: u32, fade: f64, moves: &[(u32, Param, f32)]) -> Cue {
        let mut m = Moves::new();
        for (c, p, v) in moves {
            m.entry(*c).or_default().insert(*p, *v);
        }
        Cue { number: CueNumber::whole(n), fade, moves: m, ..Cue::default() }
    }

    fn at(e: &Engine, show: &Show, now: f64, key: Key) -> f32 {
        (e.look(show, now)[&key] * 1000.0).round() / 1000.0
    }

    const I1: Key = (1, Param::INTENSITY);
    const I2: Key = (2, Param::INTENSITY);

    #[test]
    fn values_track_until_a_cue_changes_them() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5), (2, Param::INTENSITY, 1.0)]), cue(2, 0.0, &[(1, Param::INTENSITY, 0.2)]), cue(3, 0.0, &[])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.go(&show, 1.0);
        assert_eq!((at(&e, &show, 1.0, I1), at(&e, &show, 1.0, I2)), (0.2, 1.0), "2 tracks into cue 2");
        assert_eq!((e.source(&show, I1), e.source(&show, I2)), (Source::Down, Source::Tracked));
        e.go(&show, 2.0);
        assert_eq!(at(&e, &show, 2.0, I1), 0.2, "into cue 3, which changes nothing");
        assert_eq!(e.go(&show, 3.0), None, "the end of the list");
        assert_eq!(e.source(&show, (11, Param::RED)), Source::Home);
    }

    #[test]
    fn go_fades_from_what_is_on_stage_even_mid_fade() {
        let mut show = rig();
        show.cues = vec![cue(1, 2.0, &[(1, Param::INTENSITY, 1.0)]), cue(2, 4.0, &[(1, Param::INTENSITY, 0.0)])];
        let mut e = Engine::new();
        assert_eq!(e.go(&show, 10.0), Some(CueNumber::whole(1)));
        assert_eq!(at(&e, &show, 11.0, I1), 0.5, "halfway through a 2 s fade");
        assert_eq!(e.progress(11.0), Some(0.5));
        e.go(&show, 11.0);
        assert_eq!(at(&e, &show, 11.0, I1), 0.5, "no jump");
        assert_eq!(at(&e, &show, 13.0, I1), 0.25);
        assert_eq!(at(&e, &show, 15.0, I1), 0.0);
        e.tick(&show, 15.0);
        assert!(!e.is_busy(15.0));
    }

    #[test]
    fn back_and_release_return_in_back_time_without_skipping() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.4)]), cue(2, 0.0, &[(1, Param::INTENSITY, 1.0)])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.go(&show, 0.0);
        e.back(&show, 1.0);
        assert_eq!(e.active(), Some(CueNumber::whole(1)));
        assert_eq!(at(&e, &show, 1.5, I1), 0.7);
        assert_eq!(e.pending(&show).map(|c| c.number), Some(CueNumber::whole(2)));
        e.back(&show, 3.0);
        assert_eq!((e.active(), at(&e, &show, 4.0, I1)), (None, 0.0), "before cue 1: nothing set");
        e.go(&show, 5.0);
        e.release(&show, 6.0);
        assert_eq!((e.active(), at(&e, &show, 7.0, I1)), (None, 0.0));
    }

    #[test]
    fn a_follow_goes_on_by_itself() {
        let mut show = rig();
        show.cues = vec![Cue { follow: Some(2.0), ..cue(1, 1.0, &[]) }, cue(2, 1.0, &[(2, Param::INTENSITY, 1.0)])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        assert!(e.is_busy(1.5), "waiting for the follow after the fade");
        assert_eq!(e.tick(&show, 1.9), None);
        assert_eq!(e.tick(&show, 2.0), Some(CueNumber::whole(2)));
        assert_eq!(at(&e, &show, 3.0, I2), 1.0);
        // BACK cancels a waiting follow.
        e.go_to(&show, CueNumber::whole(1), 4.0);
        e.back(&show, 4.5);
        assert_eq!(e.tick(&show, 10.0), None);
    }

    #[test]
    fn clip_and_control_snap_while_intensity_fades() {
        let mut show = Show::default();
        add(&mut show, crate::show::library::PLAYER, 1, 1, 1, 1);
        show.cues = vec![cue(1, 4.0, &[(1, Param::CLIP, 3.0 / 255.0), (1, Param::INTENSITY, 1.0)])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        let u = e.universes(&show, 1.0)[&1];
        assert_eq!(&u[..4], &[3, 0, 64, 255], "clip 3 at once, intensity a quarter up, volume full");
    }

    #[test]
    fn the_programmer_is_on_stage_over_playback_until_cleared() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5)])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.programmer.insert(I1, 0.9);
        assert_eq!((at(&e, &show, 0.0, I1), e.source(&show, I1)), (0.9, Source::Manual));
        e.programmer.clear();
        assert_eq!(at(&e, &show, 0.0, I1), 0.5);
    }

    #[test]
    fn recording_inserts_after_the_active_cue_and_later_cues_keep_their_looks() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5)]), cue(2, 0.0, &[(2, Param::INTENSITY, 1.0)])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        let cue2 = tracked(&show, Some(CueNumber::whole(2)));
        e.programmer.insert(I1, 0.8);
        let n = e.record(&mut show, None).unwrap();
        assert_eq!(n.to_string(), "1.5");
        assert_eq!(e.active(), Some(n));
        assert!(e.programmer.is_empty());
        assert_eq!(at(&e, &show, 0.0, I1), 0.8, "the stage does not change");
        assert_eq!(tracked(&show, Some(CueNumber::whole(2))), cue2, "cue 2 still looks the same");
        assert_eq!(show.cues[2].moves[&1][&Param::INTENSITY], 0.5, "cue 2 now holds what it relied on");
        // At the end of the list: the next whole number.
        e.go(&show, 1.0);
        e.programmer.insert(I2, 0.3);
        assert_eq!(e.record(&mut show, None).unwrap(), CueNumber::whole(3));
        // With nothing played: at the end.
        let mut fresh = Engine::new();
        assert_eq!(fresh.record(&mut show, None).unwrap(), CueNumber::whole(4), "an empty cue (for its triggers)");
        assert_eq!(fresh.active(), None);
    }

    #[test]
    fn recording_after_another_cue_leaves_the_stage_alone() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5)]), cue(2, 0.0, &[(2, Param::INTENSITY, 1.0)]), cue(3, 0.0, &[])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        let cue3 = tracked(&show, Some(CueNumber::whole(3)));
        e.programmer.insert(I1, 0.8);
        // After cue 2, while cue 1 plays.
        let n = e.record(&mut show, Some(CueNumber::whole(2))).unwrap();
        assert_eq!(n.to_string(), "2.5");
        assert_eq!(show.cues.iter().map(|c| c.number.to_string()).collect::<Vec<_>>(), ["1", "2", "2.5", "3"]);
        assert_eq!(show.cues[2].moves[&1][&Param::INTENSITY], 0.8);
        assert_eq!(tracked(&show, Some(n))[&I2], 1.0, "it tracks on from cue 2");
        assert_eq!(tracked(&show, Some(CueNumber::whole(3))), cue3, "cue 3 keeps its look");
        assert_eq!(e.active(), Some(CueNumber::whole(1)));
        assert_eq!(e.programmer.get(&I1), Some(&0.8), "what was set stays on stage");
        assert_eq!(at(&e, &show, 0.0, I1), 0.8);
        // After the active cue, given or not: it goes live.
        assert_eq!(e.record(&mut show, Some(CueNumber::whole(1))).unwrap().to_string(), "1.5");
        assert_eq!(e.active().map(|n| n.to_string()), Some("1.5".into()));
        assert!(e.programmer.is_empty());
        // The first cue of an empty list, with nothing active, goes live too.
        let mut empty = rig();
        let mut e = Engine::new();
        e.programmer.insert(I1, 0.3);
        assert_eq!(e.record(&mut empty, None).unwrap(), CueNumber::whole(1));
        assert_eq!(e.active(), Some(CueNumber::whole(1)));
    }

    #[test]
    fn updating_and_deleting_keep_later_looks_too() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5)]), cue(2, 0.0, &[(2, Param::INTENSITY, 1.0)]), cue(3, 0.0, &[])];
        let mut e = Engine::new();
        assert!(e.update(&mut show, None).is_err(), "no active cue");
        e.go(&show, 0.0);
        assert!(e.update(&mut show, None).is_err(), "nothing set");
        let looks: Vec<Look> = [2, 3].map(|n| tracked(&show, Some(CueNumber::whole(n)))).to_vec();
        e.programmer.insert(I1, 0.1);
        e.update(&mut show, None).unwrap();
        assert_eq!(at(&e, &show, 0.0, I1), 0.1);
        assert_eq!([2, 3].map(|n| tracked(&show, Some(CueNumber::whole(n)))).to_vec(), looks);
        // Delete cue 2: cue 3 still has 2 at full.
        e.go(&show, 1.0);
        e.delete(&mut show, CueNumber::whole(2), 1.0);
        assert_eq!(tracked(&show, Some(CueNumber::whole(3))), looks[1]);
        assert_eq!(at(&e, &show, 9.0, I2), 1.0, "the stage holds after its active cue is deleted");
        assert!(!e.is_busy(9.0));
        assert_eq!(e.active(), Some(CueNumber::whole(1)));
        assert_eq!(e.pending(&show).map(|c| c.number), Some(CueNumber::whole(3)));
        e.go(&show, 10.0);
        assert_eq!(at(&e, &show, 10.0, I2), 1.0, "GO fades on from the held look");
    }

    #[test]
    fn channels_are_added_to_a_cue_that_is_not_playing() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5)]), cue(2, 0.0, &[(1, Param::INTENSITY, 0.2)]), cue(3, 0.0, &[])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        let cue3 = tracked(&show, Some(CueNumber::whole(3)));
        // Channel 2 at 60% into cue 2, while cue 1 plays.
        e.programmer.insert(I2, 0.6);
        assert_eq!(e.update(&mut show, Some(CueNumber::whole(2))).unwrap(), CueNumber::whole(2));
        assert_eq!(show.cues[1].moves[&2][&Param::INTENSITY], 0.6);
        assert_eq!(e.active(), Some(CueNumber::whole(1)), "still on cue 1");
        assert_eq!(at(&e, &show, 0.0, I2), 0.6, "what was set stays on stage until cleared");
        e.programmer.clear();
        assert_eq!(at(&e, &show, 0.0, I2), 0.0, "cue 1 has no channel 2");
        assert_eq!(show.cues[2].moves[&2][&Param::INTENSITY], 0.0, "cue 3 holds what it relied on");
        assert_eq!(tracked(&show, Some(CueNumber::whole(3)))[&I1], cue3[&I1]);
        // Into the active cue: on stage at once.
        e.programmer.insert(I2, 0.4);
        e.update(&mut show, Some(CueNumber::whole(1))).unwrap();
        assert_eq!(at(&e, &show, 0.0, I2), 0.4);
        assert!(e.update(&mut show, Some(CueNumber::whole(9))).is_err());
    }

    #[test]
    fn renumbering_every_cue_counts_from_one() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[]), cue(2, 0.0, &[]), cue(3, 0.0, &[])];
        show.cues[1].number = CueNumber::parse("1.5").unwrap();
        show.cues[2].number = CueNumber::whole(7);
        let mut e = Engine::new();
        e.go_to(&show, CueNumber::whole(7), 0.0);
        let moved = e.renumber_all(&mut show);
        assert_eq!(moved.iter().map(|(a, b)| format!("{a}>{b}")).collect::<Vec<_>>(), ["1.5>2", "7>3"]);
        assert_eq!(show.cues.iter().map(|c| c.number.to_string()).collect::<Vec<_>>(), ["1", "2", "3"]);
        assert_eq!(e.active(), Some(CueNumber::whole(3)));
    }

    #[test]
    fn renumbering_keeps_order_and_the_active_cue() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[]), cue(2, 0.0, &[])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.renumber(&mut show, CueNumber::whole(1), CueNumber::whole(5)).unwrap();
        assert_eq!(show.cues.iter().map(|c| c.number.to_string()).collect::<Vec<_>>(), ["2", "5"]);
        assert_eq!(e.active(), Some(CueNumber::whole(5)));
        assert!(e.renumber(&mut show, CueNumber::whole(2), CueNumber::whole(5)).is_err());
    }

    #[test]
    fn dmx_levels_follow_the_patch_master_and_blackout() {
        let mut show = rig();
        add(&mut show, "airsplice/moving-head", 1, 21, 2, 1);
        let mut e = Engine::new();
        e.programmer.insert(I1, 1.0);
        e.programmer.insert((11, Param::INTENSITY), 0.5);
        e.programmer.insert((11, Param::GREEN), 0.5);
        e.programmer.insert((21, Param::PAN), 0.75);
        let u = e.universes(&show, 0.0);
        assert_eq!((u[&1][0], u[&1][1]), (255, 0));
        assert_eq!(&u[&1][9..12], &[128, 64, 128], "an RGB fixture's intensity scales its colors");
        // Pan 0.75 as 16 bit: 49151 = 0xBFFF; tilt home 0.5 = 0x8000.
        assert_eq!(&u[&2][..5], &[0xbf, 0xff, 0x80, 0x00, 0]);
        e.grand_master = 0.5;
        assert_eq!(e.universes(&show, 0.0)[&1][0], 128);
        e.blackout = true;
        let u = e.universes(&show, 0.0);
        assert_eq!((u[&1][0], &u[&1][9..12], u[&2][0]), (0, &[0, 0, 0][..], 0xbf), "intensity only: position holds");
    }

    #[test]
    fn a_stage_is_restored_as_far_as_the_show_still_has_it() {
        let show = Show::demo();
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.programmer.insert((1, Param::INTENSITY), 0.5);
        e.grand_master = 0.8;
        let stage: Stage = serde_json::from_str(&serde_json::to_string(&e.stage()).unwrap()).unwrap();
        let again = Engine::restore(&show, stage.clone());
        assert_eq!(again.stage(), stage);
        // Mid-fade when kept, it is where the fade was going.
        assert_eq!(again.render(&show, 100.0).universes, e.render(&show, 100.0).universes);
        // A show without that cue or channel: nothing of them.
        let empty = Engine::restore(&Show::default(), stage);
        assert_eq!((empty.active(), empty.programmer.len(), empty.grand_master), (None, 0, 0.8));
        assert_eq!(Stage::default(), Engine::new().stage());
    }
}
