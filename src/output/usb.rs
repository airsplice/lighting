//! USB DMX interfaces, each on its own thread sending the latest levels
//! as fast as the interface takes them.
//!
//! - The Enttec DMX USB Pro protocol (the Pro, and the many interfaces that
//!   copy it): the interface makes the DMX signal; the
//!   computer sends it each frame in a message.
//! - Open DMX (a plain FTDI chip): the computer makes the signal itself,
//!   a break, a mark, then the start code and slots at 250 kbaud with two
//!   stop bits. The break is timed by the OS, so a busy computer can make
//!   some fixtures flicker; that is the nature of these cables.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::serial::Serial;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pro,
    OpenDmx,
}

/// The Pro protocol's "send DMX" message (label 6): the start code and
/// all 512 slots.
pub fn pro_message(slots: &[u8]) -> Vec<u8> {
    let mut data = [0u8; 513];
    let n = slots.len().min(512);
    data[1..1 + n].copy_from_slice(&slots[..n]);
    let mut m = Vec::with_capacity(518);
    m.push(0x7e);
    m.push(6);
    m.extend_from_slice(&(data.len() as u16).to_le_bytes());
    m.extend_from_slice(&data);
    m.push(0xe7);
    m
}

/// How long a port waits after failing before trying again (the interface
/// unplugged, or another app holding it).
const RETRY: Duration = Duration::from_secs(2);

/// An interface on a serial port, sending what it was last given.
pub struct Interface {
    slots: Arc<Mutex<Vec<u8>>>,
    /// Why it is not sending, while it is not.
    problem: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Interface {
    pub fn start(kind: Kind, path: &str) -> Self {
        let slots = Arc::new(Mutex::new(vec![0u8; 512]));
        let problem = Arc::new(Mutex::new(Some("Connecting".to_string())));
        let stop = Arc::new(AtomicBool::new(false));
        let (s, p, st, path) = (slots.clone(), problem.clone(), stop.clone(), path.to_string());
        let thread = std::thread::Builder::new()
            .name(format!("dmx {path}"))
            .spawn(move || run(kind, &path, &s, &p, &st))
            .ok();
        Self { slots, problem, stop, thread }
    }

    pub fn set(&self, slots: &[u8]) {
        let mut s = self.slots.lock().unwrap();
        s.clear();
        s.extend_from_slice(&slots[..slots.len().min(512)]);
        s.resize(512, 0);
    }

    pub fn problem(&self) -> Option<String> {
        self.problem.lock().unwrap().clone()
    }
}

/// How long dropping an interface waits for its thread to let go of the
/// port. A write to a serial port on unix has no timeout, so a cable that
/// stops taking bytes (flow control, a hub that hung) can block the thread
/// for good; the thread is then left behind rather than waited for, so
/// quitting is never held up by it. The process ending ends it.
const STOP_WAIT: Duration = Duration::from_secs(1);

impl Drop for Interface {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let Some(t) = self.thread.take() else { return };
        let until = Instant::now() + STOP_WAIT;
        while !t.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        if t.is_finished() {
            let _ = t.join();
        } else {
            log::warn!("the USB interface's thread is stuck in a write: leaving it");
        }
    }
}

fn run(kind: Kind, path: &str, slots: &Mutex<Vec<u8>>, problem: &Mutex<Option<String>>, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        let opened = match kind {
            // The Pro's own rate is fixed; the serial speed is not used.
            Kind::Pro => Serial::open(path, 57_600, false),
            Kind::OpenDmx => Serial::open(path, 250_000, true),
        };
        let mut port = match opened {
            Ok(p) => p,
            Err(e) => {
                *problem.lock().unwrap() = Some(e.to_string());
                wait(stop, RETRY);
                continue;
            }
        };
        *problem.lock().unwrap() = None;
        let result = match kind {
            Kind::Pro => send_pro(&mut port, slots, stop),
            Kind::OpenDmx => send_open(&mut port, slots, stop),
        };
        if let Err(e) = result {
            *problem.lock().unwrap() = Some(e.to_string());
            drop(port);
            wait(stop, RETRY);
        }
    }
}

/// Sleep up to `d`, waking early to stop.
fn wait(stop: &AtomicBool, d: Duration) {
    let end = Instant::now() + d;
    while !stop.load(Ordering::Relaxed) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// About 40 frames a second, as desks send.
const FRAME: Duration = Duration::from_millis(25);

fn send_pro(port: &mut Serial, slots: &Mutex<Vec<u8>>, stop: &AtomicBool) -> std::io::Result<()> {
    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        let m = pro_message(&slots.lock().unwrap());
        port.write_all(&m)?;
        if let Some(rest) = FRAME.checked_sub(started.elapsed()) {
            std::thread::sleep(rest);
        }
    }
    Ok(())
}

fn send_open(port: &mut Serial, slots: &Mutex<Vec<u8>>, stop: &AtomicBool) -> std::io::Result<()> {
    let mut frame = [0u8; 513];
    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        frame[1..].copy_from_slice(&slots.lock().unwrap()[..512]);
        // Break (at least 88 us) and mark after break (at least 8 us); the
        // OS makes both longer, which DMX allows.
        port.set_break(true)?;
        std::thread::sleep(Duration::from_micros(110));
        port.set_break(false)?;
        std::thread::sleep(Duration::from_micros(16));
        port.write_all(&frame)?;
        port.drain()?;
        // A frame takes 23 ms on the wire; at most 40 a second.
        if let Some(rest) = FRAME.checked_sub(started.elapsed()) {
            std::thread::sleep(rest);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pro_message() {
        let m = pro_message(&[255, 128]);
        assert_eq!(&m[..4], &[0x7e, 6, 0x01, 0x02], "label 6, 513 bytes");
        assert_eq!(&m[4..7], &[0, 255, 128], "start code, then the slots");
        assert_eq!((m.len(), m[517]), (518, 0xe7));
    }

    /// A pseudo-terminal nobody reads from, with its buffer already full,
    /// so that whatever writes to it blocks.
    #[cfg(unix)]
    #[test]
    fn dropping_an_interface_stuck_in_a_write_does_not_hang() {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        let (mut master, mut slave) = (-1, -1);
        let mut name = [0 as libc::c_char; 128];
        let r = unsafe { libc::openpty(&mut master, &mut slave, name.as_mut_ptr(), std::ptr::null_mut(), std::ptr::null_mut()) };
        assert_eq!(r, 0);
        let (_master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        let path = unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) }.to_str().unwrap().to_string();
        unsafe { libc::fcntl(slave.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
        let interface = Interface::start(Kind::Pro, &path);
        // Opening a port flushes it, so fill the buffer once it is open.
        std::thread::sleep(Duration::from_millis(400));
        let junk = [0u8; 1024];
        while unsafe { libc::write(slave.as_raw_fd(), junk.as_ptr().cast(), junk.len()) } > 0 {}
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(interface.problem(), None, "it is open and sending");
        let (done, rx) = std::sync::mpsc::channel();
        let dropper = std::thread::spawn(move || {
            let began = Instant::now();
            drop(interface);
            let _ = done.send(began.elapsed());
        });
        let took = rx.recv_timeout(Duration::from_secs(10)).expect("dropping the interface hung");
        assert!(took >= STOP_WAIT, "the thread was stuck in a write, so the drop waited for it: {took:?}");
        assert!(took < Duration::from_secs(5), "and then gave up: {took:?}");
        let _ = dropper.join();
    }
}
