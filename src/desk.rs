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
        // No DMX thread: its work is done here.
        if !self.output.has_thread() {
            self.playback.step(|| now, &self.output);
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
