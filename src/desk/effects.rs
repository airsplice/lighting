//! Effects on the desk: which presets the selected channels can run, and
//! starting, adjusting and stopping them, by hand or in the cue edited
//! blind. What an effect is, is the show's (`show::effect`); how it plays,
//! the engine's.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::*;
use crate::engine::{self, Hand, Run, runs};
use crate::show::{Drives, Effect, Preset, Slot};

impl Desk {
    /// The presets on offer: those at least one selected fixture has the
    /// parameters for.
    pub fn presets(&self) -> Vec<Preset> {
        Preset::ALL.into_iter().filter(|p| self.selected.iter().any(|c| self.show.can_run(*c, *p))).collect()
    }

    /// Where in the cue list effects are being written, when a cue is
    /// edited blind.
    fn blind_at(&self) -> Option<usize> {
        let n = self.blind_cue()?;
        self.show.cues.iter().position(|c| c.number == n)
    }

    /// The effect in each slot of what the channels show (the cue edited
    /// blind, or the stage), and whether it was set by hand.
    pub fn effects_shown(&self) -> BTreeMap<Slot, (Run, bool)> {
        match self.blind_cue() {
            Some(n) => self.engine.effects_at(&self.show, n).iter().map(|(slot, run)| (*slot, (run.clone(), false))).collect(),
            None => self.engine.running(&self.show),
        }
    }

    /// The selected channels' effects: for intensity, color and position,
    /// that of the first selected channel running one.
    pub fn selected_effects(&self) -> Vec<(Run, bool)> {
        let shown = self.effects_shown();
        Drives::ALL.into_iter().filter_map(|drives| self.selected.iter().find_map(|c| shown.get(&(*c, drives)).cloned())).collect()
    }

    /// Put effects where what is set goes: into the cue edited blind
    /// (whether one was, so the show is to be kept), or else `by_hand` does.
    fn put_effects(&mut self, hand: Hand, by_hand: impl FnOnce(&mut Self)) -> bool {
        match self.blind_at() {
            Some(at) => {
                engine::write_effects(&mut self.show, at, &hand);
                true
            }
            None => {
                by_hand(self);
                false
            }
        }
    }

    /// Start `preset` across the selected fixtures that can run it, in
    /// channel order, at once. Whether a cue was changed.
    pub fn start_effect(&mut self, preset: Preset) -> bool {
        let channels: Vec<u32> = self.selected.iter().copied().filter(|c| self.show.can_run(*c, preset)).collect();
        if channels.is_empty() {
            return false;
        }
        let effect = Arc::new(Effect::new(preset, channels));
        let hand = runs(&effect).map(|(channel, run)| ((channel, preset.drives()), Some(run))).collect();
        let now = self.now();
        self.put_effects(hand, |d| d.engine.start_effect((*effect).clone(), now))
    }

    /// Stop the selected channels' effects: those driving `drives`, or all
    /// of them. Whether a cue was changed.
    pub fn stop_effects(&mut self, drives: Option<Drives>) -> bool {
        let slots: Vec<Slot> = self.effects_shown().into_keys().filter(|(c, d)| self.selected.contains(c) && drives.is_none_or(|only| only == *d)).collect();
        if slots.is_empty() {
            return false;
        }
        let hand = slots.iter().map(|slot| (*slot, None)).collect();
        self.put_effects(hand, |d| d.engine.stop_effects(&d.show, &slots))
    }

    /// Change the selected channels' effect on `drives` (its rate, size or
    /// spread). It is one effect, so it changes on every fixture running
    /// it, selected or not. Whether a cue was changed.
    pub fn tune_effect(&mut self, drives: Drives, change: impl FnOnce(&mut Effect)) -> bool {
        let shown = self.effects_shown();
        let Some((was, _)) = self.selected.iter().find_map(|c| shown.get(&(*c, drives))) else { return false };
        let mut to = (*was.effect).clone();
        change(&mut to);
        to.check();
        if to == *was.effect {
            return false;
        }
        let slots: Vec<Slot> = shown.iter().filter(|(_, (run, _))| run.is(was)).map(|(slot, _)| *slot).collect();
        let to = Arc::new(to);
        let hand = runs(&to).filter(|(channel, _)| slots.contains(&(*channel, drives))).map(|(channel, run)| ((channel, drives), Some(run))).collect();
        let now = self.now();
        self.put_effects(hand, |d| d.engine.retune(was, (*to).clone(), &slots, now))
    }
}
