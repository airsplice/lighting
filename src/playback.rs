//! Playback kept in time by the DMX thread, not by the window.
//!
//! The console owns the show and the engine, and everything that edits
//! them. What goes out must not wait for it, though: a slow draw, a file
//! dialog or a save would freeze a fade and hold a follow back. So the
//! output side plays from a copy of its own: the console hands it the
//! engine (`Engine::replica`) and the show whenever either changes
//! (`Playback::publish`), and every `DMX_INTERVAL` the DMX thread moves
//! that copy on (`Playback::step`): it starts the follows that are due,
//! carries out what the OSC remote asks for, and renders the levels as they
//! are at that moment. What the cues it went to trigger, and OSC, MIDI and
//! Hue fixtures' values, are sent from the thread beside it (`Wire::later`),
//! since sending those can take a while and the levels must not wait.
//!
//! Both sides read one clock (seconds since the console's epoch), and both
//! run the same engine code, so the copy shows what the console's engine
//! would at the same time, to the bit.
//!
//! When the copy has moved by itself (a follow, a remote's GO), the console
//! takes where it has got to (`Engine::adopt`) the next time it publishes,
//! which it does at every tick and before anything of its own that moves
//! playback. While the console is in the middle of that (`held`), the copy
//! starts nothing by itself: fades run on, and follows and the remote wait
//! the moment it takes. That is what keeps a follow and a GO pressed at the
//! same instant from both going to the same cue.

use std::sync::{Arc, Mutex};

use crate::engine::{Engine, Rendered};
use crate::output::{Frame, Wire};
use crate::remote::{Command, Commands};
use crate::show::{CueNumber, Show};

/// The most remote commands carried out at one step, so a flood cannot
/// hold the levels up.
const AT_ONCE: usize = 32;

/// A message for the status bar, and whether it is an error; none clears
/// the one showing.
pub type Notice = Option<(String, bool)>;

/// What playback did by itself since the console last asked.
#[derive(Debug, Default, PartialEq)]
pub struct News {
    /// Whether it moved: the console's engine has been brought up to date.
    pub moved: bool,
    /// What to say about it, in order.
    pub notices: Vec<Notice>,
}

impl News {
    pub fn is_any(&self) -> bool {
        self.moved || !self.notices.is_empty()
    }
}

struct Stage {
    engine: Engine,
    show: Arc<Show>,
    /// The console is changing playback itself: start nothing here.
    held: bool,
    /// The engine here has moved since the console last took it.
    moved: bool,
    notices: Vec<Notice>,
    remote: Option<Commands>,
}

/// The output side's playback. Cloning gives another handle to the same.
#[derive(Clone)]
pub struct Playback {
    stage: Arc<Mutex<Stage>>,
}

impl Default for Playback {
    fn default() -> Self {
        Playback { stage: Arc::new(Mutex::new(Stage { engine: Engine::new(), show: Arc::default(), held: false, moved: false, notices: Vec::new(), remote: None })) }
    }
}

/// What a step did that is still to be said or sent.
enum Done {
    /// Went to a cue, whose triggers are to be sent.
    Went(CueNumber),
    Said(Notice),
}

impl Playback {
    pub fn new() -> Self {
        Playback::default()
    }

    /// The console's side of the exchange. First `engine` is brought up to
    /// date with what playback did by itself, if anything; then playback is
    /// given `engine` and `show` as they are. With `held`, it starts nothing
    /// by itself until the next call without.
    pub fn publish(&self, engine: &mut Engine, show: &Show, held: bool) -> News {
        let mut stage = self.stage.lock().unwrap();
        if stage.show.revision() != show.revision() {
            // Copying a big show takes a moment: not with the lock held.
            drop(stage);
            let copy = Arc::new(show.clone());
            stage = self.stage.lock().unwrap();
            stage.show = copy;
        }
        let news = News { moved: stage.moved, notices: std::mem::take(&mut stage.notices) };
        if stage.moved {
            engine.adopt(&stage.engine);
            stage.moved = false;
        }
        let replica = engine.replica();
        replica.share_kept(&stage.engine);
        stage.engine = replica;
        stage.held = held;
        news
    }

    /// Where the remote's commands come from, or none.
    pub fn listen(&self, remote: Option<Commands>) {
        self.stage.lock().unwrap().remote = remote;
    }

    /// One interval's work, at the time `now` gives (read once nothing can
    /// change under it, so it is never earlier than a time the console has
    /// published with): fades settle, a follow that is due goes, the
    /// remote's commands are carried out, cues gone to have their triggers
    /// sent, and the levels at that time are handed to `wire`.
    pub fn step(&self, now: impl FnOnce() -> f64, wire: &Wire) {
        let mut stage = self.stage.lock().unwrap();
        let now = now();
        let mut done = Vec::new();
        let mut moved = false;
        if stage.held {
            stage.engine.settle(now);
        } else {
            let Stage { engine, show, remote, .. } = &mut *stage;
            if let Some(fired) = engine.tick(show, now) {
                done.push(Done::Went(fired));
            }
            for command in remote.as_ref().map_or(Vec::new(), |r| r.take(AT_ONCE)) {
                moved = true;
                match command {
                    Command::Go => done.push(go(engine, show, now)),
                    Command::GoTo(n) => match engine.go_to(show, n, now) {
                        Some(n) => done.push(Done::Went(n)),
                        None => done.push(Done::Said(Some((format!("OSC asked for cue {n}, which is not in the show"), true)))),
                    },
                    Command::Back => engine.back(show, now),
                    Command::Release => engine.release(show, now),
                    Command::Blackout(on) => engine.blackout = on.unwrap_or(!engine.blackout),
                    Command::Master(level) => engine.grand_master = level.clamp(0.0, 1.0),
                }
            }
        }
        stage.moved |= moved || !done.is_empty();
        let out = stage.engine.render(&stage.show, now);
        let show = stage.show.clone();
        drop(stage);
        // Nothing is sent with the lock held, and nothing that may take a
        // while (a host name to look up, a MIDI port) is sent from here at
        // all: neither the console nor the next interval's levels wait for
        // it. Cues' triggers go in order, and are said in order.
        for d in done {
            let (playback, show) = (self.clone(), show.clone());
            wire.later(move |wire| {
                let notice = match d {
                    Done::Went(n) => fire(&show, wire, n),
                    Done::Said(notice) => notice,
                };
                playback.stage.lock().unwrap().notices.push(notice);
            });
        }
        send(&show, wire, out);
    }

    /// Send what cue `number` triggers, as the show was last published,
    /// from the thread beside the DMX thread (`Wire::later`): a cue's OSC
    /// may have a host name to look up, which can take seconds, and
    /// whoever asks (the window, at a GO) must not wait for that. What was
    /// sent is said with the rest of playback's news, after what was said
    /// before it.
    pub fn trigger(&self, number: CueNumber, wire: &Wire) {
        let (playback, show) = (self.clone(), self.stage.lock().unwrap().show.clone());
        wire.later(move |wire| {
            let notice = fire(&show, wire, number);
            playback.stage.lock().unwrap().notices.push(notice);
        });
    }

    /// Hand `wire` the levels at `now` and nothing else: no follow goes.
    /// For a console with no DMX thread to step it (tests).
    pub fn render(&self, now: f64, wire: &Wire) {
        let stage = self.stage.lock().unwrap();
        let out = stage.engine.render(&stage.show, now);
        let show = stage.show.clone();
        drop(stage);
        send(&show, wire, out);
    }
}

/// GO: the next cue, or why not.
fn go(engine: &mut Engine, show: &Show, now: f64) -> Done {
    match engine.go(show, now) {
        Some(n) => Done::Went(n),
        None => Done::Said(Some((no_next(show).into(), false))),
    }
}

/// What GO says when there is no cue to go to.
pub fn no_next(show: &Show) -> &'static str {
    if show.cues.is_empty() { "No cues yet: set some levels and press Record" } else { "End of the cue list" }
}

/// Send what cue `number` triggers: its OSC and its MIDI Show Control.
/// What to say about it.
pub fn fire(show: &Show, wire: &Wire, number: CueNumber) -> Notice {
    let cue = show.cues.iter().find(|c| c.number == number)?;
    let mut sent = Vec::new();
    let mut failed = None;
    if !cue.osc.trim().is_empty() {
        match wire.send_osc(&show.output, &cue.osc) {
            Ok(s) => sent.push(format!("OSC {s}")),
            Err(e) => failed = Some(e),
        }
    }
    if !cue.msc.trim().is_empty() {
        match wire.send_msc(&show.output, &cue.msc) {
            Ok(s) => sent.push(format!("MSC {s}")),
            Err(e) => failed = Some(e),
        }
    }
    match failed {
        Some(e) => Some((format!("Cue {number}: {e}"), true)),
        None if !sent.is_empty() => Some((format!("Cue {number} sent {}", sent.join(", ")), false)),
        None => None,
    }
}

/// Hand `wire` what is on stage: the DMX levels, each OSC and MIDI
/// fixture's messages, and each Hue light's state.
fn send(show: &Show, wire: &Wire, out: Rendered) {
    let o = &show.output;
    wire.set_frame(Frame { universes: out.universes, protocol: Some(o.protocol), host: o.dmx_host.clone(), interface: o.dmx_interface.clone(), usb_port: o.usb_port.clone(), usb_universe: o.usb_universe });
    wire.set_values(out.osc, out.midi, out.hue);
}

#[cfg(test)]
mod tests {
    use std::net::UdpSocket;
    use std::time::{Duration, Instant};

    use super::*;
    use airsplice_remote::osc::message as osc_message;
    use crate::output::{DMX_INTERVAL, Output};
    use crate::show::tests::add;
    use crate::show::{Cue, Param};

    /// Two dimmers, sent as Art-Net to `dmx` and with cues' OSC to `osc`,
    /// both on this computer, and four cues: the first fades dimmer 1 up
    /// over `fade` seconds, and each goes on to the next by itself.
    fn show(dmx: &UdpSocket, osc: &UdpSocket, fade: f64, follows: [f64; 3]) -> Show {
        let mut show = Show::default();
        add(&mut show, "airsplice/dimmer", 2, 1, 1, 1);
        show.output.dmx_host = format!("127.0.0.1:{}", dmx.local_addr().unwrap().port());
        show.output.osc_port = osc.local_addr().unwrap().port();
        let cue = |n: u32, fade: f64, follow: Option<f64>, channel: u32, level: f32| Cue {
            number: CueNumber::whole(n),
            fade,
            follow,
            osc: format!("/cue/{n}"),
            moves: [(channel, [(Param::INTENSITY, level)].into())].into(),
            ..Cue::default()
        };
        show.cues = vec![cue(1, fade, Some(follows[0]), 1, 1.0), cue(2, 0.0, Some(follows[1]), 2, 0.5), cue(3, 0.0, Some(follows[2]), 2, 1.0), cue(4, 0.5, None, 1, 0.0)];
        show
    }

    fn socket(timeout: Duration) -> UdpSocket {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(timeout)).unwrap();
        socket
    }

    /// The OSC addresses waiting at `socket`, in order.
    fn heard(socket: &UdpSocket) -> Vec<String> {
        let mut all = Vec::new();
        let mut buf = [0u8; 64];
        while let Ok(n) = socket.recv(&mut buf) {
            all.push(String::from_utf8_lossy(&buf[..n]).trim_end_matches('\0').split('\0').next().unwrap().to_string());
        }
        all
    }

    #[test]
    fn a_fade_and_a_chain_of_follows_run_with_the_console_not_ticking() {
        let (dmx, osc) = (socket(Duration::from_millis(20)), socket(Duration::from_millis(20)));
        // Each follow is due a hundredth of a second before a step.
        let show = show(&dmx, &osc, 2.0, [2.49, 0.25, 0.25]);
        // A wire that sends, with nobody driving it: stepped here, at times
        // chosen here.
        let output = Output::start();
        let playback = Playback::new();
        // The console presses GO, hands playback the stage, and is then not
        // heard from again: no tick, nothing published.
        let mut console = Engine::new();
        console.go(&show, 10.0);
        assert_eq!(playback.publish(&mut console, &show, false), News::default());
        // The engine as the console would have run it had it ticked on time.
        let mut book = Engine::new();
        book.go(&show, 10.0);
        let interval = DMX_INTERVAL.as_secs_f64();
        let mut went = Vec::new();
        let mut levels = Vec::new();
        for i in 1..=160 {
            let now = 10.0 + i as f64 * interval;
            playback.step(|| now, &output);
            if let Some(n) = book.tick(&show, now) {
                went.push((i, n));
            }
            assert_eq!(output.frame().universes, book.render(&show, now).universes, "step {i}: to the bit what the engine gives at that time");
            levels.push(output.frame().universes[&1][0]);
        }
        // The fade moved at every interval of its 2 s (80 steps), by no
        // more than an interval's worth (255 / 80, rounded either way).
        let fade = &levels[..80];
        assert!(fade.windows(2).all(|w| (1..=5).contains(&(w[1] - w[0]))), "{fade:?}");
        assert_eq!((fade[0], fade[79]), (3, 255));
        // The follows went at the first step after they were due (2.49 s,
        // then 0.25 s apart), each sending its cue's OSC, and the last
        // cue's fade ran too, timed from when it was due.
        assert_eq!(went, [(100, CueNumber::whole(2)), (110, CueNumber::whole(3)), (120, CueNumber::whole(4))]);
        output.sent();
        assert_eq!(heard(&osc), ["/cue/2", "/cue/3", "/cue/4"]);
        assert_eq!((levels[118], levels[119], levels[129], levels[139]), (255, 250, 122, 0), "cue 4 fades dimmer 1 out over 0.5 s from 12.99");
        // When the console comes back it learns where playback has got to.
        let news = playback.publish(&mut console, &show, false);
        assert!(news.moved);
        assert_eq!(news.notices, [2, 3, 4].map(|n| Some((format!("Cue {n} sent OSC /cue/{n}"), false))));
        assert_eq!(console.active(), Some(CueNumber::whole(4)));
        assert_eq!(console.look(&show, 14.0), book.look(&show, 14.0));
        assert_eq!(playback.publish(&mut console, &show, false), News::default(), "told once");
    }

    #[test]
    fn the_dmx_thread_keeps_time_while_the_console_is_stuck() {
        let (dmx, osc) = (socket(Duration::from_millis(500)), socket(Duration::from_millis(1)));
        let show = show(&dmx, &osc, 1.0, [1.2, 0.3, 60.0]);
        let output = Output::start();
        let playback = Playback::new();
        let epoch = Instant::now();
        let clock = move || epoch.elapsed().as_secs_f64();
        let theirs = playback.clone();
        output.drive(move |wire| theirs.step(clock, wire));
        // GO, as the console does it, and then nothing more from this
        // thread but listening: the console is stuck.
        let mut console = Engine::new();
        let went = clock();
        console.go(&show, went);
        playback.publish(&mut console, &show, false);
        let (mut packets, mut triggers) = (Vec::new(), Vec::new());
        let mut buf = [0u8; 600];
        while clock() < went + 1.9 {
            if let Ok(n) = dmx.recv(&mut buf) {
                assert_eq!(n, 530);
                packets.push((clock() - went, buf[18], buf[19]));
            }
            triggers.extend(heard(&osc).into_iter().map(|address| (clock() - went, address)));
        }
        // The fade: on the wire at every interval, each packet further on
        // than the last, and where its time says it should be.
        let fade: Vec<(f64, u8)> = packets.iter().filter(|p| p.0 < 0.95).map(|p| (p.0, p.1)).collect();
        assert!(fade.len() >= 25, "{} packets in the fade's 0.95 s", fade.len());
        let steps: Vec<u8> = fade.windows(2).map(|w| w[1].1 - w[0].1).collect();
        // 0.25 s of the fade is 64 levels; an interval's worth is 6 or 7.
        assert!(steps.iter().all(|s| *s <= 64), "a jump in the fade: {steps:?}");
        assert!(steps.iter().filter(|s| (1..=13).contains(*s)).count() * 10 >= steps.len() * 8, "not moving at every interval: {steps:?}");
        assert!(fade.iter().all(|(t, level)| (*level as f64 / 255.0 - t).abs() < 0.15), "{fade:?}");
        // The follows: cue 2 at 1.2 s and cue 3 0.3 s after it, with their
        // OSC, and the levels they snap to.
        assert_eq!(triggers.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(), ["/cue/2", "/cue/3"], "{triggers:?}");
        assert!((triggers[0].0 - 1.2).abs() < 0.15 && (triggers[1].0 - 1.5).abs() < 0.15, "{triggers:?}");
        assert!(packets.iter().any(|p| (p.1, p.2) == (255, 128)), "cue 2's look was sent");
        assert_eq!(packets.last().map(|p| (p.1, p.2)), Some((255, 255)), "cue 3's look is on the wire");
        drop(output);
        // Back, the console is told.
        assert!(playback.publish(&mut console, &show, false).moved);
        assert_eq!(console.active(), Some(CueNumber::whole(3)));
    }

    #[test]
    fn nothing_starts_by_itself_while_the_console_is_moving_playback() {
        let (dmx, osc) = (socket(Duration::from_millis(20)), socket(Duration::from_millis(20)));
        let show = show(&dmx, &osc, 0.0, [1.0, 1.0, 1.0]);
        let output = Output::manual();
        let playback = Playback::new();
        let mut console = Engine::new();
        console.go(&show, 0.0);
        playback.publish(&mut console, &show, false);
        // The console starts on something of its own just as the follow is
        // due: the follow waits, and the levels are still sent.
        playback.publish(&mut console, &show, true);
        playback.step(|| 1.0, &output);
        assert_eq!(output.frame().universes[&1][..2], [255, 0]);
        // It was BACK, which cancels the follow: it never goes.
        console.back(&show, 1.0);
        assert!(!playback.publish(&mut console, &show, false).moved);
        playback.step(|| 3.0, &output);
        assert!(!playback.publish(&mut console, &show, false).moved);
        assert_eq!((console.active(), output.frame().universes[&1][..2].to_vec()), (None, vec![0, 0]));
        // A follow that went before the console's GO is taken in first, so
        // GO plays the cue after it and not the same one again.
        console.go(&show, 10.0);
        playback.publish(&mut console, &show, false);
        playback.step(|| 11.0, &output);
        assert!(playback.publish(&mut console, &show, true).moved);
        assert_eq!(console.go(&show, 11.1), Some(CueNumber::whole(3)));
        playback.publish(&mut console, &show, false);
        playback.step(|| 11.2, &output);
        assert_eq!(output.frame().universes[&1][..2], [255, 255]);
    }

    #[test]
    fn an_effect_in_a_cue_gone_to_without_the_console_runs_and_the_console_follows_it() {
        use crate::show::{Effect, Preset, Started};
        let (dmx, osc) = (socket(Duration::from_millis(20)), socket(Duration::from_millis(20)));
        // Cue 2, which cue 1 goes on to by itself, pulses dimmer 2 (at 50%).
        let mut show = show(&dmx, &osc, 0.0, [1.0, 60.0, 60.0]);
        show.cues[1].effects = vec![Started { effect: Effect { rate: 1.0, size: 0.5, ..Effect::new(Preset::Pulse, vec![2]) }, only: Vec::new() }];
        let output = Output::manual();
        let playback = Playback::new();
        let mut console = Engine::new();
        console.go(&show, 0.0);
        playback.publish(&mut console, &show, false);
        // The follow goes at the step, and the pulse runs from when it did:
        // at its top a quarter of a second on, at its bottom half a second
        // after that, with nothing from the console.
        let level = |t: f64| {
            playback.step(|| t, &output);
            output.frame().universes[&1][1]
        };
        assert_eq!((level(0.5), level(1.0), level(1.25), level(1.75)), (0, 128, 255, 0));
        // The console takes where playback has got to, the effect's start
        // with it: its own engine shows what is going out.
        assert!(playback.publish(&mut console, &show, false).moved);
        assert_eq!(console.universes(&show, 2.25)[&1][1], 255);
        assert_eq!(level(2.25), 255);
        // BACK from the console, as the remote's goes: the pulse goes out
        // with it.
        console.back(&show, 3.0);
        playback.publish(&mut console, &show, false);
        assert_eq!(level(5.25), 0);
    }

    #[test]
    fn a_cue_the_console_goes_to_sends_its_osc_without_the_console_waiting_for_a_name() {
        let (dmx, osc) = (socket(Duration::from_millis(20)), socket(Duration::from_millis(20)));
        let mut show = show(&dmx, &osc, 0.0, [60.0, 60.0, 60.0]);
        show.output.osc_host = "slow-to-answer".into();
        let output = Output::start();
        // A name server that takes its time, and then knows nothing.
        output.look_names_up_with(|_| {
            std::thread::sleep(Duration::from_millis(400));
            None
        });
        let playback = Playback::new();
        let mut console = Engine::new();
        let n = console.go(&show, 0.0).unwrap();
        playback.publish(&mut console, &show, true);
        let asked = Instant::now();
        playback.trigger(n, &output);
        assert!(asked.elapsed() < Duration::from_millis(100), "the console waited {:?} for the look-up", asked.elapsed());
        output.sent();
        let news = playback.publish(&mut console, &show, false);
        assert_eq!(news.notices, [Some(("Cue 1: OSC to slow-to-answer:".to_string() + &show.output.osc_port.to_string() + ": slow-to-answer not found", true))]);
    }

    #[test]
    fn the_remote_is_carried_out_without_the_console() {
        let (dmx, osc) = (socket(Duration::from_millis(20)), socket(Duration::from_millis(20)));
        let show = show(&dmx, &osc, 0.0, [60.0, 60.0, 60.0]);
        let output = Output::start();
        let playback = Playback::new();
        let mut console = Engine::new();
        playback.publish(&mut console, &show, false);
        let listener = crate::remote::Listener::start(0).unwrap();
        playback.listen(Some(listener.commands()));
        let remote = UdpSocket::bind("127.0.0.1:0").unwrap();
        for address in ["/airsplice/lighting/go", "/airsplice/lighting/go/9", "/airsplice/lighting/master"] {
            let args: &[_] = if address.ends_with("master") { &[airsplice_remote::osc::OscType::Float(0.5)] } else { &[] };
            remote.send_to(&osc_message(address, args), ("127.0.0.1", listener.port)).unwrap();
        }
        // Stepped as the DMX thread does, until all three have been heard.
        let until = Instant::now() + Duration::from_secs(5);
        while output.frame().universes.get(&1).is_none_or(|u| u[0] != 128) {
            assert!(Instant::now() < until, "the remote was not carried out");
            playback.step(|| 1.0, &output);
            std::thread::sleep(Duration::from_millis(5));
        }
        output.sent();
        assert_eq!(heard(&osc), ["/cue/1"], "GO sent the cue's OSC");
        let news = playback.publish(&mut console, &show, false);
        assert!(news.moved);
        assert_eq!(news.notices, [Some(("Cue 1 sent OSC /cue/1".into(), false)), Some(("OSC asked for cue 9, which is not in the show".into(), true))]);
        assert_eq!((console.active(), console.grand_master), (Some(CueNumber::whole(1)), 0.5));
    }
}
