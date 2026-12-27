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

use std::time::Instant;

use crate::engine::Engine;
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
    epoch: Instant,
    /// The time, in place of the clock (tests).
    pub fake_now: Option<f64>,
}

impl Desk {
    /// A desk with an empty show, sending through `output`. With a DMX
    /// thread, that thread keeps playback's time from here on.
    pub fn new(output: Output) -> Self {
        let desk = Desk { show: Watched::default(), engine: Engine::new(), output, playback: Playback::new(), holding: 0, news: false, notice: None, epoch: Instant::now(), fake_now: None };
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

    /// Put a show in place, with nothing active.
    pub fn load_show(&mut self, show: Show) {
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
}
