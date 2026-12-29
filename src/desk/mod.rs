//! The desk: the show, the engine that plays it, and the output that sends
//! it, with what moves playback from the console's side (GO, BACK,
//! Release) and the notice for the status bar. No window: the console's
//! window (`ui::console`) draws a desk and turns what the user does into
//! calls on it, and tests drive a desk directly, at times they choose.
//!
//! What goes out is not worked out here: the DMX thread plays from a copy
//! of the engine and the show (see `crate::playback`), which `push_frame`
//! keeps up to date, so the levels never wait for whoever holds the desk.
//! With an output that has no DMX thread (`Output::manual`, a test's),
//! `tick` does that thread's step, and the packets it would send can be
//! read back from the output.

mod effects;
mod patch;
mod programmer;

use std::collections::BTreeSet;
use std::time::Instant;

pub use programmer::{PICKER, SHARED};

use crate::engine::{Engine, Key, Look, Source};
use crate::output::Output;
use crate::playback::{self, Playback};
use crate::show::{CueNumber, Show, Watched};

pub struct Desk {
    pub show: Watched,
    pub engine: Engine,
    pub output: Output,
    /// The output side's copy of the engine and the show, played by the
    /// DMX thread.
    pub playback: Playback,
    /// How deep in `hold` the desk is: while it is, playback starts nothing
    /// by itself.
    holding: u32,
    /// Playback moved by itself (a follow, the remote) since `take_news`.
    news: bool,
    /// The message for the status bar: what a cue sent, or what went wrong.
    pub notice: Option<(String, bool)>,
    /// The channels selected, which the programmer sets.
    pub selected: BTreeSet<u32>,
    /// The cue open in the cue editor: what Record goes after and Update
    /// adds to.
    pub cue_selected: Option<CueNumber>,
    /// Editing the cue open in the cue editor without playing it: the
    /// channels show its look, and what is set goes into it.
    pub blind: bool,
    epoch: Instant,
    /// The time, in place of the clock (tests).
    pub fake_now: Option<f64>,
}

impl Desk {
    /// A desk with an empty show, sending through `output`. With a DMX
    /// thread, that thread keeps playback's time from here on.
    pub fn new(output: Output) -> Self {
        let desk = Desk { show: Watched::default(), engine: Engine::new(), output, playback: Playback::new(), holding: 0, news: false, notice: None, selected: BTreeSet::new(), cue_selected: None, blind: false, epoch: Instant::now(), fake_now: None };
        if desk.output.has_thread() {
            let (playback, epoch) = (desk.playback.clone(), desk.epoch);
            desk.output.drive(move |wire| playback.step(|| epoch.elapsed().as_secs_f64(), wire));
        }
        desk
    }

    /// Seconds since the desk was made: the clock playback runs on.
    pub fn now(&self) -> f64 {
        self.fake_now.unwrap_or_else(|| self.epoch.elapsed().as_secs_f64())
    }

    /// Put a show in place, with nothing active, selected or open.
    pub fn load_show(&mut self, show: Show) {
        self.selected.clear();
        self.cue_selected = None;
        self.blind = false;
        // The new show's OSC and MIDI fixtures are sent their values afresh.
        self.output.forget_fixtures();
        self.playing(|d| {
            d.show = show.into();
            d.engine = Engine::new();
        });
    }

    /// Hand the DMX thread's playback the stage as it is now. It works out
    /// the levels from it, at every interval, by itself.
    pub fn push_frame(&mut self) {
        self.exchange();
        // No DMX thread: the levels are worked out here.
        if !self.output.has_thread() && self.holding == 0 {
            self.playback.render(self.now(), &self.output);
        }
    }

    /// Take in what playback did by itself since the last time (a follow,
    /// what the remote asked for), then give it the engine and the show as
    /// they are here.
    fn exchange(&mut self) {
        let news = self.playback.publish(&mut self.engine, &self.show, self.holding > 0);
        self.news |= news.is_any();
        for notice in news.notices {
            self.notice = notice;
        }
    }

    /// Start something that moves playback from here: until `unhold`,
    /// playback starts nothing by itself, so a follow that falls due
    /// meanwhile goes either before it or after it, never across it.
    pub fn hold(&mut self) {
        self.holding += 1;
        self.exchange();
    }

    /// The end of what `hold` began: playback is handed the result.
    pub fn unhold(&mut self) {
        self.holding -= 1;
        self.push_frame();
    }

    /// Do `f`, which moves playback (GO, BACK, Record, the master: anything
    /// but setting values by hand), between `hold` and `unhold`.
    pub fn playing<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.hold();
        let done = f(self);
        self.unhold();
        done
    }

    /// What is done every `DMX_INTERVAL` on this side: what playback did by
    /// itself is taken in. Whether playback is moving (a fade or a follow
    /// to wait for).
    pub fn tick(&mut self) -> bool {
        let now = self.now();
        // No DMX thread: its work is done here, sending included.
        if !self.output.has_thread() {
            self.playback.step(|| now, &self.output);
            self.output.send_now();
        }
        self.engine.settle(now);
        self.exchange();
        self.engine.is_busy(now)
    }

    /// Whether playback moved by itself since last asked.
    pub fn take_news(&mut self) -> bool {
        std::mem::take(&mut self.news)
    }

    /// Send what cue `number` triggers, off this thread: what was sent is
    /// said when playback's news is next taken in. Called while held, so
    /// playback has the show as it is here.
    fn fire(&mut self, number: CueNumber) {
        if self.show.cues.iter().any(|c| c.number == number) {
            self.playback.trigger(number, &self.output);
        }
    }

    /// GO: the next cue, or say why not.
    pub fn go(&mut self) {
        self.playing(|d| {
            let now = d.now();
            match d.engine.go(&d.show, now) {
                Some(n) => d.fire(n),
                None => d.set_notice(playback::no_next(&d.show), false),
            }
        });
    }

    /// Go to cue `number`, if the show has it.
    pub fn go_to(&mut self, number: CueNumber) {
        self.playing(|d| {
            let now = d.now();
            if let Some(n) = d.engine.go_to(&d.show, number, now) {
                d.fire(n);
            }
        });
    }

    pub fn back(&mut self) {
        self.playing(|d| {
            let now = d.now();
            d.engine.back(&d.show, now);
        });
    }

    pub fn release(&mut self) {
        self.playing(|d| {
            let now = d.now();
            d.engine.release(&d.show, now);
        });
    }

    /// The cue being edited blind.
    pub fn blind_cue(&self) -> Option<CueNumber> {
        self.cue_selected.filter(|n| self.blind && self.show.cues.iter().any(|c| c.number == *n))
    }

    /// The look the channels show: the cue being edited blind, or the stage.
    pub fn look(&self) -> Look {
        match self.blind_cue() {
            Some(n) => self.engine.tracked_at(&self.show, n),
            None => self.engine.look(&self.show, self.now()),
        }
    }

    /// The look the channels show with the effects on stage running: what
    /// goes out. `look` is what they swing around, which is what the
    /// programmer's values show and are typed over.
    pub fn moving_look(&self) -> Look {
        match self.blind_cue() {
            Some(n) => self.engine.tracked_at(&self.show, n),
            None => self.engine.animated(&self.show, self.now()),
        }
    }

    /// Whether an effect is moving what the channels show, with no fade
    /// or follow under way.
    pub fn animating(&self) -> bool {
        self.blind_cue().is_none() && self.engine.is_animated(&self.show, self.now())
    }

    /// Where a parameter's value comes from, for coloring: in the cue being
    /// edited blind, or on stage.
    pub fn source(&self, key: Key) -> Source {
        match self.blind_cue() {
            Some(n) => self.engine.cue_source(&self.show, key, n),
            None => self.engine.source(&self.show, key),
        }
    }

    /// Edit the cue open in the cue editor blind, or stop. Why not, if
    /// there is no cue open.
    pub fn toggle_blind(&mut self) -> Result<bool, &'static str> {
        if self.blind {
            self.blind = false;
        } else if self.cue_selected.is_some() {
            self.blind = true;
        } else {
            return Err("Click a cue first to edit it blind");
        }
        Ok(self.blind)
    }

    /// Record and Update do nothing while a cue is edited blind: what is
    /// set already goes into it. Whether one is, said so.
    fn refused_blind(&mut self) -> bool {
        let Some(n) = self.blind_cue() else { return false };
        self.set_notice(format!("Editing cue {n} blind: changes are already in it"), false);
        true
    }

    /// Record: a new cue from the stage, after the cue open in the cue
    /// editor or else the active one, then open. Whether the show changed.
    pub fn record(&mut self) -> bool {
        if self.refused_blind() {
            return false;
        }
        let after = self.cue_selected.filter(|n| self.show.cues.iter().any(|c| c.number == *n));
        match self.playing(|d| {
            let now = d.now();
            d.engine.record(&mut d.show, after, now)
        }) {
            Ok(n) => {
                self.cue_selected = Some(n);
                self.set_notice(self.stored_notice("Recorded", n), false);
            }
            Err(e) => self.set_notice(e.to_string(), true),
        }
        true
    }

    /// The cue Update adds to: the one open in the cue editor, or else
    /// the active one.
    pub fn update_target(&self) -> Option<CueNumber> {
        self.cue_selected.filter(|n| self.show.cues.iter().any(|c| c.number == *n)).or(self.engine.active())
    }

    /// Update: what is set goes into `update_target`. Whether the show changed.
    pub fn update(&mut self) -> bool {
        if self.refused_blind() {
            return false;
        }
        let target = self.update_target();
        match self.playing(|d| {
            let now = d.now();
            d.engine.update(&mut d.show, target, now)
        }) {
            Ok(n) => self.set_notice(self.stored_notice("Updated", n), false),
            Err(e) => self.set_notice(e.to_string(), true),
        }
        true
    }

    /// What Record or Update says: whether what was set is still on stage.
    fn stored_notice(&self, what: &str, n: CueNumber) -> String {
        if self.engine.set_by_hand() == 0 {
            format!("{what} cue {n}")
        } else {
            format!("{what} cue {n}. What you set stays on stage until you Clear.")
        }
    }

    pub fn clear_programmer(&mut self) {
        self.engine.programmer.clear();
        self.engine.effects.clear();
        self.push_frame();
    }

    pub fn set_blackout(&mut self, on: bool) {
        self.playing(|d| d.engine.blackout = on);
    }

    pub fn set_master(&mut self, level: f32) {
        self.playing(|d| d.engine.grand_master = level.clamp(0.0, 1.0));
    }

    /// Delete cue `number`; one open in the cue editor is closed.
    pub fn delete_cue(&mut self, number: CueNumber) {
        self.playing(|d| {
            let now = d.now();
            d.engine.delete(&mut d.show, number, now);
        });
        if self.cue_selected == Some(number) {
            self.cue_selected = None;
            self.blind = false;
        }
        self.set_notice(format!("Deleted cue {number}"), false);
    }

    /// Number every cue 1, 2, 3 and on; the cue open stays open.
    pub fn renumber_all(&mut self) {
        let moved = self.playing(|d| d.engine.renumber_all(&mut d.show));
        if let Some(sel) = self.cue_selected {
            self.cue_selected = moved.iter().find(|(from, _)| *from == sel).map_or(Some(sel), |(_, to)| Some(*to));
        }
        self.set_notice(format!("Renumbered the cues 1 to {}", self.show.cues.len()), false);
    }

    /// Give the cue open in the cue editor the number `to`.
    pub fn renumber_open_cue(&mut self, to: CueNumber) -> Result<(), String> {
        let Some(from) = self.cue_selected else { return Ok(()) };
        self.playing(|d| {
            let now = d.now();
            d.engine.renumber(&mut d.show, from, to, now)
        })
        .map_err(|e| e.to_string())?;
        self.cue_selected = Some(to);
        Ok(())
    }

    /// Select every patched channel.
    pub fn select_all(&mut self) {
        self.selected = self.show.patch.iter().map(|f| f.channel).collect();
    }

    /// Say that a file kept from last time was set aside, after any other
    /// that was: each is a file the operator may want back.
    pub fn report(&mut self, problem: Option<String>) {
        let Some(problem) = problem else { return };
        self.notice = Some(match self.notice.take() {
            Some((before, true)) => (format!("{before}; {problem}"), true),
            _ => (problem, true),
        });
    }

    pub fn set_notice(&mut self, text: impl Into<String>, error: bool) {
        self.notice = Some((text.into(), error));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::net::SocketAddr;

    use super::*;
    use crate::show::Protocol;

    /// The slots of the last Art-Net packet for `universe` (from 1) in
    /// what an output sent.
    pub fn artnet(sent: &[(SocketAddr, Vec<u8>)], universe: u16) -> Option<[u8; 512]> {
        sent.iter().rev().map(|(_, p)| p).find(|p| p.starts_with(b"Art-Net\0") && u16::from_le_bytes([p[14], p[15]]) + 1 == universe).map(|p| p[18..530].try_into().unwrap())
    }

    /// An sACN packet as a receiver reads it: (universe, sequence,
    /// terminated, first slot).
    fn sacn(p: &[u8]) -> (u16, u8, bool, u8) {
        assert_eq!(&p[4..16], b"ASC-E1.17\0\0\0", "an sACN packet");
        (u16::from_be_bytes([p[113], p[114]]), p[111], p[112] & 0x40 != 0, p[126])
    }

    /// A desk with nothing behind it but a manual output, at time `0`.
    fn desk(show: Show) -> Desk {
        let mut desk = Desk::new(Output::manual());
        desk.fake_now = Some(0.0);
        desk.load_show(show);
        desk.output.take_sent();
        desk
    }

    fn at(desk: &mut Desk, t: f64) -> Vec<(SocketAddr, Vec<u8>)> {
        desk.fake_now = Some(t);
        desk.tick();
        desk.output.take_sent()
    }

    #[test]
    fn go_fades_on_the_wire_as_art_net() {
        let mut desk = desk(Show::demo());
        desk.go();
        // Its OSC aside, only DMX.
        desk.output.take_sent();
        // Cue 1 fades front 1 (address 101) to 70% over 3 s.
        let sent = at(&mut desk, 1.5);
        assert!(!sent.is_empty() && sent.iter().all(|(to, p)| to.port() == airsplice_dmx::ARTNET_PORT && p.len() == 530), "{} packets", sent.len());
        let (_, p) = &sent[0];
        assert_eq!((&p[8..10], &p[10..12]), (&[0x00, 0x50][..], &[0, 14][..]), "ArtDmx, protocol 14");
        assert_eq!(artnet(&sent, 1).unwrap()[100], 89, "35%, halfway through the fade");
        let later = at(&mut desk, 10.0);
        assert_eq!(artnet(&later, 1).unwrap()[100], 179);
        assert_eq!(later[0].1[12], p[12].wrapping_add(1).max(1), "the next sequence number");
    }

    #[test]
    fn sacn_goes_to_its_multicast_group_and_is_terminated_when_the_host_changes() {
        let mut show = Show::demo();
        show.output.protocol = Protocol::Sacn;
        let mut desk = desk(show);
        let sent = at(&mut desk, 1.0);
        assert!(sent.iter().all(|(to, _)| *to == "239.255.0.1:5568".parse().unwrap()), "{sent:?}");
        let (universe, first, terminated, _) = sacn(&sent[0].1);
        assert_eq!((universe, terminated), (1, false));
        // To one node: the multicast stream is ended first, three times,
        // each with its own sequence number, and the node is sent data.
        desk.show.output.dmx_host = "10.0.0.9".into();
        desk.push_frame();
        let sent = at(&mut desk, 1.1);
        let heard: Vec<(String, (u16, u8, bool, u8))> = sent.iter().map(|(to, p)| (to.to_string(), sacn(p))).collect();
        let next = |s: u8| s.wrapping_add(1).max(1);
        assert_eq!(heard[..3].iter().map(|h| (h.0.as_str(), h.1.1, h.1.2)).collect::<Vec<_>>(), [("239.255.0.1:5568", next(first), true), ("239.255.0.1:5568", next(next(first)), true), ("239.255.0.1:5568", next(next(next(first))), true)]);
        assert_eq!(&heard[3..].iter().map(|h| (h.0.as_str(), h.1.2)).collect::<Vec<_>>(), &[("10.0.0.9:5568", false)]);
    }

    #[test]
    fn a_cues_osc_goes_to_its_host_and_is_said() {
        let mut desk = desk(Show::demo());
        desk.go();
        desk.push_frame();
        let sent = desk.output.take_sent();
        let osc: Vec<_> = sent.iter().filter(|(to, _)| to.port() == 8000).collect();
        assert_eq!(osc.len(), 1, "{sent:?}");
        assert_eq!((osc[0].0, osc[0].1.as_slice()), ("127.0.0.1:8000".parse().unwrap(), airsplice_remote::osc::message("/airsplice/clip/1", &[]).as_slice()));
        assert_eq!(desk.notice, Some(("Cue 1 sent OSC /airsplice/clip/1".into(), false)));
        // A host name is never looked up by a manual output: not found.
        desk.show.output.osc_host = "show-laptop".into();
        desk.go();
        desk.push_frame();
        assert!(desk.notice.as_ref().is_some_and(|n| n.1 && n.0.contains("show-laptop not found")), "{:?}", desk.notice);
    }

    #[test]
    fn a_follow_goes_by_itself_and_sends_its_cues_triggers() {
        let mut show = Show::demo();
        show.cues[0].follow = Some(1.0);
        let mut desk = desk(show);
        desk.go();
        assert!(desk.tick(), "fading");
        desk.output.take_sent();
        at(&mut desk, 0.5);
        assert_eq!(desk.engine.active(), Some(CueNumber::whole(1)));
        let sent = at(&mut desk, 1.0);
        assert!(desk.take_news(), "playback moved by itself");
        assert_eq!(desk.engine.active(), Some(CueNumber::whole(2)));
        assert!(sent.iter().any(|(to, p)| to.port() == 8000 && *p == airsplice_remote::osc::message("/airsplice/clip/2", &[])), "cue 2's OSC");
        assert_eq!(desk.notice, Some(("Cue 2 sent OSC /airsplice/clip/2".into(), false)));
    }

    /// A bar of `n` RGB pixels, no dimmer.
    fn bar(n: u16) -> airsplice_fixture::FixtureType {
        use airsplice_fixture::{Attribute, Control, FixtureType, Mode, Protocol as Speaks};
        let controls = (0..n)
            .flat_map(|i| {
                [("Red", Attribute::Red), ("Green", Attribute::Green), ("Blue", Attribute::Blue)]
                    .into_iter()
                    .enumerate()
                    .map(move |(j, (c, a))| Control::dmx(&format!("{c} {}", i + 1), a, vec![i * 3 + j as u16 + 1]))
            })
            .collect();
        FixtureType { key: "own/bar".into(), manufacturer: String::new(), model: "Bar".into(), modes: vec![Mode { name: format!("{} channels", n * 3), protocol: Speaks::Dmx, controls, other: Default::default() }], other: Default::default() }
    }

    #[test]
    fn master_and_blackout_scale_intensity_only() {
        let mut desk = desk(Show::demo());
        desk.selected = [1, 21].into();
        desk.program(crate::show::Param::INTENSITY, 1.0);
        desk.program(crate::show::Param::PAN, 1.0);
        desk.set_master(0.5);
        // Dimmer 1 is at 101; spot 1 at 141: pan, pan fine, tilt, tilt fine, intensity.
        let levels = |desk: &mut Desk| {
            desk.push_frame();
            let u = artnet(&at(desk, 0.0), 1).unwrap();
            (u[100], u[140], u[144])
        };
        assert_eq!(levels(&mut desk), (128, 255, 128));
        desk.set_blackout(true);
        assert_eq!(levels(&mut desk), (0, 255, 0));
    }

    #[test]
    fn the_picker_colors_every_pixel_of_a_bar() {
        let mut show = Show::default();
        show.add_fixtures(&bar(3), "9 channels", 1, 2, airsplice_fixture::Destination::Dmx { universe: 1, address: 20 }).unwrap();
        let mut desk = desk(show);
        desk.selected = [2].into();
        assert!(!desk.program_rgb([1.0, 0.0, 0.5]), "into the programmer, not a cue");
        desk.program(crate::show::Param::INTENSITY, 1.0);
        desk.push_frame();
        desk.output.send_now();
        assert_eq!(artnet(&desk.output.take_sent(), 1).unwrap()[19..28], [255, 0, 128, 255, 0, 128, 255, 0, 128]);
    }

    #[test]
    fn a_chase_by_hand_steps_along_the_selection_on_the_wire() {
        use crate::show::{Param, Preset};
        let mut desk = desk(Show::demo());
        desk.selected = [1, 2, 3, 11].into();
        assert_eq!(desk.presets(), [Preset::Pulse, Preset::Wave, Preset::Chase, Preset::Flicker, Preset::Rainbow], "what any of them can run");
        desk.selected = [1, 2, 3].into();
        desk.program(Param::INTENSITY, 0.5);
        assert!(!desk.start_effect(Preset::Chase), "by hand, not into a cue");
        // The three front dimmers are at 101 to 103: one up at a time, a
        // third of a second each.
        let levels = |desk: &mut Desk, t: f64| {
            desk.fake_now = Some(t);
            desk.push_frame();
            artnet(&at(desk, t), 1).unwrap()[100..103].to_vec()
        };
        assert_eq!((levels(&mut desk, 0.1), levels(&mut desk, 0.4), levels(&mut desk, 0.7), levels(&mut desk, 1.1)), (vec![255, 0, 0], vec![0, 255, 0], vec![0, 0, 255], vec![255, 0, 0]));
        assert!(desk.animating() && !desk.tick(), "moving with no fade or follow");
        // Under the master and blackout, as intensity is.
        desk.set_master(0.5);
        assert_eq!(levels(&mut desk, 1.1), [128, 0, 0]);
        desk.set_blackout(true);
        assert_eq!(levels(&mut desk, 1.1), [0, 0, 0]);
        desk.set_blackout(false);
        desk.set_master(1.0);
        // Its size changed: the same effect on all three, still in step.
        desk.selected = [2].into();
        assert!(!desk.tune_effect(crate::show::Drives::Intensity, |e| e.size = 0.25));
        assert_eq!(levels(&mut desk, 1.1), [191, 64, 64]);
        assert_eq!(desk.selected_effects().iter().map(|(run, by_hand)| (run.effect.preset, run.effect.channels.clone(), *by_hand)).collect::<Vec<_>>(), [(Preset::Chase, vec![1, 2, 3], true)]);
        // Stopped on the one selected; Clear takes the rest, with the levels.
        desk.stop_effects(None);
        assert_eq!(levels(&mut desk, 1.1), [191, 128, 64]);
        desk.clear_programmer();
        assert_eq!(levels(&mut desk, 1.1), [0, 0, 0]);
        assert!(!desk.animating());
    }

    #[test]
    fn effects_set_blind_go_into_the_cue_and_not_on_stage() {
        use crate::show::{Drives, Preset};
        let mut desk = desk(Show::demo());
        desk.cue_selected = Some(CueNumber::whole(2));
        assert_eq!(desk.toggle_blind(), Ok(true));
        desk.selected = [11, 12, 21].into();
        assert!(desk.start_effect(Preset::Rainbow), "the show changed");
        assert!(desk.engine.effects.is_empty() && !desk.animating());
        let cue = |desk: &Desk, n: u32| desk.show.cues.iter().find(|c| c.number == CueNumber::whole(n)).unwrap().clone();
        assert_eq!(cue(&desk, 2).effects.iter().map(|s| (s.effect.preset, s.effect.channels.clone())).collect::<Vec<_>>(), [(Preset::Rainbow, vec![11, 12, 21])]);
        assert_eq!(cue(&desk, 3).release[&Drives::Color].iter().copied().collect::<Vec<_>>(), [11, 12, 21], "cue only: the next cue stops it");
        assert_eq!(desk.effects_shown().len(), 3, "the tiles show the cue's");
        // A knob changes the cue's effect, which stays one effect.
        assert!(desk.tune_effect(Drives::Color, |e| e.rate = 0.5));
        assert_eq!(cue(&desk, 2).effects.iter().map(|s| (s.effect.rate, s.only.clone())).collect::<Vec<_>>(), [(0.5, vec![])]);
        // Stopped, the cue no longer starts it.
        assert!(desk.stop_effects(Some(Drives::Color)));
        assert!(cue(&desk, 2).effects.is_empty() && cue(&desk, 2).release.is_empty());
    }

    #[test]
    fn a_follow_sends_its_cues_msc_from_the_midi_source_and_says_so() {
        let mut show = Show::demo();
        show.cues[0].follow = Some(1.0);
        show.cues[1].osc.clear();
        show.cues[1].msc = "GO 2".into();
        show.output.msc_device = 5;
        let mut desk = desk(show);
        desk.go();
        desk.output.take_midi();
        at(&mut desk, 1.0);
        assert_eq!(desk.engine.active(), Some(CueNumber::whole(2)));
        // Universal real time, device 5, MSC, the lighting format, GO, cue 2.
        let format = desk.show.output.msc_format.byte();
        assert_eq!(desk.output.take_midi(), [(crate::output::midi::PORT_NAME.to_string(), vec![0xf0, 0x7f, 5, 0x02, format, 0x01, b'2', 0xf7])]);
        assert_eq!(desk.notice, Some(("Cue 2 sent MSC GO 2".into(), false)));
    }

    #[test]
    fn record_goes_after_the_open_cue_and_blind_takes_values_into_it() {
        let mut desk = desk(Show::demo());
        let intensity = crate::show::Param::INTENSITY;
        desk.selected = [1].into();
        desk.cue_selected = Some(CueNumber::whole(1));
        desk.program(intensity, 0.5);
        assert!(desk.record());
        assert_eq!(desk.cue_selected, Some(CueNumber::parse("1.5").unwrap()), "after cue 1, and open");
        assert!(desk.notice.as_ref().is_some_and(|n| n.0.starts_with("Recorded cue 1.5")), "{:?}", desk.notice);
        // Blind on cue 2: a value goes into it, not on stage, and Record
        // and Update refuse.
        desk.engine.programmer.clear();
        desk.cue_selected = Some(CueNumber::whole(2));
        assert_eq!(desk.toggle_blind(), Ok(true));
        assert!(desk.program(intensity, 0.25), "the show changed");
        assert!(desk.engine.programmer.is_empty());
        assert_eq!(desk.show.cues.iter().find(|c| c.number == CueNumber::whole(2)).unwrap().moves[&1][&intensity], 0.25);
        assert!(!desk.record() && !desk.update());
        assert_eq!(desk.toggle_blind(), Ok(false));
        desk.cue_selected = None;
        assert!(desk.toggle_blind().is_err(), "no cue open");
    }

    #[test]
    fn a_retyped_fixture_keeps_its_cue_values_under_renamed_controls() {
        let mut show = Show::default();
        let t = bar(1);
        show.add_fixtures(&t, "3 channels", 1, 1, airsplice_fixture::Destination::Dmx { universe: 1, address: 1 }).unwrap();
        let red = crate::show::Param::named("Red 1");
        show.cues.push(crate::show::Cue { number: CueNumber::whole(1), moves: [(1, [(red, 0.75)].into())].into(), ..Default::default() });
        let mut desk = desk(show);
        let mut changed = t.clone();
        changed.key = "own/bar-2".into();
        changed.modes[0].controls[0].name = "Rouge".into();
        assert!(desk.retype("own/bar", &changed, Some(&t)));
        assert_eq!(desk.show.patch[0].type_key, "own/bar-2");
        assert_eq!(desk.show.cues[0].moves[&1].get(&crate::show::Param::named("Rouge")), Some(&0.75));
        assert!(!desk.retype("own/nothing", &changed, None), "no fixture had that type");
    }
}
