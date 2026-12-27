//! Remote control over OSC: playback from the network.

use std::net::UdpSocket;

use super::*;
use airsplice_remote::osc::{OscType as OscArg, message as osc_message};

/// Send `address` to the console's listener and tick until `done`.
fn send(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, address: &str, args: &[OscArg], done: impl Fn(&Console, &gpui::App) -> bool) {
    let port = view.read_with(cx, |c, _| c.remote.port()).expect("listening");
    UdpSocket::bind("127.0.0.1:0").unwrap().send_to(&osc_message(address, args), ("127.0.0.1", port)).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update(cx, |c, cx| c.tick(cx));
        if view.read_with(cx, |c, cx| done(c, cx)) {
            return;
        }
        assert!(std::time::Instant::now() < until, "{address} was not carried out");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[gpui::test]
fn osc_runs_playback_once_it_is_switched_on(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    assert_eq!(view.read_with(cx, |c, _| (c.remote.settings.osc, c.remote.port())), (false, None), "nothing listens until asked to");
    view.update(cx, |c, cx| {
        // Any free port.
        c.remote.settings.osc_port = 0;
        c.set_remote_osc(true, cx);
    });
    let active = |c: &Console, cx: &gpui::App| c.desk.read(cx).engine.active();
    send(&view, cx, "/airsplice/lighting/go", &[], |c, cx| active(c, cx) == Some(CueNumber::whole(1)));
    // A button: its press is GO, its release nothing.
    send(&view, cx, "/airsplice/lighting/go", &[OscArg::Int(1)], |c, cx| active(c, cx) == Some(CueNumber::whole(2)));
    send(&view, cx, "/airsplice/lighting/go", &[OscArg::Int(0)], |_, _| true);
    send(&view, cx, "/airsplice/lighting/back", &[], |c, cx| active(c, cx) == Some(CueNumber::whole(1)));
    send(&view, cx, "/airsplice/lighting/go/3", &[], |c, cx| active(c, cx) == Some(CueNumber::whole(3)));
    send(&view, cx, "/airsplice/lighting/go/99", &[], |c, cx| c.desk.read(cx).notice.as_ref().is_some_and(|n| n.1 && n.0.contains("cue 99")));
    assert_eq!(view.read_with(cx, |c, cx| active(c, cx)), Some(CueNumber::whole(3)), "a cue that is not there changes nothing");
    send(&view, cx, "/airsplice/lighting/master", &[OscArg::Float(0.5)], |c, cx| c.desk.read(cx).engine.grand_master == 0.5);
    send(&view, cx, "/airsplice/lighting/blackout", &[OscArg::Int(1)], |c, cx| c.desk.read(cx).engine.blackout);
    send(&view, cx, "/airsplice/lighting/blackout", &[], |c, cx| !c.desk.read(cx).engine.blackout);
    send(&view, cx, "/airsplice/lighting/release", &[], |c, cx| active(c, cx).is_none());

    // Off, the port is let go.
    view.update(cx, |c, cx| c.set_remote_osc(false, cx));
    assert_eq!(view.read_with(cx, |c, _| c.remote.port()), None);
}

#[gpui::test]
fn a_port_in_use_is_said_and_another_can_be_typed(cx: &mut gpui::TestAppContext) {
    let taken = UdpSocket::bind("0.0.0.0:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let (view, cx) = console(cx, None);
    let dirty = view.read_with(cx, |c, _| c.doc.dirty);
    view.update(cx, |c, cx| {
        c.remote.settings.osc_port = port;
        c.set_remote_osc(true, cx);
    });
    let problem = view.read_with(cx, |c, _| c.remote.problem.clone()).unwrap();
    assert!(problem.contains("in use"), "{problem}");
    drop(taken);
    view.update(cx, |c, cx| c.set_remote_port(port, cx));
    assert_eq!(view.read_with(cx, |c, _| (c.remote.problem.clone(), c.remote.port())), (None, Some(port)));
    // The show is not what changed.
    assert_eq!(view.read_with(cx, |c, _| c.doc.dirty), dirty);
}
