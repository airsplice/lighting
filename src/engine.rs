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
//! Effects run over all of that: a cue's start when it goes and come in
//! over its fade, track through later cues until one stops or replaces
//! them, and go out over that cue's fade; ones started by hand run at once.
//! What they do at a moment is worked out from the time alone, at every
//! render (`Engine::animated`), under the grand master and blackout.
//!
//! Every function takes the time (`now`, in seconds) rather than reading a
//! clock, so playback is exact and testable.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use airsplice_fixture::Attribute;

use crate::show::effect::{Motion, Started};
use crate::show::{Cue, CueNumber, Drives, Effect, Param, Show, Slot};

/// A channel's parameter.
pub type Key = (u32, Param);
/// Values by channel and parameter.
pub type Look = BTreeMap<Key, f32>;

/// The most a follow that fires late is taken to have started before now,
/// in seconds.
pub const FOLLOW_CATCH_UP: f64 = 0.5;

/// Seconds BACK and RELEASE take.
pub const BACK_TIME: f64 = 1.0;

/// An effect running on one fixture: the effect, and the fixture's place in
/// its list.
#[derive(Clone, Debug)]
pub struct Run {
    pub effect: Arc<Effect>,
    pub place: usize,
    /// Made from the effect's data: the same for the same effect wherever
    /// it was read from, so telling two apart never compares their lists.
    id: u64,
}

impl PartialEq for Run {
    fn eq(&self, other: &Run) -> bool {
        self.id == other.id && self.place == other.place
    }
}

impl Run {
    pub fn drives(&self) -> Drives {
        self.effect.drives()
    }

    /// Whether this is the same effect as `other`, on whichever fixture.
    pub fn is(&self, other: &Run) -> bool {
        self.id == other.id
    }
}

/// What tells `effect` from every other: made from its data.
fn id_of(effect: &Effect) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (effect.preset, effect.rate.to_bits(), effect.size.to_bits(), effect.spread.to_bits(), effect.phase.to_bits(), &effect.channels).hash(&mut hasher);
    hasher.finish()
}

/// `effect` on each of its fixtures.
pub fn runs(effect: &Arc<Effect>) -> impl Iterator<Item = (u32, Run)> + '_ {
    let id = id_of(effect);
    effect.channels.iter().enumerate().map(move |(place, channel)| (*channel, Run { effect: effect.clone(), place, id }))
}

/// The effect running in each slot.
pub type Running = BTreeMap<Slot, Run>;
/// Effects set by hand, by slot: one started, or (none) what playback runs
/// there stopped.
pub type Hand = BTreeMap<Slot, Option<Run>>;
/// The effects on stage, by channel, each with how much of its size it has
/// (0 to 1: a fade brings one in or takes it out).
pub type Layers = BTreeMap<u32, Vec<(Run, f32)>>;

/// The effects running with cues up to `active` played (none: nothing).
pub fn tracked_effects(show: &Show, active: Option<CueNumber>) -> Running {
    let mut running = Running::new();
    let Some(active) = active else { return running };
    for cue in show.cues.iter().take_while(|c| c.number <= active) {
        apply_effects(&mut running, cue);
    }
    running
}

fn apply_effects(running: &mut Running, cue: &Cue) {
    for (drives, channels) in &cue.release {
        for channel in channels {
            running.remove(&(*channel, *drives));
        }
    }
    for started in &cue.effects {
        let effect = Arc::new(started.effect.clone());
        for (channel, run) in runs(&effect).filter(|(c, _)| started.only.is_empty() || started.only.contains(c)) {
            running.insert((channel, effect.drives()), run);
        }
    }
}

/// Write what `changes` says of effects into the cue at `at`, cue only: the
/// next cue is given whatever it relied on carrying through (an effect to
/// start again, or one to stop), so later cues keep their looks.
pub fn write_effects(show: &mut Show, at: usize, changes: &Hand) {
    if changes.is_empty() {
        return;
    }
    show.stamp();
    let before = tracked_effects(show, Some(show.cues[at].number));
    // What is there already is left as it is: nothing to carry on either.
    let changes: Vec<(Slot, &Option<Run>)> = changes.iter().filter(|(slot, to)| before.get(*slot) != to.as_ref()).map(|(slot, to)| (*slot, to)).collect();
    if let Some(next) = show.cues.get_mut(at + 1) {
        for (slot, _) in &changes {
            if !next.sets_effect(*slot) {
                next.set_effect(*slot, before.get(slot).map(|run| &*run.effect));
            }
        }
    }
    // A stop where nothing ran before the cue (it stops what it started
    // itself) leaves the cue saying nothing there.
    let earlier = match at.checked_sub(1).filter(|_| changes.iter().any(|(_, to)| to.is_none())) {
        Some(i) => tracked_effects(show, Some(show.cues[i].number)),
        None => Running::new(),
    };
    let cue = &mut show.cues[at];
    for (slot, to) in changes {
        match to {
            Some(run) => cue.set_effect(slot, Some(&run.effect)),
            None if earlier.contains_key(&slot) => cue.set_effect(slot, None),
            None => cue.clear_effect(slot),
        }
    }
}

/// The effects by hand as the kept stage holds them: each effect with the
/// fixtures it runs on, and the slots stopped.
fn listed(hand: &Hand) -> (Vec<Started>, Vec<Slot>) {
    let mut effects: Vec<(u64, Started)> = Vec::new();
    let mut stops = Vec::new();
    for (slot, to) in hand {
        let Some(run) = to else {
            stops.push(*slot);
            continue;
        };
        match effects.iter_mut().find(|(id, _)| *id == run.id) {
            Some((_, started)) => started.only.push(slot.0),
            None => effects.push((run.id, Started { effect: (*run.effect).clone(), only: vec![slot.0] })),
        }
    }
    let effects = effects.into_iter().map(|(_, mut started)| {
        // On every one of its fixtures: no list.
        if started.only.len() == started.effect.channels.len() {
            started.only.clear();
        }
        started
    });
    (effects.collect(), stops)
}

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
    show.stamp();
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
    /// The effects started by hand.
    effects: Vec<Started>,
    /// The slots where playback's effect was stopped by hand.
    stops: Vec<Slot>,
}

impl Default for Stage {
    /// Nothing on stage.
    fn default() -> Self {
        Stage { active: None, programmer: Vec::new(), hold: None, grand_master: 1.0, blackout: false, effects: Vec::new(), stops: Vec::new() }
    }
}

#[derive(Clone)]
struct Fade {
    /// Shared, not copied, when the engine is (see `Engine::replica`).
    from: Arc<Look>,
    /// The effects that were on stage when it began, and how much of its
    /// size each had: those the cue faded to does not run go out with the
    /// fade.
    effects: Arc<Layers>,
    start: f64,
    time: f64,
}

/// The look with the cues up to the active one played, worked out once and
/// kept while neither the active cue nor the show changes: `tracked` walks
/// every cue from the first, which is too much to do on every frame.
#[derive(Clone)]
struct Memo {
    active: Option<CueNumber>,
    /// Of the show it was worked out from (see `Show::stamp`).
    revision: u64,
    /// Shared, not copied, when the engine is (see `Engine::replica`).
    look: Arc<Look>,
    /// Whether each value of `look`, in its order, jumps instead of fading.
    snaps: Arc<Vec<bool>>,
    /// The effects running in the cue (`tracked_effects`).
    effects: Arc<Running>,
}

impl Memo {
    fn new(show: &Show, active: Option<CueNumber>) -> Memo {
        let look = tracked(show, active);
        let snaps = snapping(show, &look);
        Memo { active, revision: show.revision(), look: Arc::new(look), snaps: Arc::new(snaps), effects: Arc::new(tracked_effects(show, active)) }
    }

    /// Play on to the later cue `to` from where the look is: `tracked` is
    /// the cues applied in order, so the cues after the one it is at, up to
    /// `to`, are all that is left to apply (a GO is one cue's moves, not the
    /// whole list's).
    fn advance(&mut self, show: &Show, to: CueNumber) {
        let look = Arc::make_mut(&mut self.look);
        for cue in cues_between(show, self.active, to) {
            apply(look, cue);
        }
        // Most cues touch no effect: the ones running are then shared on.
        if cues_between(show, self.active, to).any(|cue| !cue.effects.is_empty() || !cue.release.is_empty()) {
            let effects = Arc::make_mut(&mut self.effects);
            for cue in cues_between(show, self.active, to) {
                apply_effects(effects, cue);
            }
        }
        self.active = Some(to);
    }
}

/// Whether `to` is a cue after `from` (the start of the list, with none).
fn is_after(from: Option<CueNumber>, to: Option<CueNumber>) -> bool {
    match (from, to) {
        (None, Some(_)) => true,
        (Some(from), Some(to)) => from < to,
        _ => false,
    }
}

/// The cues after `from` (the first, with none) up to and including `to`.
fn cues_between(show: &Show, from: Option<CueNumber>, to: CueNumber) -> impl Iterator<Item = &Cue> {
    let start = show.cues.partition_point(|c| from.is_some_and(|from| c.number <= from));
    show.cues[start..].iter().take_while(move |c| c.number <= to)
}

/// Where each value in a cue's look comes from (`cue_source`), for every
/// value at once, kept while the show and the cue stay the same and played
/// on from there to a later cue.
struct Sources {
    /// The cue the sources are of (none: nothing played yet).
    number: Option<CueNumber>,
    /// Of the show they were worked out from.
    revision: u64,
    home: Look,
    /// What each value moved by a cue so far was set to.
    values: Look,
    /// Those moved by a cue so far, and whether by the cue itself.
    kinds: BTreeMap<Key, Source>,
    /// Those the cue itself moved, which become tracked after it.
    own: Vec<Key>,
}

impl Sources {
    fn new(show: &Show) -> Sources {
        Sources { number: None, revision: show.revision(), home: show.home(), values: Look::new(), kinds: BTreeMap::new(), own: Vec::new() }
    }

    /// Play on to the later cue `to`, as `cue_source` goes through the cues.
    fn advance(&mut self, show: &Show, to: CueNumber) {
        for key in self.own.drain(..) {
            self.kinds.insert(key, Source::Tracked);
        }
        for cue in cues_between(show, self.number, to) {
            for (channel, moves) in &cue.moves {
                for (param, v) in moves {
                    let key = (*channel, *param);
                    let before = self.values.get(&key).or_else(|| self.home.get(&key)).copied().unwrap_or(0.0);
                    let kind = if cue.number == to {
                        self.own.push(key);
                        if *v >= before { Source::Up } else { Source::Down }
                    } else {
                        Source::Tracked
                    };
                    self.kinds.insert(key, kind);
                    self.values.insert(key, *v);
                }
            }
        }
        self.number = Some(to);
    }
}

/// Whether each value of `look` snaps (`Show::snaps`), in its order, with
/// each fixture and control found once.
fn snapping(show: &Show, look: &Look) -> Vec<bool> {
    let mut fixtures = HashMap::new();
    for f in &show.patch {
        fixtures.entry(f.channel).or_insert(f);
    }
    look.keys().map(|(channel, param)| fixtures.get(channel).and_then(|f| show.mode_of(f)).and_then(|m| m.control(param.name())).is_some_and(|c| crate::show::param::snaps(c.attribute))).collect()
}

/// A cue's look and the effects running in it, kept for the cue last shown
/// blind.
struct Blind {
    number: CueNumber,
    /// Of the show they were worked out from.
    revision: u64,
    look: Look,
    effects: Arc<Running>,
}

#[derive(Default)]
pub struct Engine {
    /// Values set by hand.
    pub programmer: Look,
    /// Effects set by hand: started, or playback's stopped. On stage at
    /// once, over playback's, until recorded or cleared.
    pub effects: Hand,
    /// When each effect on stage started, by its id. One not here started
    /// with the clock (time 0): what a stage brought back at launch runs.
    started: Vec<(u64, f64)>,
    /// The cue last gone to.
    active: Option<CueNumber>,
    fade: Option<Fade>,
    /// When the next cue goes by itself.
    follow_at: Option<f64>,
    /// A look held on stage in place of the active cue's (after the active
    /// cue is deleted), until the next GO, BACK or RELEASE.
    hold: Option<Look>,
    /// The effects held with it.
    hold_effects: Layers,
    /// 0 to 1: scales every intensity.
    pub grand_master: f32,
    pub blackout: bool,
    /// The active cue's tracked look; see `Memo`. Every way to change a show
    /// stamps it, which is how a stale one is told from a current one.
    memo: RefCell<Option<Memo>>,
    /// Where the values of the cue last asked about come from.
    sources: RefCell<Option<Sources>>,
    /// The look of the cue last shown blind, when it is not the active one.
    blind: RefCell<Option<Blind>>,
}

impl Engine {
    pub fn new() -> Self {
        Engine { grand_master: 1.0, ..Default::default() }
    }

    pub fn stage(&self) -> Stage {
        let list = |look: &Look| look.iter().map(|((channel, param), v)| (*channel, *param, *v)).collect();
        let (effects, stops) = listed(&self.effects);
        Stage { active: self.active, programmer: list(&self.programmer), hold: self.hold.as_ref().map(list), grand_master: self.grand_master, blackout: self.blackout, effects, stops }
    }

    /// `show` with `stage` on it again, at once: as much of it as the show
    /// still has. A cue that was to follow by itself waits for GO.
    pub fn restore(show: &Show, stage: Stage) -> Self {
        let home = show.home();
        let look = |list: Vec<(u32, Param, f32)>| -> Look { list.into_iter().map(|(channel, param, v)| ((channel, param), v.clamp(0.0, 1.0))).filter(|(key, _)| home.contains_key(key)).collect() };
        let mut effects = Hand::new();
        for mut started in stage.effects {
            if started.check().is_none() {
                continue;
            }
            let effect = Arc::new(started.effect);
            for (channel, run) in runs(&effect).filter(|(c, _)| (started.only.is_empty() || started.only.contains(c)) && show.can_run(*c, effect.preset)) {
                effects.insert((channel, effect.drives()), Some(run));
            }
        }
        effects.extend(stage.stops.into_iter().filter(|(channel, _)| show.fixture(*channel).is_some()).map(|slot| (slot, None)));
        Engine {
            programmer: look(stage.programmer),
            effects,
            active: stage.active.filter(|a| show.cues.iter().any(|c| c.number == *a)),
            hold: stage.hold.map(look),
            grand_master: stage.grand_master.clamp(0.0, 1.0),
            blackout: stage.blackout,
            ..Default::default()
        }
    }

    /// A copy to play from on another thread: the same stage at every
    /// moment, sharing the looks that are kept and not copying them.
    pub fn replica(&self) -> Engine {
        Engine {
            programmer: self.programmer.clone(),
            effects: self.effects.clone(),
            started: self.started.clone(),
            active: self.active,
            fade: self.fade.clone(),
            follow_at: self.follow_at,
            hold: self.hold.clone(),
            hold_effects: self.hold_effects.clone(),
            grand_master: self.grand_master,
            blackout: self.blackout,
            memo: RefCell::new(self.memo.borrow().clone()),
            sources: RefCell::new(None),
            blind: RefCell::new(None),
        }
    }

    /// Take where playback has got to from `other`, which has been playing
    /// the same show: its cue, fade, follow, masters and blackout. What is
    /// set by hand here stays.
    pub fn adopt(&mut self, other: &Engine) {
        self.active = other.active;
        self.fade = other.fade.clone();
        self.follow_at = other.follow_at;
        self.hold = other.hold.clone();
        self.hold_effects = other.hold_effects.clone();
        // When playback's effects started is `other`'s to say; an effect
        // started by hand here since it was last told keeps its own time.
        let mine = std::mem::replace(&mut self.started, other.started.clone());
        for (id, at) in mine {
            if !self.started.iter().any(|(i, _)| *i == id) {
                self.started.push((id, at));
            }
        }
        self.grand_master = other.grand_master;
        self.blackout = other.blackout;
        self.share_kept(other);
    }

    /// Use `other`'s kept look of the active cue where this engine has none
    /// for it, so that it is not worked out twice. It is still checked
    /// against the show before it is used.
    pub fn share_kept(&self, other: &Engine) {
        let mut memo = self.memo.borrow_mut();
        if memo.as_ref().is_some_and(|m| m.active == self.active) {
            return;
        }
        if let Some(theirs) = other.memo.borrow().as_ref().filter(|m| m.active == self.active) {
            *memo = Some(theirs.clone());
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

    /// Whether an effect is running, so the stage keeps changing with
    /// nothing else moving.
    pub fn is_animated(&self, show: &Show, now: f64) -> bool {
        self.effects.values().any(Option::is_some) || !self.playback_effects(show, now).is_empty()
    }

    /// How many values and effects are set by hand.
    pub fn set_by_hand(&self) -> usize {
        self.programmer.len() + self.effects.len()
    }

    /// Run `f` on the active cue's tracked look and which of its values
    /// snap, as `tracked` and `Show::snaps` give them: kept from the last
    /// time while the active cue and the show are the same. A kept look that
    /// is not what `tracked` gives now is a bug (a show changed without
    /// being stamped), which debug builds stop on.
    fn with_tracked<R>(&self, show: &Show, f: impl FnOnce(&Look, &[bool]) -> R) -> R {
        self.with_memo(show, |m| f(&m.look, &m.snaps))
    }

    /// The effects running in the active cue, kept as its look is.
    fn tracked_effects(&self, show: &Show) -> Arc<Running> {
        self.with_memo(show, |m| m.effects.clone())
    }

    fn with_memo<R>(&self, show: &Show, f: impl FnOnce(&Memo) -> R) -> R {
        let mut memo = self.memo.borrow_mut();
        let current = memo.as_ref().is_some_and(|m| m.active == self.active && m.revision == show.revision());
        if !current {
            // A later cue of the same show is played on from where the look is.
            match (memo.as_mut().filter(|m| m.revision == show.revision() && is_after(m.active, self.active)), self.active) {
                (Some(m), Some(to)) => m.advance(show, to),
                _ => *memo = Some(Memo::new(show, self.active)),
            }
        }
        if cfg!(debug_assertions) {
            let m = memo.as_ref().unwrap();
            assert!(*m.look == tracked(show, self.active), "the kept look of cue {:?} is stale: the show was changed without being stamped", self.active);
            assert!(m.look.keys().zip(m.snaps.iter()).all(|(k, s)| *s == show.snaps(k.0, k.1)), "the kept snaps are stale: the show was changed without being stamped");
            assert!(*m.effects == tracked_effects(show, self.active), "the kept effects of cue {:?} are stale: the show was changed without being stamped", self.active);
        }
        f(memo.as_ref().unwrap())
    }

    /// Playback's effects at `now`, without those set by hand, each with
    /// how much of its size it has. While a cue fades in, the effects it
    /// starts grow with the fade, the ones it stops or replaces shrink, and
    /// one that runs on through it stays as it is.
    pub fn playback_effects(&self, show: &Show, now: f64) -> Layers {
        if self.hold.is_some() {
            return self.hold_effects.clone();
        }
        let target = self.tracked_effects(show);
        let p = self.progress(now);
        let leaving = self.fade.as_ref().filter(|_| p.is_some()).map(|f| &f.effects);
        let mut layers = Layers::new();
        if target.is_empty() && leaving.is_none_or(|l| l.is_empty()) {
            return layers;
        }
        let p = p.unwrap_or(1.0);
        for (channel, were) in leaving.into_iter().flat_map(|l| l.iter()) {
            for (run, scale) in were {
                let stays = target.get(&(*channel, run.drives())) == Some(run);
                let scale = if stays { scale + (1.0 - scale) * p } else { scale * (1.0 - p) };
                layers.entry(*channel).or_default().push((run.clone(), scale));
            }
        }
        for ((channel, _), run) in target.iter() {
            let on = layers.entry(*channel).or_default();
            if !on.iter().any(|(r, _)| r == run) {
                on.push((run.clone(), p));
            }
        }
        layers
    }

    /// The effects on stage at `now`: those set by hand over playback's.
    pub fn layers(&self, show: &Show, now: f64) -> Layers {
        let mut layers = self.playback_effects(show, now);
        for ((channel, drives), hand) in &self.effects {
            let on = layers.entry(*channel).or_default();
            on.retain(|(run, _)| run.drives() != *drives);
            on.extend(hand.iter().map(|run| (run.clone(), 1.0)));
        }
        layers.retain(|_, on| !on.is_empty());
        layers
    }

    /// The effect in each slot once any fade is over: those set by hand
    /// over the active cue's. Whether each is by hand.
    pub fn running(&self, show: &Show) -> BTreeMap<Slot, (Run, bool)> {
        let mut running: BTreeMap<Slot, (Run, bool)> = self.tracked_effects(show).iter().map(|(slot, run)| (*slot, (run.clone(), false))).collect();
        for (slot, hand) in &self.effects {
            match hand {
                Some(run) => running.insert(*slot, (run.clone(), true)),
                None => running.remove(slot),
            };
        }
        running
    }

    /// The effects running in cue `number`, kept with its look.
    pub fn effects_at(&self, show: &Show, number: CueNumber) -> Arc<Running> {
        if self.active == Some(number) {
            return self.tracked_effects(show);
        }
        self.tracked_at(show, number);
        self.blind.borrow().as_ref().map(|kept| kept.effects.clone()).unwrap_or_default()
    }

    /// When the effect with `id` started.
    fn started_at(&self, id: u64) -> f64 {
        self.started.iter().find(|(i, _)| *i == id).map_or(0.0, |(_, at)| *at)
    }

    /// Put the effects at `now` on `look`: each moves its fixtures' values
    /// from where they are, and the result is held to each value's range.
    fn animate(&self, show: &Show, look: &mut Look, now: f64) {
        let layers = self.layers(show, now);
        if layers.is_empty() {
            return;
        }
        for f in &show.patch {
            let Some(on) = layers.get(&f.channel) else { continue };
            let Some(mode) = show.mode_of(f) else { continue };
            // The fixture's controls doing `attribute`, each moved by `to`.
            let mut each = |attribute: Attribute, to: &dyn Fn(f32) -> f32| {
                let mut found = false;
                let own = (attribute == Attribute::Intensity && crate::show::virtual_intensity(mode)).then_some(Param::INTENSITY);
                for param in own.into_iter().chain(mode.controls.iter().filter(|c| c.attribute == attribute).map(|c| Param::named(&c.name))) {
                    if let Some(v) = look.get_mut(&(f.channel, param)) {
                        *v = to(*v);
                        found = true;
                    }
                }
                found
            };
            for (run, scale) in on {
                let scale = scale.clamp(0.0, 1.0);
                if scale == 0.0 {
                    continue;
                }
                match run.effect.at_with(run.place, now - self.started_at(run.id), &show.presets) {
                    Motion::Level(by) => {
                        each(Attribute::Intensity, &|v| v + by * scale);
                    }
                    Motion::Position { pan, tilt } => {
                        each(Attribute::Pan, &|v| v + pan * scale);
                        each(Attribute::Tilt, &|v| v + tilt * scale);
                    }
                    Motion::Color { rgb, mix } => {
                        let mix = mix * scale;
                        let mut emitters = false;
                        for (attribute, c) in [Attribute::Red, Attribute::Green, Attribute::Blue].into_iter().zip(rgb) {
                            emitters |= each(attribute, &|v| v + (c - v) * mix);
                        }
                        if emitters {
                            // The other emitters would wash the rainbow out.
                            for attribute in [Attribute::White, Attribute::WarmWhite, Attribute::Amber, Attribute::Lime, Attribute::Uv] {
                                each(attribute, &|v| v * (1.0 - mix));
                            }
                        } else {
                            // Filters take out what emitters would add.
                            for (attribute, c) in [Attribute::Cyan, Attribute::Magenta, Attribute::Yellow].into_iter().zip(rgb) {
                                each(attribute, &|v| v + (1.0 - c - v) * mix);
                            }
                        }
                    }
                }
            }
            for (_, v) in look.range_mut((f.channel, Param::FIRST)..).take_while(|((c, _), _)| *c == f.channel) {
                *v = v.clamp(0.0, 1.0);
            }
        }
    }

    /// What is on stage at `now` with the effects running: what is shown
    /// and sent. `look` is the same without them: what they swing around,
    /// and what the programmer's values are read from.
    pub fn animated(&self, show: &Show, now: f64) -> Look {
        let mut look = self.look(show, now);
        self.animate(show, &mut look, now);
        look
    }

    /// Start `effect` by hand on its fixtures, from `now`.
    pub fn start_effect(&mut self, effect: Effect, now: f64) {
        let effect = Arc::new(effect);
        let mut id = None;
        for (channel, run) in runs(&effect) {
            id = Some(run.id);
            self.effects.insert((channel, effect.drives()), Some(run));
        }
        if let Some(id) = id {
            self.started.retain(|(i, _)| *i != id);
            self.started.push((id, now));
        }
    }

    /// Put `to`, the effect `was` with its rate, size or spread changed,
    /// by hand on the `slots` running `was`. It carries on from where in
    /// its cycle `was` is at `now`, so turning a knob does not start the
    /// effect over.
    pub fn retune(&mut self, was: &Run, to: Effect, slots: &[Slot], now: f64) {
        let to = Arc::new(to);
        let cycles = was.effect.rate as f64 * (now - self.started_at(was.id));
        let start = if to.rate > 0.0 { now - cycles / to.rate as f64 } else { now };
        for (channel, run) in runs(&to).filter(|(channel, _)| slots.contains(&(*channel, to.drives()))) {
            if self.started_at(run.id) != start || !self.started.iter().any(|(i, _)| *i == run.id) {
                self.started.retain(|(i, _)| *i != run.id);
                self.started.push((run.id, start));
            }
            self.effects.insert((channel, to.drives()), Some(run));
        }
    }

    /// Stop the effects on `slots` by hand: one started by hand goes, and
    /// one the active cue runs is stopped over it, which Record stores as
    /// the cue stopping it.
    pub fn stop_effects(&mut self, show: &Show, slots: &[Slot]) {
        let tracked = self.tracked_effects(show);
        for slot in slots {
            if tracked.contains_key(slot) {
                self.effects.insert(*slot, None);
            } else {
                self.effects.remove(slot);
            }
        }
    }

    /// Take `effect` off the slots it was started on by hand, and leave
    /// everything else as it is: what a cue runs there shows again, and a
    /// slot where playback's was stopped by hand stays stopped. For an
    /// effect started only to be looked at (the timeline's preview).
    /// `was` is when the very same effect had started before this one was
    /// (`start_of`, asked before `start_effect`): a cue running it carries
    /// on in the step it was in.
    pub fn end_effect(&mut self, effect: &Effect, was: Option<f64>) {
        let id = id_of(effect);
        self.effects.retain(|_, hand| hand.as_ref().is_none_or(|run| run.id != id));
        self.started.retain(|(i, _)| *i != id);
        self.started.extend(was.map(|at| (id, at)));
    }

    /// When `effect` started, if it is known to have.
    pub fn start_of(&self, effect: &Effect) -> Option<f64> {
        let id = id_of(effect);
        self.started.iter().find(|(i, _)| *i == id).map(|(_, at)| *at)
    }

    /// Whether `effect` is on any slot by hand.
    pub fn runs_by_hand(&self, effect: &Effect) -> bool {
        let id = id_of(effect);
        self.effects.values().flatten().any(|run| run.id == id)
    }

    /// Take every effect running the custom preset `id` off by hand: the
    /// preset is gone from the show.
    pub fn forget_preset(&mut self, id: u32) {
        self.effects.retain(|_, hand| !hand.as_ref().is_some_and(|run| matches!(run.effect.preset, crate::show::Preset::Custom(i, _) if i == id)));
    }

    /// Give each effect that starts with a move to another cue its start,
    /// `now`, and forget the ones that are gone. One that is on stage
    /// already (running, or still on its way out) carries on from where it
    /// is, as does one set by hand.
    fn restart(&mut self, show: &Show, now: f64) {
        let mut started: Vec<(u64, f64)> = Vec::new();
        let leaving = self.fade.iter().flat_map(|f| f.effects.values()).chain(self.hold_effects.values()).flatten().map(|(run, _)| run.id);
        for id in leaving.chain(self.effects.values().flatten().map(|run| run.id)) {
            if !started.iter().any(|(i, _)| *i == id) {
                started.push((id, self.started_at(id)));
            }
        }
        for run in self.tracked_effects(show).values() {
            if !started.iter().any(|(i, _)| *i == run.id) {
                started.push((run.id, now));
            }
        }
        self.started = started;
    }

    /// Playback's look at `now`, without the programmer.
    pub fn playback(&self, show: &Show, now: f64) -> Look {
        self.with_tracked(show, |tracked, snaps| {
            if let Some(hold) = &self.hold {
                return tracked.iter().map(|(key, v)| (*key, hold.get(key).copied().unwrap_or(*v))).collect();
            }
            let Some(fade) = &self.fade else { return tracked.clone() };
            let p = if fade.time <= 0.0 { 1.0 } else { ((now - fade.start) / fade.time).clamp(0.0, 1.0) as f32 };
            tracked
                .iter()
                .zip(snaps)
                .map(|((key, to), snap)| {
                    let from = fade.from.get(key).copied().unwrap_or(*to);
                    let v = if *snap { *to } else { from + (to - from) * p };
                    (*key, v)
                })
                .collect()
        })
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
            Some(active) => self.cue_source(show, key, active),
            None => Source::Home,
        }
    }

    /// `cue_source`, from what is kept for the cue and the show: that walks
    /// the cue list and builds the home look for every value asked about,
    /// which the views do for every value they show, every frame.
    pub fn cue_source(&self, show: &Show, key: Key, number: CueNumber) -> Source {
        let mut memo = self.sources.borrow_mut();
        let current = memo.as_ref().is_some_and(|m| m.revision == show.revision() && m.number == Some(number));
        if !current {
            match memo.as_mut().filter(|m| m.revision == show.revision() && is_after(m.number, Some(number))) {
                Some(m) => m.advance(show, number),
                None => {
                    let mut m = Sources::new(show);
                    m.advance(show, number);
                    *memo = Some(m);
                }
            }
        }
        let found = memo.as_ref().unwrap().kinds.get(&key).copied().unwrap_or(Source::Home);
        debug_assert_eq!(found, cue_source(show, key, number), "the kept source of {key:?} in cue {number} is stale: the show was changed without being stamped");
        found
    }

    /// The look of cue `number` (see `tracked`), kept for the one last asked
    /// about: what is on stage's own is kept already.
    pub fn tracked_at(&self, show: &Show, number: CueNumber) -> Look {
        if self.active == Some(number) {
            return self.with_tracked(show, |look, _| look.clone());
        }
        let mut memo = self.blind.borrow_mut();
        if !memo.as_ref().is_some_and(|kept| kept.number == number && kept.revision == show.revision()) {
            *memo = Some(Blind { number, revision: show.revision(), look: tracked(show, Some(number)), effects: Arc::new(tracked_effects(show, Some(number))) });
        }
        let look = &memo.as_ref().unwrap().look;
        debug_assert!(*look == tracked(show, Some(number)), "the kept look of cue {number} is stale: the show was changed without being stamped");
        look.clone()
    }

    fn fade_to(&mut self, show: &Show, active: Option<CueNumber>, time: f64, now: f64) {
        let from = self.playback(show, now);
        let effects = self.playback_effects(show, now);
        self.active = active;
        self.hold = None;
        self.hold_effects.clear();
        self.fade = Some(Fade { from: Arc::new(from), effects: Arc::new(effects), start: now, time });
        self.restart(show, now);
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

    /// Move time on for fades alone: one that has finished is done with,
    /// and the stage is the cue's own look from then on.
    pub fn settle(&mut self, now: f64) {
        if self.fade.as_ref().is_some_and(|_| !self.is_fading(now)) {
            self.fade = None;
        }
    }

    /// Move time on: finishes fades and starts follows. The cue a follow
    /// went to.
    pub fn tick(&mut self, show: &Show, now: f64) -> Option<CueNumber> {
        self.settle(now);
        if let Some(at) = self.follow_at.filter(|at| now >= *at) {
            self.follow_at = None;
            // From when it was due, not from this tick, which is always a
            // little after: a chain of follows would run later with every
            // cue, by a tick each, and by far more when the console is busy.
            // Not from long ago, though: after a stall the chain picks up
            // within `FOLLOW_CATCH_UP`, it does not replay what was missed.
            return self.go(show, at.max(now - FOLLOW_CATCH_UP));
        }
        None
    }

    /// Record the programmer as a new cue after cue `after`; with none
    /// given, after the active cue, or at the end with none active. Later
    /// cues keep their looks, and the stage does not change: recorded
    /// straight after what is on stage, the new cue becomes active and the
    /// programmer clears (its values are the cue's now); recorded anywhere
    /// else, the programmer stays on stage until cleared.
    ///
    /// While a fade is running the stage is not touched and nothing new
    /// becomes active: the new cue is where the fade is going (the active
    /// cue's look) with the programmer on it, the programmer stays, and GO
    /// plays the new cue. While a look is held (the active cue was
    /// deleted), the held look is recorded into the new cue along with the
    /// programmer, so what is on stage is the cue and the hold ends.
    pub fn record(&mut self, show: &mut Show, after: Option<CueNumber>, now: f64) -> Result<CueNumber> {
        let held = (self.held_values(show), self.held_effects(show));
        show.stamp();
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
        // Mid-fade, the fade is left running (see above).
        let live = live && !self.is_fading(now);
        show.cues.insert(at, Cue { number, ..Cue::default() });
        self.store(show, at, live, if live { held } else { (Look::new(), Hand::new()) });
        Ok(number)
    }

    /// Add the programmer to cue `number`, or to the active cue. Later cues
    /// keep their looks. The programmer clears when the cue is active;
    /// otherwise it stays on stage until cleared.
    pub fn update(&mut self, show: &mut Show, number: Option<CueNumber>, now: f64) -> Result<CueNumber> {
        show.stamp();
        let Some(number) = number.or(self.active) else {
            bail!("no cue to update: go to a cue or select one");
        };
        let Some(at) = show.cues.iter().position(|c| c.number == number) else { bail!("no cue {number}") };
        if self.set_by_hand() == 0 {
            bail!("nothing to update: set some values first");
        }
        // Not while a fade runs or a look is held: those are not the cue's
        // own look, and ending them would change the stage. The cue gets
        // the programmer, which stays on stage until cleared.
        let activate = self.active == Some(number) && !self.is_fading(now) && self.hold.is_none();
        self.store(show, at, activate, (Look::new(), Hand::new()));
        Ok(number)
    }

    /// Number every cue 1, 2, 3 and on, in order. The active cue follows
    /// its new number. Returns the old and new numbers of those that moved.
    pub fn renumber_all(&mut self, show: &mut Show) -> Vec<(CueNumber, CueNumber)> {
        show.stamp();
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

    /// What a held look has that the active cue's does not: what recording
    /// from the stage must keep. Empty with nothing held.
    fn held_values(&self, show: &Show) -> Look {
        let Some(hold) = &self.hold else { return Look::new() };
        let tracked = tracked(show, self.active);
        hold.iter().filter(|(key, v)| tracked.get(key).is_some_and(|t| t != *v)).map(|(key, v)| (*key, *v)).collect()
    }

    /// What a held look's effects have that the active cue's do not, as
    /// `held_values` for values: the effect held in each slot (the one with
    /// most of its size, where one was fading into another), and a stop
    /// where the cue runs one and nothing is held.
    fn held_effects(&self, show: &Show) -> Hand {
        if self.hold.is_none() {
            return Hand::new();
        }
        let tracked = tracked_effects(show, self.active);
        let mut held: BTreeMap<Slot, (Run, f32)> = BTreeMap::new();
        for (channel, on) in &self.hold_effects {
            for (run, scale) in on {
                let slot = (*channel, run.drives());
                if held.get(&slot).is_none_or(|(_, s)| s < scale) {
                    held.insert(slot, (run.clone(), *scale));
                }
            }
        }
        let stops = tracked.keys().filter(|slot| !held.contains_key(slot)).map(|slot| (*slot, None)).collect::<Vec<_>>();
        held.into_iter().filter(|(slot, (run, _))| tracked.get(slot) != Some(run)).map(|(slot, (run, _))| (slot, Some(run))).chain(stops).collect()
    }

    /// Store `captured` and the programmer, values and effects, into the
    /// cue at `at`. Made active, the cue is what is on stage, so the
    /// programmer clears; otherwise it is kept. An effect that was running
    /// by hand runs on in step as the cue's.
    fn store(&mut self, show: &mut Show, at: usize, activate: bool, captured: (Look, Hand)) {
        let (mut values, mut effects) = captured;
        values.extend(if activate { std::mem::take(&mut self.programmer) } else { self.programmer.clone() });
        effects.extend(if activate { std::mem::take(&mut self.effects) } else { self.effects.clone() });
        write(show, at, &values);
        write_effects(show, at, &effects);
        if !activate {
            return;
        }
        self.hold_effects.clear();
        self.active = Some(show.cues[at].number);
        // What was on stage is the cue now: no fade.
        self.fade = None;
        self.hold = None;
        self.follow_at = None;
    }

    pub fn delete(&mut self, show: &mut Show, number: CueNumber, now: f64) {
        let Some(at) = show.cues.iter().position(|c| c.number == number) else { return };
        let on_stage = self.playback(show, now);
        let effects_on_stage = self.playback_effects(show, now);
        show.stamp();
        let cue = show.cues.remove(at);
        if let Some(next) = show.cues.get_mut(at) {
            for (channel, values) in &cue.moves {
                let moves = next.moves.entry(*channel).or_default();
                for (param, v) in values {
                    moves.entry(*param).or_insert(*v);
                }
            }
            // And what it did to effects, where the next cue says nothing.
            let taken: Vec<Slot> = cue.effect_changes().iter().map(|(slot, _)| *slot).filter(|slot| !next.sets_effect(*slot)).collect();
            for (slot, effect) in cue.effect_changes() {
                if taken.contains(&slot) {
                    next.set_effect(slot, effect);
                }
            }
        }
        if self.active == Some(number) {
            // The cue before is active, so GO plays the one after; the
            // stage holds until then.
            self.active = at.checked_sub(1).map(|i| show.cues[i].number);
            self.fade = None;
            self.hold = Some(on_stage);
            self.hold_effects = effects_on_stage;
            self.follow_at = None;
        }
    }

    /// Set a cue's number, keeping the list in order. The active cue
    /// follows its new number. A cue moved across the active one, or the
    /// active cue moved across others, changes which cues play up to it, so
    /// its look would change on stage at once: instead the look on stage is
    /// held (as when the active cue is deleted) until the next GO, BACK or
    /// RELEASE.
    pub fn renumber(&mut self, show: &mut Show, from: CueNumber, to: CueNumber, now: f64) -> Result<()> {
        let before = self.active.map(|a| ((tracked(show, Some(a)), tracked_effects(show, Some(a))), self.playback(show, now), self.playback_effects(show, now)));
        show.stamp();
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
        if let Some((was, on_stage, effects_on_stage)) = before
            && (tracked(show, self.active), tracked_effects(show, self.active)) != was
        {
            self.fade = None;
            self.follow_at = None;
            self.hold = Some(on_stage);
            self.hold_effects = effects_on_stage;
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
        let look = self.animated(show, now);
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
    use crate::show::Preset;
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
    fn follows_keep_their_own_time_when_ticks_come_late() {
        let mut show = rig();
        show.cues = vec![
            Cue { follow: Some(0.4), ..cue(1, 0.0, &[]) },
            Cue { follow: Some(0.4), ..cue(2, 0.0, &[]) },
            Cue { follow: Some(0.4), ..cue(3, 0.0, &[]) },
            cue(4, 1.0, &[(2, Param::INTENSITY, 1.0)]),
        ];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        // Every tick a tenth of a second after its cue was due: the cues
        // still go 0.4 s apart, not 0.5.
        assert_eq!(e.tick(&show, 0.5), Some(CueNumber::whole(2)));
        assert_eq!(e.tick(&show, 0.79), None);
        assert_eq!(e.tick(&show, 0.9), Some(CueNumber::whole(3)));
        assert_eq!(e.tick(&show, 1.3), Some(CueNumber::whole(4)));
        // And the last one's fade began when it was due, at 1.2.
        assert!((at(&e, &show, 1.7, I2) - 0.5).abs() < 1e-6);
        // After a stall the chain picks up from just before now: it does
        // not run through everything that was missed at once.
        let mut e = Engine::new();
        e.go(&show, 0.0);
        // Cue 2 is taken to have gone at 9.5, so cue 3 was due at 9.9 and
        // goes at once; cue 4 is then due at 10.3 and waits for it.
        assert_eq!(e.tick(&show, 10.0), Some(CueNumber::whole(2)));
        assert_eq!(e.tick(&show, 10.0), Some(CueNumber::whole(3)));
        assert_eq!(e.tick(&show, 10.2), None);
        assert_eq!(e.tick(&show, 10.3), Some(CueNumber::whole(4)));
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
        let n = e.record(&mut show, None, 1000.0).unwrap();
        assert_eq!(n.to_string(), "1.5");
        assert_eq!(e.active(), Some(n));
        assert!(e.programmer.is_empty());
        assert_eq!(at(&e, &show, 0.0, I1), 0.8, "the stage does not change");
        assert_eq!(tracked(&show, Some(CueNumber::whole(2))), cue2, "cue 2 still looks the same");
        assert_eq!(show.cues[2].moves[&1][&Param::INTENSITY], 0.5, "cue 2 now holds what it relied on");
        // At the end of the list: the next whole number.
        e.go(&show, 1.0);
        e.programmer.insert(I2, 0.3);
        assert_eq!(e.record(&mut show, None, 1000.0).unwrap(), CueNumber::whole(3));
        // With nothing played: at the end.
        let mut fresh = Engine::new();
        assert_eq!(fresh.record(&mut show, None, 1000.0).unwrap(), CueNumber::whole(4), "an empty cue (for its triggers)");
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
        let n = e.record(&mut show, Some(CueNumber::whole(2)), 1000.0).unwrap();
        assert_eq!(n.to_string(), "2.5");
        assert_eq!(show.cues.iter().map(|c| c.number.to_string()).collect::<Vec<_>>(), ["1", "2", "2.5", "3"]);
        assert_eq!(show.cues[2].moves[&1][&Param::INTENSITY], 0.8);
        assert_eq!(tracked(&show, Some(n))[&I2], 1.0, "it tracks on from cue 2");
        assert_eq!(tracked(&show, Some(CueNumber::whole(3))), cue3, "cue 3 keeps its look");
        assert_eq!(e.active(), Some(CueNumber::whole(1)));
        assert_eq!(e.programmer.get(&I1), Some(&0.8), "what was set stays on stage");
        assert_eq!(at(&e, &show, 0.0, I1), 0.8);
        // After the active cue, given or not: it goes live.
        assert_eq!(e.record(&mut show, Some(CueNumber::whole(1)), 1000.0).unwrap().to_string(), "1.5");
        assert_eq!(e.active().map(|n| n.to_string()), Some("1.5".into()));
        assert!(e.programmer.is_empty());
        // The first cue of an empty list, with nothing active, goes live too.
        let mut empty = rig();
        let mut e = Engine::new();
        e.programmer.insert(I1, 0.3);
        assert_eq!(e.record(&mut empty, None, 1000.0).unwrap(), CueNumber::whole(1));
        assert_eq!(e.active(), Some(CueNumber::whole(1)));
    }

    #[test]
    fn updating_and_deleting_keep_later_looks_too() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5)]), cue(2, 0.0, &[(2, Param::INTENSITY, 1.0)]), cue(3, 0.0, &[])];
        let mut e = Engine::new();
        assert!(e.update(&mut show, None, 1000.0).is_err(), "no active cue");
        e.go(&show, 0.0);
        assert!(e.update(&mut show, None, 1000.0).is_err(), "nothing set");
        let looks: Vec<Look> = [2, 3].map(|n| tracked(&show, Some(CueNumber::whole(n)))).to_vec();
        e.programmer.insert(I1, 0.1);
        e.update(&mut show, None, 1000.0).unwrap();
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
        assert_eq!(e.update(&mut show, Some(CueNumber::whole(2)), 1000.0).unwrap(), CueNumber::whole(2));
        assert_eq!(show.cues[1].moves[&2][&Param::INTENSITY], 0.6);
        assert_eq!(e.active(), Some(CueNumber::whole(1)), "still on cue 1");
        assert_eq!(at(&e, &show, 0.0, I2), 0.6, "what was set stays on stage until cleared");
        e.programmer.clear();
        assert_eq!(at(&e, &show, 0.0, I2), 0.0, "cue 1 has no channel 2");
        assert_eq!(show.cues[2].moves[&2][&Param::INTENSITY], 0.0, "cue 3 holds what it relied on");
        assert_eq!(tracked(&show, Some(CueNumber::whole(3)))[&I1], cue3[&I1]);
        // Into the active cue: on stage at once.
        e.programmer.insert(I2, 0.4);
        e.update(&mut show, Some(CueNumber::whole(1)), 1000.0).unwrap();
        assert_eq!(at(&e, &show, 0.0, I2), 0.4);
        assert!(e.update(&mut show, Some(CueNumber::whole(9)), 1000.0).is_err());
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
        e.renumber(&mut show, CueNumber::whole(1), CueNumber::whole(5), 1000.0).unwrap();
        assert_eq!(show.cues.iter().map(|c| c.number.to_string()).collect::<Vec<_>>(), ["2", "5"]);
        assert_eq!(e.active(), Some(CueNumber::whole(5)));
        assert!(e.renumber(&mut show, CueNumber::whole(2), CueNumber::whole(5), 1000.0).is_err());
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

    /// A festival rig: 12-channel washes, 10-channel pars and 127-channel
    /// pixel tubes over 16 universes, with `cues` cues each moving a quarter
    /// to a half of it, three values a fixture. Deterministic.
    fn festival(cues: u32) -> Show {
        use airsplice_fixture::{Control, Destination, FixtureType, Mode, Protocol};
        use Attribute::*;
        let kind = |key: &str, controls: Vec<Control>| {
            let channels = controls.iter().filter_map(|c| match &c.address {
                airsplice_fixture::Address::Dmx(ch) => ch.iter().max().copied(),
                _ => None,
            });
            let n = channels.max().unwrap_or(1);
            FixtureType { key: key.into(), manufacturer: "Test".into(), model: key.into(), modes: vec![Mode { name: format!("{n} channels"), protocol: Protocol::Dmx, controls, other: Default::default() }], other: Default::default() }
        };
        let wash = kind(
            "test/wash",
            vec![
                Control::dmx("Pan", Pan, vec![1, 2]),
                Control::dmx("Tilt", Tilt, vec![3, 4]),
                Control::dmx("Intensity", Intensity, vec![5]),
                Control::dmx("Red", Red, vec![6]),
                Control::dmx("Green", Green, vec![7]),
                Control::dmx("Blue", Blue, vec![8]),
                Control::dmx("White", White, vec![9]),
                Control::dmx("Color wheel", ColorWheel, vec![10]),
                Control::dmx("Gobo", Gobo, vec![11]),
                Control::dmx("Shutter", Shutter, vec![12]),
            ],
        );
        let par = kind(
            "test/par",
            vec![
                Control::dmx("Intensity", Intensity, vec![1]),
                Control::dmx("Red", Red, vec![2]),
                Control::dmx("Green", Green, vec![3]),
                Control::dmx("Blue", Blue, vec![4]),
                Control::dmx("White", White, vec![5]),
                Control::dmx("Amber", Amber, vec![6]),
                Control::dmx("UV", Uv, vec![7]),
                Control::dmx("Shutter", Shutter, vec![8]),
                Control::dmx("Speed", Speed, vec![9]),
                Control::dmx("Effect", Effect, vec![10]),
            ],
        );
        let mut tube = vec![Control::dmx("Intensity", Intensity, vec![1])];
        for px in 0..42u16 {
            tube.push(Control::dmx(&format!("Pixel {px} red"), Red, vec![2 + px * 3]));
            tube.push(Control::dmx(&format!("Pixel {px} green"), Green, vec![3 + px * 3]));
            tube.push(Control::dmx(&format!("Pixel {px} blue"), Blue, vec![4 + px * 3]));
        }
        let tube = kind("test/tube", tube);
        let mut show = Show::default();
        // 12 tubes, 150 washes, 480 pars: 642 fixtures.
        let mut order: Vec<&FixtureType> = Vec::new();
        order.extend(std::iter::repeat_n(&tube, 12));
        order.extend(std::iter::repeat_n(&wash, 150));
        order.extend(std::iter::repeat_n(&par, 480));
        for t in order {
            let mode = t.modes[0].clone();
            let footprint = mode.footprint();
            let (universe, address) = (1..=16u16).find_map(|u| show.next_address(u, footprint).map(|a| (u, a))).expect("the rig fits in 16 universes");
            let channel = show.next_channel();
            show.add_fixtures(t, &mode.name, 1, channel, Destination::Dmx { universe, address }).unwrap();
        }
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let params: Vec<(u32, Vec<Param>)> = show.patch.iter().map(|f| (f.channel, show.params(f).into_iter().map(|i| i.param).collect())).collect();
        for n in 1..=cues {
            let mut moves = Moves::new();
            let share = 25 + next() % 26;
            for (channel, available) in &params {
                if next() % 100 >= share {
                    continue;
                }
                for _ in 0..3 {
                    let param = available[(next() % available.len() as u64) as usize];
                    moves.entry(*channel).or_default().insert(param, (next() % 1001) as f32 / 1000.0);
                }
            }
            show.cues.push(Cue { number: CueNumber::whole(n), fade: 0.0, moves, ..Cue::default() });
        }
        show
    }

    fn per_call(label: &str, runs: u32, mut f: impl FnMut() -> u64) {
        let start = std::time::Instant::now();
        let mut sum = 0;
        for _ in 0..runs {
            sum ^= f();
        }
        let each = start.elapsed().as_secs_f64() * 1000.0 / runs as f64;
        println!("{label:<44} {each:9.3} ms/call  (output hash {sum:016x})");
    }

    fn hash(r: &Rendered) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (u, d) in &r.universes {
            u.hash(&mut h);
            d.hash(&mut h);
        }
        h.finish()
    }

    /// Timing of `render` on a festival-sized show. Run with
    /// `cargo test --release --locked festival_render_timing -- --ignored --nocapture`.
    #[test]
    #[ignore = "a timing, slow in debug builds"]
    fn festival_render_timing() {
        let show = festival(2100);
        println!("{} fixtures, {} cues, {} values per look", show.patch.len(), show.cues.len(), show.home().len());
        let last = show.cues.last().unwrap().number;
        let mut early = Engine::new();
        early.go_to(&show, CueNumber::whole(10), 0.0);
        let mut late = Engine::new();
        late.go_to(&show, last, 0.0);
        let mut fading = Engine::new();
        fading.go_to(&show, CueNumber::whole(2099), 0.0);
        let mut cue = show.cues.last().unwrap().clone();
        cue.fade = 2.0;
        let mut show_fade = show.clone();
        *show_fade.cues.last_mut().unwrap() = cue;
        fading.go_to(&show_fade, last, 10.0);
        let first = |label: &str, e: &Engine, show: &Show, now: f64| {
            let start = std::time::Instant::now();
            e.render(show, now);
            println!("{label:<44} {:9.3} ms (the first call after a GO or an edit)", start.elapsed().as_secs_f64() * 1000.0);
        };
        first("render, first call at cue 10", &early, &show, 100.0);
        first("render, first call at the last cue", &late, &show, 100.0);
        first("render, first call mid-fade at the last cue", &fading, &show_fade, 11.0);
        per_call("render, holding at cue 10", 21, || hash(&early.render(&show, 100.0)));
        per_call("render, holding at the last cue (2100)", 21, || hash(&late.render(&show, 100.0)));
        per_call("render, mid-fade (1 s of 2) at the last cue", 21, || hash(&fading.render(&show_fade, 11.0)));
        per_call("  of which tracked() at the last cue", 5, || tracked(&show, Some(last)).len() as u64);
        per_call("  of which show.home()", 20, || show.home().len() as u64);
    }

    /// What `playback` did before it kept the tracked look: the reference the
    /// kept one must match to the bit.
    fn playback_by_the_book(e: &Engine, show: &Show, now: f64) -> Look {
        let mut target = tracked(show, e.active);
        if let Some(hold) = &e.hold {
            for (key, v) in target.iter_mut() {
                *v = hold.get(key).copied().unwrap_or(*v);
            }
            return target;
        }
        let Some(fade) = &e.fade else { return target };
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

    /// The kept look is what the book gives, at every time, and so are the
    /// bytes sent.
    fn assert_current(e: &Engine, show: &Show, why: &str) {
        for now in [0.0, 0.3, 1.0, 2.5, 100.0] {
            assert_eq!(e.playback(show, now), playback_by_the_book(e, show, now), "{why}, at {now}");
        }
    }

    #[test]
    fn the_kept_look_matches_the_book_through_fades_and_snaps() {
        let mut show = Show::default();
        add(&mut show, "airsplice/player", 1, 1, 1, 1);
        add(&mut show, "airsplice/rgb-dimmer", 2, 10, 1, 10);
        let clip = (1, Param::CLIP);
        let level = (10, Param::INTENSITY);
        show.cues = vec![cue(1, 2.0, &[(1, Param::CLIP, 0.5), (10, Param::INTENSITY, 1.0)]), cue(2, 2.0, &[(1, Param::CLIP, 0.25), (10, Param::INTENSITY, 0.25), (11, Param::RED, 0.5)])];
        let mut e = Engine::new();
        assert_current(&e, &show, "nothing active");
        e.go(&show, 0.0);
        assert_current(&e, &show, "in cue 1");
        assert_eq!(e.look(&show, 1.0)[&clip], 0.5, "a clip snaps");
        assert_eq!(e.look(&show, 1.0)[&level], 0.5, "an intensity fades");
        e.go(&show, 1.0);
        assert_current(&e, &show, "in cue 2");
        e.back(&show, 1.5);
        assert_current(&e, &show, "back");
        e.release(&show, 2.0);
        assert_current(&e, &show, "released");
        e.go_to(&show, CueNumber::whole(2), 3.0);
        e.delete(&mut show, CueNumber::whole(2), 3.5);
        assert!(e.hold.is_some());
        assert_current(&e, &show, "held after a delete");
        let at = |e: &Engine, show: &Show, now: f64| hash(&e.render(show, now));
        assert_eq!(at(&e, &show, 4.0), hash(&Engine { memo: Default::default(), ..Engine::restore(&show, e.stage()) }.render(&show, 4.0)), "the bytes sent");
    }

    #[test]
    fn the_kept_look_is_not_stale_after_any_edit() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5)]), cue(2, 0.0, &[(1, Param::INTENSITY, 0.8), (2, Param::INTENSITY, 0.3)]), cue(3, 0.0, &[(2, Param::INTENSITY, 0.6)])];
        let mut e = Engine::new();
        e.go_to(&show, CueNumber::whole(2), 0.0);
        // The kept look, which is what playback settles to.
        let on_stage = |e: &Engine, show: &Show| e.with_tracked(show, |look, _| look.clone());
        // Warm the kept look, and check each edit lets go of it.
        assert_eq!(on_stage(&e, &show), tracked(&show, e.active()));

        // Record: a new cue after the active one, holding what is set.
        e.programmer.insert(I1, 0.1);
        let recorded = e.record(&mut show, None, 1000.0).unwrap();
        assert_eq!(on_stage(&e, &show), tracked(&show, e.active()), "after record");
        assert_eq!(e.active(), Some(recorded));
        assert_eq!(on_stage(&e, &show)[&I1], 0.1);

        // Update the active cue's values.
        e.programmer.insert(I2, 0.9);
        e.update(&mut show, None, 1000.0).unwrap();
        assert_eq!(on_stage(&e, &show), tracked(&show, e.active()), "after update");
        assert_eq!(on_stage(&e, &show)[&I2], 0.9);

        // Update a cue that is not the active one, which one earlier in the
        // list tracks into only when it is active.
        e.programmer.insert(I1, 0.7);
        e.update(&mut show, Some(CueNumber::whole(1)), 1000.0).unwrap();
        assert_eq!(on_stage(&e, &show), tracked(&show, e.active()), "after updating another cue");
        e.go_to(&show, CueNumber::whole(1), 0.0);
        assert_eq!(on_stage(&e, &show)[&I1], 0.7, "cue 1 holds the update");
        e.go_to(&show, CueNumber::whole(3), 0.0);
        assert_eq!(on_stage(&e, &show), tracked(&show, e.active()));

        // Values changed by writing into a cue.
        let mut values = Look::new();
        values.insert(I2, 0.05);
        write(&mut show, 3, &values);
        assert_eq!(on_stage(&e, &show), tracked(&show, e.active()), "after write");

        // Delete a cue the active one tracks from.
        e.delete(&mut show, CueNumber::whole(2), 0.0);
        assert_eq!(on_stage(&e, &show), tracked(&show, e.active()), "after delete");

        // Renumber.
        let moved = e.renumber_all(&mut show);
        assert!(!moved.is_empty());
        assert_eq!(on_stage(&e, &show), tracked(&show, e.active()), "after renumbering all");
        let first = show.cues[0].number;
        e.renumber(&mut show, first, CueNumber::whole(40), 1000.0).unwrap();
        assert_eq!(on_stage(&e, &show), tracked(&show, e.active()), "after renumbering one");

        // The patch: a fixture added, one removed, a type changed to snap.
        add(&mut show, "airsplice/dimmer", 1, 5, 2, 1);
        assert!(on_stage(&e, &show).contains_key(&(5, Param::INTENSITY)), "a new fixture is on stage");
        assert_eq!(on_stage(&e, &show), tracked(&show, e.active()), "after patching");
        show.remove_fixture(2);
        assert!(!on_stage(&e, &show).contains_key(&I2), "an unpatched fixture is off stage");
        assert_eq!(on_stage(&e, &show), tracked(&show, e.active()), "after unpatching");
        let mut dimmer = show.types.iter().find(|t| t.key == "airsplice/dimmer").unwrap().clone();
        dimmer.modes[0].controls[0].attribute = Attribute::Gobo;
        show.put_type(dimmer);
        e.go_to(&show, CueNumber::whole(40), 0.0);
        e.go_to(&show, CueNumber::whole(3), 1.0);
        assert_current(&e, &show, "after a type changed what snaps");
        let snaps = |e: &Engine, show: &Show| e.with_tracked(show, |look, snaps| look.keys().copied().zip(snaps.iter().copied()).collect::<Vec<_>>());
        assert!(snaps(&e, &show).contains(&(I1, true)), "its dimmer is a gobo now, which snaps");
    }

    #[test]
    fn the_kept_look_is_not_stale_for_another_show() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5)])];
        let mut other = show.clone();
        other.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.9)])];
        other.stamp();
        let mut e = Engine::new();
        e.go(&show, 0.0);
        assert_eq!(e.playback(&show, 1.0)[&I1], 0.5);
        // The same engine on a different show with the same cue number.
        assert_eq!(e.playback(&other, 1.0)[&I1], 0.9);
        assert_eq!(e.playback(&show, 1.0)[&I1], 0.5);
        let loaded = Show::demo();
        assert_eq!(e.playback(&loaded, 1.0), playback_by_the_book(&e, &loaded, 1.0));
    }

    #[test]
    fn a_show_kept_by_the_console_is_stamped_by_any_borrow_to_change_it() {
        use crate::show::Watched;
        let mut show: Watched = rig().into();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5)])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        assert_eq!(e.playback(&show, 1.0)[&I1], 0.5);
        let before = show.revision();
        assert_eq!(show.revision(), before, "reading does not stamp");
        // Edited in place, as the interface does, without the engine.
        show.cues[0].moves.get_mut(&1).unwrap().insert(Param::INTENSITY, 0.2);
        assert_ne!(show.revision(), before);
        assert_eq!(e.playback(&show, 1.0)[&I1], 0.2);
        show.patch.clear();
        assert!(e.playback(&show, 1.0).is_empty());
        // A clone edited and put in place, as patching Hue lights does.
        let mut copy = show.clone();
        copy.cues.clear();
        show = copy.into();
        assert_eq!(e.playback(&show, 1.0), tracked(&show, e.active()));
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "stale")]
    fn a_stale_look_stops_debug_builds() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5)])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.playback(&show, 1.0);
        // Changed behind the engine's back, without a stamp.
        show.cues[0].moves.get_mut(&1).unwrap().insert(Param::INTENSITY, 0.2);
        e.playback(&show, 1.0);
    }

    /// Cues of random moves over `rig`, some of them to a value another cue
    /// set or to a parameter the fixture does not have.
    fn busy_rig(cues: u32) -> Show {
        let mut show = rig();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let keys: Vec<Key> = show.home().into_keys().chain([(1, Param::RED)]).collect();
        for n in 1..=cues {
            let moves: Vec<_> = (0..1 + next(8)).map(|_| (keys[next(keys.len() as u64) as usize], next(5) as f32 / 4.0)).collect();
            let moves: Vec<(u32, Param, f32)> = moves.into_iter().map(|((c, p), v)| (c, p, v)).collect();
            show.cues.push(cue(n, 0.0, &moves));
        }
        show
    }

    /// What is kept for the active cue is what the book gives, for the look
    /// and for where each value comes from.
    fn assert_kept(e: &Engine, show: &Show, why: &str) {
        let active = e.active();
        assert_eq!(e.with_tracked(show, |look, _| look.clone()), tracked(show, active), "look, {why}");
        let Some(n) = active else { return };
        for key in show.home().into_keys().chain([(1, Param::RED)]) {
            assert_eq!(e.cue_source(show, key, n), cue_source(show, key, n), "{key:?} in cue {n}, {why}");
        }
    }

    #[test]
    fn what_is_kept_for_a_cue_is_played_on_correctly_and_never_stale() {
        let mut show = busy_rig(40);
        let mut e = Engine::new();
        assert_kept(&e, &show, "nothing active");
        for n in 1..=40 {
            e.go_to(&show, CueNumber::whole(n), 0.0);
            assert_kept(&e, &show, &format!("one cue on, to {n}"));
        }
        for n in [3, 30, 31, 12, 12, 40, 1, 25] {
            e.go_to(&show, CueNumber::whole(n), 0.0);
            assert_kept(&e, &show, &format!("jumped to {n}"));
        }
        e.back(&show, 0.0);
        assert_kept(&e, &show, "back");
        e.release(&show, 0.0);
        assert_kept(&e, &show, "released");
        e.go(&show, 1.0);
        assert_kept(&e, &show, "go from nothing");
        // Asked about another cue, as the blind editor does, and back.
        for n in [7, 20, 5, 20] {
            for key in show.home().into_keys() {
                assert_eq!(e.cue_source(&show, key, CueNumber::whole(n)), cue_source(&show, key, CueNumber::whole(n)), "{key:?} in cue {n}");
            }
            assert_eq!(e.tracked_at(&show, CueNumber::whole(n)), tracked(&show, Some(CueNumber::whole(n))));
        }
        // A cue that is not in the list.
        let gone = CueNumber::whole(99);
        assert_eq!(e.tracked_at(&show, gone), tracked(&show, Some(gone)));
        for key in show.home().into_keys() {
            assert_eq!(e.cue_source(&show, key, gone), cue_source(&show, key, gone));
        }
        // Edits let go of all of it.
        e.go_to(&show, CueNumber::whole(20), 0.0);
        assert_kept(&e, &show, "before the edits");
        e.programmer.insert(I1, 0.123);
        e.update(&mut show, Some(CueNumber::whole(10)), 1000.0).unwrap();
        assert_kept(&e, &show, "after an update");
        e.delete(&mut show, CueNumber::whole(15), 0.0);
        e.go_to(&show, CueNumber::whole(30), 0.0);
        assert_kept(&e, &show, "after a delete");
        let mut values = Look::new();
        values.insert(I2, 0.77);
        write(&mut show, 3, &values);
        assert_kept(&e, &show, "after a write");
        assert_eq!(e.tracked_at(&show, CueNumber::whole(7)), tracked(&show, Some(CueNumber::whole(7))), "blind, after the edits");
    }

    #[test]
    fn the_sources_are_found_without_walking_the_cue_list() {
        // Not a timing: that nothing is worked out again for a value asked
        // about once the cue is known, which `Sources` being kept shows.
        let show = busy_rig(40);
        let mut e = Engine::new();
        e.go_to(&show, CueNumber::whole(40), 0.0);
        let key = (11, Param::RED);
        e.cue_source(&show, key, CueNumber::whole(40));
        let kept = e.sources.borrow().as_ref().map(|s| (s.number, s.revision));
        for _ in 0..3 {
            e.cue_source(&show, key, CueNumber::whole(40));
        }
        assert_eq!(e.sources.borrow().as_ref().map(|s| (s.number, s.revision)), kept);
        assert_eq!(kept, Some((Some(CueNumber::whole(40)), show.revision())));
    }

    /// Three cues: 1 puts channel 1 at 0.2 and 2 at 0.4; 2 takes channel 1
    /// to 1.0 over 10 seconds; 3 takes channel 2 to 0.9.
    fn three() -> Show {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.2), (2, Param::INTENSITY, 0.4)]), cue(2, 10.0, &[(1, Param::INTENSITY, 1.0)]), cue(3, 0.0, &[(2, Param::INTENSITY, 0.9)])];
        show
    }

    #[test]
    fn record_in_the_middle_of_a_fade_leaves_the_fade_and_the_stage_alone() {
        let mut show = three();
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.go(&show, 20.0);
        // Halfway through cue 2's fade, channel 1 at 0.6, with channel 2 set by hand.
        assert_eq!(at(&e, &show, 25.0, I1), 0.6);
        e.programmer.insert(I2, 0.7);
        let on_stage = e.look(&show, 25.0);
        let n = e.record(&mut show, None, 25.0).unwrap();
        assert_eq!(n.to_string(), "2.5");
        assert_eq!(e.look(&show, 25.0), on_stage, "what is on stage did not move");
        assert_eq!(e.active(), Some(CueNumber::whole(2)), "the fade's cue is still the one gone to");
        assert!(e.is_fading(25.0) && !e.programmer.is_empty(), "the fade runs on and the programmer stays");
        assert_eq!(at(&e, &show, 30.0, I1), 1.0, "the fade finishes");
        // The new cue is where the fade is going, with the programmer on it.
        let recorded = tracked(&show, Some(n));
        assert_eq!((recorded[&I1], recorded[&I2]), (1.0, 0.7));
        assert_eq!(tracked(&show, Some(CueNumber::whole(3)))[&I2], 0.9, "cue 3 keeps its look");
        // GO plays it.
        assert_eq!(e.go(&show, 31.0), Some(n));
    }

    #[test]
    fn update_in_the_middle_of_a_fade_does_not_end_it() {
        let mut show = three();
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.go(&show, 20.0);
        e.programmer.insert(I2, 0.7);
        let on_stage = e.look(&show, 25.0);
        e.update(&mut show, None, 25.0).unwrap();
        assert_eq!(show.cues[1].moves[&2][&Param::INTENSITY], 0.7, "the active cue has the value");
        assert_eq!(e.look(&show, 25.0), on_stage);
        assert!(e.is_fading(25.0) && !e.programmer.is_empty());
        // Finished, with nothing in motion, it is the cue's own and the programmer clears.
        e.update(&mut show, None, 40.0).unwrap();
        assert!(e.programmer.is_empty());
    }

    #[test]
    fn record_after_the_active_cue_was_deleted_keeps_the_held_look() {
        let mut show = three();
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.go(&show, 20.0);
        // Cue 2 is deleted while it is half way: its look is held on stage.
        e.delete(&mut show, CueNumber::whole(2), 25.0);
        assert_eq!(e.active(), Some(CueNumber::whole(1)));
        assert_eq!(at(&e, &show, 25.0, I1), 0.6);
        e.programmer.insert(I2, 0.7);
        let on_stage = e.look(&show, 26.0);
        let n = e.record(&mut show, None, 26.0).unwrap();
        assert_eq!(n.to_string(), "2", "between 1 and 3");
        assert_eq!(e.look(&show, 26.0), on_stage, "the stage is what was held, not cue 1");
        assert_eq!(e.active(), Some(n));
        assert!(e.programmer.is_empty());
        let recorded = tracked(&show, Some(n));
        assert_eq!((recorded[&I1], recorded[&I2]), (0.6, 0.7), "the held look is in the cue");
        assert_eq!(tracked(&show, Some(CueNumber::whole(3)))[&I2], 0.9, "cue 3 keeps its look");
        // Once recorded the look is a cue's: it holds up when the stage is asked later.
        assert_eq!(at(&e, &show, 60.0, I1), 0.6);
    }

    #[test]
    fn update_while_a_look_is_held_keeps_it() {
        let mut show = three();
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.go(&show, 20.0);
        e.delete(&mut show, CueNumber::whole(2), 25.0);
        e.programmer.insert(I2, 0.7);
        let on_stage = e.look(&show, 26.0);
        e.update(&mut show, None, 26.0).unwrap();
        assert_eq!(e.look(&show, 26.0), on_stage);
        assert_eq!(show.cues[0].moves[&2][&Param::INTENSITY], 0.7);
        assert!(!e.programmer.is_empty() && at(&e, &show, 60.0, I1) == 0.6, "still held");
    }

    #[test]
    fn renumbering_a_cue_across_the_active_one_does_not_jump_the_live_look() {
        let mut show = three();
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.go(&show, 20.0);
        e.go(&show, 40.0);
        let on_stage = e.look(&show, 40.0);
        assert_eq!((on_stage[&I1], on_stage[&I2]), (1.0, 0.9));
        // Cue 1 (which sets channel 2 to 0.4) moved past the active cue 3.
        e.renumber(&mut show, CueNumber::whole(1), CueNumber::whole(4), 40.0).unwrap();
        assert_eq!(show.cues.iter().map(|c| c.number.to_string()).collect::<Vec<_>>(), ["2", "3", "4"]);
        assert_eq!(e.look(&show, 40.0), on_stage, "the stage did not jump");
        assert_eq!(e.look(&show, 100.0), on_stage, "and stays until the next GO");
        assert_eq!(e.active(), Some(CueNumber::whole(3)));
        assert_eq!(e.go(&show, 101.0), Some(CueNumber::whole(4)));
        // Not across it: nothing is held, and the look is the cues' own.
        let mut show = three();
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.go(&show, 20.0);
        e.renumber(&mut show, CueNumber::whole(3), CueNumber::whole(5), 40.0).unwrap();
        assert!(e.hold.is_none());
        // The active cue itself moved across another cue.
        e.renumber(&mut show, CueNumber::whole(2), CueNumber::whole(6), 40.0).unwrap();
        assert_eq!(e.active(), Some(CueNumber::whole(6)));
        assert_eq!(at(&e, &show, 40.0, I1), 1.0, "its look at the moment, held");
    }

    /// A sine on intensity, a cycle a second, 20% either way.
    fn pulse(channels: &[u32]) -> Effect {
        Effect { rate: 1.0, size: 0.2, ..Effect::new(Preset::Pulse, channels.to_vec()) }
    }

    fn starts(effect: Effect) -> Vec<Started> {
        vec![Started { effect, only: Vec::new() }]
    }

    /// A value as it is on stage with the effects running.
    fn moving(e: &Engine, show: &Show, now: f64, key: Key) -> f32 {
        (e.animated(show, now)[&key] * 1000.0).round() / 1000.0
    }

    /// Both dimmers at 50% with a pulse on them in cue 1, which fades in
    /// over a second; cue 2 takes dimmer 2 to full and leaves the pulse
    /// alone; cue 3 stops the pulse over two seconds.
    fn pulsing() -> Show {
        let mut show = rig();
        show.cues = vec![
            Cue { effects: starts(pulse(&[1, 2])), ..cue(1, 1.0, &[(1, Param::INTENSITY, 0.5), (2, Param::INTENSITY, 0.5)]) },
            cue(2, 0.0, &[(2, Param::INTENSITY, 1.0)]),
            Cue { release: [(Drives::Intensity, [1, 2].into())].into(), ..cue(3, 2.0, &[]) },
        ];
        show
    }

    #[test]
    fn a_cues_effect_starts_on_go_and_comes_in_over_the_fade() {
        let show = pulsing();
        let mut e = Engine::new();
        assert!(!e.is_animated(&show, 0.0));
        e.go(&show, 10.0);
        assert!(e.is_animated(&show, 10.0));
        // A quarter of a cycle in the pulse is at its top, and a quarter of
        // the fade has gone: 12.5% with a quarter of 20% on it.
        assert_eq!(moving(&e, &show, 10.25, I1), 0.175);
        // At its bottom, three quarters in.
        assert_eq!(moving(&e, &show, 10.75, I1), 0.225);
        // The fade over, it swings 20% either side of 50%, from when the cue went.
        assert_eq!([11.0, 11.25, 11.5, 11.75].map(|t| moving(&e, &show, t, I1)), [0.5, 0.7, 0.5, 0.3]);
        assert_eq!(at(&e, &show, 11.25, I1), 0.5, "the look is what it swings around");
        // A function of the time alone: asked again, or out of order, the same.
        assert_eq!(moving(&e, &show, 10.25, I1), 0.175);
        e.tick(&show, 12.0);
        assert!(!e.is_busy(12.0) && e.is_animated(&show, 12.0), "no fade or follow, and the stage still moves");
    }

    #[test]
    fn an_effect_tracks_until_a_cue_stops_it_and_back_brings_it_back() {
        let show = pulsing();
        let mut e = Engine::new();
        e.go(&show, 10.0);
        // Cue 2 does not touch it: it runs on in step, around the new values.
        e.go(&show, 20.0);
        assert_eq!((moving(&e, &show, 20.25, I1), moving(&e, &show, 20.75, I1)), (0.7, 0.3));
        assert_eq!((moving(&e, &show, 20.25, I2), moving(&e, &show, 20.75, I2)), (1.0, 0.8), "held to the range at the top");
        // Cue 3 stops it: it goes out over the cue's two seconds.
        e.go(&show, 30.0);
        assert_eq!([30.25, 31.25, 32.25].map(|t| moving(&e, &show, t, I1)), [0.675, 0.575, 0.5]);
        e.tick(&show, 32.5);
        assert!(!e.is_animated(&show, 32.5));
        // BACK: cue 2's look again, the pulse coming in over BACK's second.
        e.back(&show, 40.0);
        assert_eq!(e.active(), Some(CueNumber::whole(2)));
        assert_eq!((moving(&e, &show, 40.25, I1), moving(&e, &show, 41.25, I1)), (0.55, 0.7));
        // And back again to cue 1, which it runs on through.
        e.back(&show, 50.0);
        assert_eq!((moving(&e, &show, 50.25, I1), moving(&e, &show, 51.25, I1)), (0.7, 0.7));
        // Release fades the list out, its effects with it.
        e.release(&show, 60.0);
        assert_eq!((moving(&e, &show, 60.25, I1), moving(&e, &show, 61.0, I1)), (0.525, 0.0));
    }

    #[test]
    fn an_effect_moves_the_dmx_under_the_master_and_blackout() {
        let show = pulsing();
        let mut e = Engine::new();
        e.go(&show, 0.0);
        let level = |e: &Engine, t: f64| e.universes(&show, t)[&1][0];
        assert_eq!(level(&e, 2.0), 128);
        assert!(level(&e, 2.25) >= 178 && level(&e, 2.75) <= 77, "{} and {}", level(&e, 2.25), level(&e, 2.75));
        // An interval off its top or bottom, where a sine barely moves.
        let over: Vec<u8> = (0..8).map(|i| level(&e, 2.4 + i as f64 * 0.025)).collect();
        assert!(over.windows(2).all(|w| w[0] > w[1]), "it moves at every interval: {over:?}");
        e.grand_master = 0.5;
        assert!((89..=90).contains(&level(&e, 2.25)), "{}", level(&e, 2.25));
        e.blackout = true;
        assert_eq!((level(&e, 2.25), level(&e, 2.75)), (0, 0));
    }

    #[test]
    fn a_cue_that_starts_another_effect_fades_from_one_to_the_other() {
        let mut show = pulsing();
        // Cue 2 starts a chase where the pulse was, over two seconds.
        show.cues[1] = Cue { effects: starts(Effect { rate: 0.0, size: 0.4, ..Effect::new(Preset::Chase, vec![1]) }), ..cue(2, 2.0, &[]) };
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.go(&show, 10.25);
        // Half way: half the pulse (at its top, 20%) and half the chase
        // (held up by its rate of nothing, 40%), around 50%.
        assert_eq!(moving(&e, &show, 11.25, I1), 0.8);
        assert_eq!(moving(&e, &show, 12.25, I1), 0.9, "the chase alone");
        assert_eq!(moving(&e, &show, 12.25, I2), 0.7, "dimmer 2 still pulses");
        let on: Vec<(Preset, f32)> = e.playback_effects(&show, 11.25)[&1].iter().map(|(run, scale)| (run.effect.preset, *scale)).collect();
        assert_eq!(on, [(Preset::Pulse, 0.5), (Preset::Chase, 0.5)]);
    }

    #[test]
    fn an_effect_by_hand_runs_at_once_and_records_as_the_cues() {
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[(1, Param::INTENSITY, 0.5), (2, Param::INTENSITY, 0.5)])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        // One wave across the two: dimmer 2 half a cycle behind dimmer 1.
        let wave = Effect { rate: 1.0, size: 0.2, ..Effect::new(Preset::Wave, vec![1, 2]) };
        e.start_effect(wave.clone(), 5.0);
        assert_eq!((moving(&e, &show, 5.25, I1), moving(&e, &show, 5.25, I2)), (0.7, 0.3), "from when it was started, with no fade");
        assert_eq!((e.set_by_hand(), e.running(&show)[&(1, Drives::Intensity)].1), (2, true));
        // Recorded after the active cue it is the new cue's, the programmer
        // is clear, and it runs on in step.
        let n = e.record(&mut show, None, 6.0).unwrap();
        assert_eq!((n, e.active(), e.set_by_hand()), (CueNumber::whole(2), Some(CueNumber::whole(2)), 0));
        assert_eq!(show.cues[1].effects, starts(wave.clone()));
        assert_eq!((moving(&e, &show, 6.25, I1), moving(&e, &show, 6.25, I2)), (0.7, 0.3));
        assert!(!e.running(&show)[&(1, Drives::Intensity)].1, "the cue's now");
        // Stopped by hand on dimmer 1: at once, and dimmer 2 runs on.
        e.stop_effects(&show, &[(1, Drives::Intensity)]);
        assert_eq!((moving(&e, &show, 7.25, I1), moving(&e, &show, 7.25, I2)), (0.5, 0.3));
        assert_eq!(e.set_by_hand(), 1, "a stop is set by hand, as a value is");
        // Recorded, the stop is the cue releasing it.
        e.record(&mut show, None, 8.0).unwrap();
        assert_eq!(show.cues[2].release, [(Drives::Intensity, [1].into())].into());
        assert!(show.cues[2].effects.is_empty() && e.effects.is_empty());
        assert_eq!((moving(&e, &show, 8.25, I1), moving(&e, &show, 8.25, I2)), (0.5, 0.3));
        // Stopping what was only ever by hand leaves nothing set.
        e.start_effect(pulse(&[1]), 9.0);
        e.stop_effects(&show, &[(1, Drives::Intensity)]);
        assert!(e.effects.is_empty());
        // Cleared, an effect by hand is gone at once.
        e.start_effect(pulse(&[1]), 9.0);
        assert_eq!(moving(&e, &show, 9.25, I1), 0.7);
        e.effects.clear();
        assert_eq!(moving(&e, &show, 9.25, I1), 0.5);
    }

    #[test]
    fn turning_a_knob_does_not_start_the_effect_over() {
        let mut show = rig();
        show.cues = vec![Cue { effects: starts(pulse(&[1, 2])), ..cue(1, 0.0, &[(1, Param::INTENSITY, 0.5), (2, Param::INTENSITY, 0.5)]) }];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        // At its top, the cue's pulse is made twice as fast by hand.
        let was = e.running(&show)[&(1, Drives::Intensity)].0.clone();
        let slots = [(1, Drives::Intensity), (2, Drives::Intensity)];
        e.retune(&was, Effect { rate: 2.0, ..pulse(&[1, 2]) }, &slots, 10.25);
        assert_eq!(moving(&e, &show, 10.25, I1), 0.7, "still at its top");
        assert_eq!((moving(&e, &show, 10.375, I1), moving(&e, &show, 10.5, I1)), (0.5, 0.3), "and on from there at the new rate");
        assert_eq!((e.set_by_hand(), e.running(&show)[&(2, Drives::Intensity)].1), (2, true), "by hand, over the cue's");
        // Updated into the active cue, it is the cue's own, still in step.
        e.update(&mut show, None, 11.0).unwrap();
        assert_eq!((show.cues[0].effects.len(), show.cues[0].effects[0].effect.rate, e.set_by_hand()), (1, 2.0, 0));
        assert_eq!(moving(&e, &show, 11.0, I1), 0.3);
    }

    #[test]
    fn storing_and_deleting_effects_leaves_later_cues_as_they_were() {
        let mut show = rig();
        let wave = Effect::new(Preset::Wave, vec![1, 2]);
        show.cues = vec![Cue { effects: starts(wave.clone()), ..cue(1, 0.0, &[]) }, cue(2, 0.0, &[]), cue(3, 0.0, &[])];
        let running = |show: &Show, n: u32| tracked_effects(show, Some(CueNumber::whole(n))).into_iter().map(|((channel, _), run)| (channel, run.effect.preset, run.place)).collect::<Vec<_>>();
        let both = vec![(1, Preset::Wave, 0), (2, Preset::Wave, 1)];
        assert_eq!(running(&show, 3), both);
        // Cue 2 stops it on dimmer 1 and starts a pulse on dimmer 2: cue 3,
        // which relied on the wave carrying through, is given it.
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.stop_effects(&show, &[(1, Drives::Intensity)]);
        e.start_effect(pulse(&[2]), 0.0);
        e.update(&mut show, Some(CueNumber::whole(2)), 0.0).unwrap();
        assert_eq!(running(&show, 2), [(2, Preset::Pulse, 0)]);
        assert_eq!(running(&show, 3), both, "each in its place in the wave");
        assert_eq!(show.cues[2].effects, starts(wave.clone()), "both of its fixtures, so the whole effect");
        assert_eq!((e.set_by_hand(), running(&show, 1)), (2, both.clone()), "not the active cue: what was set stays, and cue 1 is as it was");
        e.animated(&show, 1.0);
        // Cue 2 deleted: cue 3 keeps its own.
        e.delete(&mut show, CueNumber::whole(2), 1.0);
        assert_eq!(running(&show, 3), both);
        // The active cue deleted: the next is given the wave it relied on,
        // and the stage holds what it had until the next GO.
        let mut show = rig();
        show.cues = vec![cue(1, 0.0, &[]), Cue { effects: starts(wave.clone()), ..cue(2, 0.0, &[]) }, cue(3, 0.0, &[])];
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.go(&show, 0.0);
        e.delete(&mut show, CueNumber::whole(2), 1.0);
        assert_eq!(show.cues[1].effects, starts(wave.clone()));
        assert_eq!((e.active(), e.playback_effects(&show, 2.0).len()), (Some(CueNumber::whole(1)), 2), "held on stage");
        // Recorded from the held stage, the wave goes into the new cue and
        // runs on as its own.
        let n = e.record(&mut show, None, 3.0).unwrap();
        assert_eq!((n, show.cues[1].effects.clone()), (CueNumber::whole(2), starts(wave.clone())));
        assert_eq!((e.active(), e.playback_effects(&show, 3.0).len()), (Some(n), 2));
        // A cue that starts part of an effect, with the next relying on the
        // rest: deleting the first hands on only what it did.
        let mut show = rig();
        show.cues = vec![Cue { effects: starts(wave.clone()), ..cue(1, 0.0, &[]) }, Cue { effects: starts(pulse(&[1])), ..cue(2, 0.0, &[]) }];
        Engine::new().delete(&mut show, CueNumber::whole(1), 0.0);
        assert_eq!(running(&show, 2), [(1, Preset::Pulse, 0), (2, Preset::Wave, 1)]);
        assert_eq!(show.cues[0].effects[1], Started { effect: wave, only: vec![2] });
    }

    #[test]
    fn effects_by_hand_are_kept_with_the_stage() {
        let show = pulsing();
        let mut e = Engine::new();
        e.go(&show, 0.0);
        e.start_effect(Effect::new(Preset::Rainbow, vec![11]), 1.0);
        e.stop_effects(&show, &[(2, Drives::Intensity)]);
        let stage: Stage = serde_json::from_str(&serde_json::to_string(&e.stage()).unwrap()).unwrap();
        let back = Engine::restore(&show, stage);
        assert_eq!(back.effects, e.effects);
        assert_eq!(back.running(&show).into_iter().map(|((channel, _), (run, by_hand))| (channel, run.effect.preset, by_hand)).collect::<Vec<_>>(), [(1, Preset::Pulse, false), (11, Preset::Rainbow, true)]);
        // A stage from before there were effects has none.
        let old: Stage = serde_json::from_str(r#"{"active":1,"programmer":[],"hold":null,"grand_master":1.0,"blackout":false}"#).unwrap();
        assert!(Engine::restore(&show, old).effects.is_empty());
    }

    #[test]
    fn a_rainbow_mixes_color_as_the_fixture_makes_it() {
        let mut show = rig();
        add(&mut show, "airsplice/rgbw", 1, 12, 1, 20);
        let mut e = Engine::new();
        e.programmer.insert((11, Param::INTENSITY), 1.0);
        e.programmer.insert((12, Param::INTENSITY), 1.0);
        // Three seconds a cycle, both together.
        e.start_effect(Effect { rate: 1.0 / 3.0, spread: 0.0, ..Effect::new(Preset::Rainbow, vec![11, 12]) }, 0.0);
        let rgb = |e: &Engine, t: f64| e.universes(&show, t)[&1][9..12].to_vec();
        assert_eq!((rgb(&e, 0.0), rgb(&e, 1.0), rgb(&e, 2.0)), (vec![255, 0, 0], vec![0, 255, 0], vec![0, 0, 255]));
        assert_eq!(e.universes(&show, 1.0)[&1][19..23], [0, 255, 0, 0], "white would wash it out, so it is taken down");
        // At half its size it is half way from the fixture's own color (white).
        e.effects.clear();
        e.start_effect(Effect { rate: 0.0, size: 0.5, ..Effect::new(Preset::Rainbow, vec![11]) }, 0.0);
        assert_eq!(rgb(&e, 5.0), [255, 128, 128]);
    }
    /// `pulsing` with its pulse drawn as a custom preset: a sine in two
    /// smooth points.
    fn drawn() -> Show {
        use crate::show::{Curve, Custom, Point, Track};
        let mut show = pulsing();
        let id = show.add_preset(Custom { tracks: [(Track::Intensity, vec![Point::level(0.25, 1.0, Curve::Smooth), Point::level(0.75, -1.0, Curve::Smooth)])].into(), ..Custom::new(0, "Breathe") });
        show.cues[0].effects = starts(Effect { preset: Preset::Custom(id, Drives::Intensity), ..pulse(&[1, 2]) });
        show
    }

    #[test]
    fn a_custom_preset_plays_from_a_cue_as_a_built_in_one_does() {
        let show = drawn();
        let mut e = Engine::new();
        e.go(&show, 10.0);
        assert!(e.is_animated(&show, 10.0));
        // It comes in over the cue's second, as the pulse does.
        assert_eq!((moving(&e, &show, 10.25, I1), moving(&e, &show, 10.75, I1)), (0.175, 0.225));
        assert_eq!([11.0, 11.25, 11.5, 11.75].map(|t| moving(&e, &show, t, I1)), [0.5, 0.7, 0.5, 0.3]);
        // It tracks through cue 2, held to the range at the top.
        e.go(&show, 20.0);
        assert_eq!((moving(&e, &show, 20.25, I1), moving(&e, &show, 20.25, I2), moving(&e, &show, 20.75, I2)), (0.7, 1.0, 0.8));
        // Cue 3 releases it over its two seconds, and BACK brings it back.
        e.go(&show, 30.0);
        assert_eq!([30.25, 31.25, 32.25].map(|t| moving(&e, &show, t, I1)), [0.675, 0.575, 0.5]);
        e.back(&show, 40.0);
        assert_eq!((moving(&e, &show, 40.25, I1), moving(&e, &show, 41.25, I1)), (0.55, 0.7));
        // The DMX thread's copy plays the same, and by hand it runs at once.
        assert_eq!(e.replica().universes(&show, 41.25), e.universes(&show, 41.25));
        let mut hand = Engine::new();
        hand.programmer.insert(I1, 0.5);
        hand.start_effect(show.cues[0].effects[0].effect.clone(), 5.0);
        assert_eq!((moving(&hand, &show, 5.25, I1), hand.set_by_hand()), (0.7, 3));
        hand.end_effect(&show.cues[0].effects[0].effect, None);
        assert_eq!((moving(&hand, &show, 5.25, I1), hand.set_by_hand()), (0.5, 1), "ended, and what else is set by hand left");
    }

    #[test]
    fn a_custom_preset_edited_or_deleted_while_it_runs_changes_the_stage_at_once() {
        use crate::show::{Curve, Point, Track};
        let mut show = drawn();
        let id = show.presets[0].id;
        let mut e = Engine::new();
        e.go(&show, 0.0);
        assert_eq!(moving(&e, &show, 5.25, I1), 0.7);
        // The top of the wave drawn half as high, and the curve a step.
        show.custom_mut(id).unwrap().tracks.get_mut(&Track::Intensity).unwrap()[0] = Point::level(0.25, 0.5, Curve::Step);
        assert_eq!((moving(&e, &show, 5.25, I1), moving(&e, &show, 5.5, I1), moving(&e, &show, 5.75, I1)), (0.6, 0.6, 0.3));
        // A track with no points does nothing, and nor does a preset that is gone.
        show.custom_mut(id).unwrap().tracks.get_mut(&Track::Intensity).unwrap().clear();
        assert_eq!(moving(&e, &show, 5.25, I1), 0.5);
        show.presets.clear();
        show.stamp();
        assert_eq!(moving(&e, &show, 5.25, I1), 0.5, "the cue still starts it, and it does nothing");
        assert_eq!(show.missing_presets().len(), 1);
        // Deleted from the show, the cues that started it no longer do,
        // and it is off wherever it ran by hand.
        let mut show = drawn();
        let effect = show.cues[0].effects[0].effect.clone();
        let mut e = Engine::new();
        e.start_effect(Effect { channels: vec![11], ..effect }, 0.0);
        e.go(&show, 0.0);
        assert!(e.is_animated(&show, 5.0));
        show.remove_preset(id);
        e.forget_preset(id);
        assert!(show.cues[0].effects.is_empty() && e.effects.is_empty() && !e.is_animated(&show, 5.0));
        assert_eq!(moving(&e, &show, 5.25, I1), 0.5);
    }

}

