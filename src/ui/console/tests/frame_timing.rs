//! Where a frame's time goes with a festival-sized show loaded while cues
//! run: the calls the console makes each tick, and its window drawn.
//! A timing, so ignored: `cargo test --release --locked frame_timing -- --ignored --nocapture`,
//! with `FESTIVAL_SHOW` the show file to load.

use std::time::Instant;

use super::*;

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// The mean and the worst of the times in `v`, in ms.
fn stats(v: &[f64]) -> String {
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    format!("mean {mean:8.3} ms  max {:8.3} ms", v.iter().copied().fold(0.0, f64::max))
}

#[gpui::test]
#[ignore = "a timing, needs a show file"]
fn frame_timing(cx: &mut gpui::TestAppContext) {
    let Ok(path) = std::env::var("FESTIVAL_SHOW") else { return };
    let show = Show::load(Path::new(&path)).unwrap();
    let (view, cx) = console(cx, None);
    println!("{} fixtures, {} cues, {} values per look", show.patch.len(), show.cues.len(), show.home().len());
    let numbers: Vec<CueNumber> = show.cues.iter().map(|c| c.number).collect();
    view.update(cx, |c, cx| {
        c.load_show(show, cx);
        cx.notify();
    });
    cx.run_until_parked();
    let mut t = 100.0;
    let revision = view.read_with(cx, |c, cx| c.desk.read(cx).show.revision());
    for start in [5, 220, numbers.len() - 12] {
        println!("-- from cue {}", numbers[start]);
        let (mut go, mut tick, mut push, mut keep, mut render, mut draw, mut look, mut source, mut rgb) = (vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
        view.update(cx, |c, cx| {
            c.desk.as_mut(cx).fake_now = Some(t);
            c.go_to(numbers[start], cx);
        });
        for i in 1..=8 {
            t += 0.4;
            view.update(cx, |c, cx| {
                c.desk.as_mut(cx).fake_now = Some(t);
                let s = Instant::now();
                c.go_next(cx);
                go.push(ms(s));
            });
            for _ in 0..4 {
                t += 0.1;
                view.update(cx, |c, cx| {
                    c.desk.as_mut(cx).fake_now = Some(t);
                    let s = Instant::now();
                    c.tick(cx);
                    tick.push(ms(s));
                    let s = Instant::now();
                    c.desk.as_mut(cx).push_frame();
                    push.push(ms(s));
                    let s = Instant::now();
                    let _ = c.desk.read(cx).engine.render(&c.desk.read(cx).show, t);
                    render.push(ms(s));
                    let s = Instant::now();
                    c.keep_stage(false, cx);
                    keep.push(ms(s));
                    // What each tile asks for, for the first 60 channels.
                    let s = Instant::now();
                    let _ = c.desk.read(cx).look();
                    look.push(ms(s));
                    let s = Instant::now();
                    for f in c.desk.read(cx).show.patch.iter().take(60) {
                        for p in c.desk.read(cx).show.params(f) {
                            let _ = c.desk.read(cx).source((f.channel, p.param));
                        }
                    }
                    source.push(ms(s));
                    let s = Instant::now();
                    for f in c.desk.read(cx).show.patch.iter().take(60) {
                        let _ = c.desk.read(cx).shown_rgb_of(f.channel);
                    }
                    rgb.push(ms(s));
                    cx.notify();
                });
                let s = Instant::now();
                cx.update(|window, cx| {
                    let _ = window.draw(cx);
                });
                draw.push(ms(s));
            }
            let _ = i;
        }
        println!("go_next (fire, push_frame)       {}", stats(&go));
        // A test's console has no DMX thread, so its tick does that thread's step too.
        println!("tick (with the DMX thread's step) {}", stats(&tick));
        println!("push_frame                       {}", stats(&push));
        println!("  engine.render                  {}", stats(&render));
        println!("keep_stage(false)                {}", stats(&keep));
        println!("window drawn (layout and paint)   {}", stats(&draw));
        println!("tiles: look() once               {}", stats(&look));
        println!("tiles: source() for 60 channels  {}", stats(&source));
        println!("tiles: shown_rgb_of x60          {}", stats(&rgb));
    }
    // Nothing that runs each tick or frame takes the show to change it.
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.revision()), revision, "a tick or a frame stamped the show");
    // The same window with no cue list to draw, to tell the cue rows from the tiles.
    let mut bare = view.read_with(cx, |c, cx| (*c.desk.read(cx).show).clone());
    bare.cues.clear();
    view.update(cx, |c, cx| {
        c.load_show(bare, cx);
        cx.notify();
    });
    let mut draw = vec![];
    for _ in 0..6 {
        let s = Instant::now();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        draw.push(ms(s));
    }
    println!("window drawn, no cue list        {}", stats(&draw));
}
