//! Streaming to a bridge's entertainment area: every light in it sent its
//! state 50 times a second, in one message, on a thread of its own.
//!
//! The bridge passes on to its lights 25 times a second and gives up on a
//! stream it has not heard from for 10 seconds, so the messages keep going
//! when nothing changes; a lost one is made good by the next.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use airsplice_fixture::hue::{Color, FULL, State};

use super::dtls::Session;
use super::{Area, Shared};

const FRAME: Duration = Duration::from_millis(20);
/// How long an area's id is.
pub const ID: usize = 36;
/// The white of a light that has been given no color.
const WHITE: Color = Color::Mirek(370);

/// A bridge's key for streaming, from the hex it is given in.
pub fn key(hex: &str) -> Option<Vec<u8>> {
    let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
    (hex.len() == 32).then(|| hex.as_bytes().chunks(2).map(byte).collect()).flatten()
}

/// A stream to an entertainment area. Dropped, it ends.
pub struct Stream {
    pub area: String,
    /// The lights it carries, which are not to be sent any other way.
    pub lights: BTreeSet<String>,
    up: Arc<AtomicBool>,
    failed: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Stream {
    /// Connect to `to` as `who`, whose `key` the bridge knows, and send
    /// `area`'s lights what `shared` wants of them.
    pub fn start(to: SocketAddr, who: String, key: Vec<u8>, area: Area, shared: Arc<Mutex<Shared>>) -> Stream {
        let (up, failed, stop) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
        let (id, lights) = (area.id.clone(), area.channels.iter().map(|(_, l)| l.clone()).collect());
        let (u, f, st) = (up.clone(), failed.clone(), stop.clone());
        let thread = std::thread::Builder::new().name("hue stream".into()).spawn(move || {
            let ended = run(to, &who, &key, &area, &shared, &st, &u);
            u.store(false, Ordering::Relaxed);
            *f.lock().unwrap() = ended.err();
        });
        if let Err(e) = &thread {
            *failed.lock().unwrap() = Some(e.to_string());
        }
        Stream { area: id, lights, up, failed, stop, thread: thread.ok() }
    }

    /// Whether the bridge has taken the stream.
    pub fn is_up(&self) -> bool {
        self.up.load(Ordering::Relaxed)
    }

    /// Why it ended, if it has.
    pub fn failed(&self) -> Option<String> {
        self.failed.lock().unwrap().clone()
    }
}

impl Drop for Stream {
    /// Waits for it to end, a frame at most, so that the bridge has been
    /// told before it is asked for anything else.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(to: SocketAddr, who: &str, key: &[u8], area: &Area, shared: &Mutex<Shared>, stop: &AtomicBool, up: &AtomicBool) -> Result<(), String> {
    let mut session = Session::connect(to, who.as_bytes(), key, stop)?;
    up.store(true, Ordering::Relaxed);
    let mut colors = HashMap::new();
    let mut count = 0u8;
    let mut next = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if session.hung_up() {
            return Err("it ended the stream".into());
        }
        let want = shared.lock().unwrap().want.clone();
        match session.send(&message(area, count, &want, &mut colors)) {
            // Too much waiting to go: the next will do.
            Err(e) if e.kind() != std::io::ErrorKind::WouldBlock => return Err(format!("the stream ended: {e}")),
            _ => {}
        }
        count = count.wrapping_add(1);
        next = (next + FRAME).max(Instant::now());
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    Ok(())
}

/// The message that puts the area's lights in the states wanted of them. A
/// light that is not wanted anything of is left as it is. `colors` keeps
/// each light's last color, for when it is dark and has none.
pub fn message(area: &Area, count: u8, want: &BTreeMap<String, State>, colors: &mut HashMap<String, (u16, u16)>) -> Vec<u8> {
    let mut m = b"HueStream".to_vec();
    // Version 2.0; which message this is; colors as x, y and brightness.
    m.extend([2, 0, count, 0, 0, 1, 0]);
    m.extend(area.id.as_bytes());
    for (channel, light) in &area.channels {
        let Some(state) = want.get(light) else { continue };
        if let Some(color) = state.color {
            colors.insert(light.clone(), color.xy());
        }
        let (x, y) = colors.get(light).copied().unwrap_or_else(|| WHITE.xy());
        m.push(*channel);
        for part in [x as f64 / 1e4, y as f64 / 1e4, state.brightness as f64 / FULL as f64] {
            m.extend(((part * 65535.0).round() as u16).to_be_bytes());
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_carries_each_wanted_lights_color_and_brightness() {
        let area = Area { id: "0".repeat(ID), name: "Stage".into(), channels: vec![(0, "a".into()), (1, "strip".into()), (2, "strip".into()), (3, "unpatched".into())] };
        let mut colors = HashMap::new();
        let want = [("a".to_string(), State { brightness: FULL, color: Some(Color::Xy(5000, 2500)) }), ("strip".to_string(), State { brightness: 127, color: None })].into();
        let m = message(&area, 7, &want, &mut colors);
        assert_eq!(&m[..16], b"HueStream\x02\x00\x07\x00\x00\x01\x00");
        assert_eq!(&m[16..52], area.id.as_bytes());
        let (wx, wy) = WHITE.xy();
        let white = [(wx as f64 / 1e4 * 65535.0).round() as u16, (wy as f64 / 1e4 * 65535.0).round() as u16, 0x8000];
        let channel = |n: u8, v: [u16; 3]| [vec![n], v.iter().flat_map(|v| v.to_be_bytes()).collect()].concat();
        assert_eq!(m[52..], [channel(0, [0x8000, 0x4000, 0xffff]), channel(1, white), channel(2, white)].concat(), "every part of a strip, and not the light left alone");
        // Dark, a light keeps the color it had, so it does not turn on the
        // way down.
        let m = message(&area, 8, &[("a".to_string(), State::default())].into(), &mut colors);
        assert_eq!(m[52..], channel(0, [0x8000, 0x4000, 0]));
    }

    #[test]
    fn a_streaming_key_is_sixteen_bytes_in_hex() {
        assert_eq!(key("000102030405060708090a0b0c0d0eFF"), Some(vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 255]));
        assert_eq!((key(""), key("00"), key("zz0102030405060708090a0b0c0d0eff")), (None, None, None));
    }
}
