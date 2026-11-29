//! MIDI output to a port chosen by name, for fixtures and controllers that
//! take MIDI: CoreMIDI on macOS, the ALSA sequencer on Linux, WinMM on
//! Windows, as the player's MIDI input. Short messages only (note on/off,
//! CC, program change, pitch bend and the like), never SysEx.
//!
//! Outputs with the same name are told apart as "Name", "Name (2)" and so
//! on, in the order the OS lists them.

/// The name the player shows other MIDI software.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const CLIENT_NAME: &str = super::midi::PORT_NAME;

/// The MIDI outputs (destinations) the OS has, by name, sorted.
pub fn outputs() -> Vec<String> {
    let mut names = unique(imp::outputs().into_iter().map(|(name, _)| name).collect());
    names.sort();
    names
}

/// A connection to one MIDI output. Dropping it disconnects.
pub struct MidiOut(imp::MidiOut);

impl MidiOut {
    /// Connect to the output called `name`.
    pub fn open(name: &str) -> Result<Self, String> {
        let found = imp::outputs();
        let names = unique(found.iter().map(|(name, _)| name.clone()).collect());
        let Some(index) = names.iter().position(|n| n == name) else {
            return Err(format!("No MIDI output called \u{201c}{name}\u{201d}"));
        };
        let (_, output) = found.into_iter().nth(index).ok_or("MIDI outputs changed while opening")?;
        imp::MidiOut::open(name, output).map(Self)
    }

    /// Send one short message (1 to 3 bytes: note on/off, CC, program change, pitch bend).
    pub fn send(&mut self, message: &[u8]) -> Result<(), String> {
        check(message)?;
        self.0.send(message)
    }
}

/// Names made unique: a repeat gets " (2)", " (3)" and so on.
fn unique(names: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(names.len());
    for (i, name) in names.iter().enumerate() {
        let before = names[..i].iter().filter(|n| *n == name).count();
        out.push(if before == 0 { name.clone() } else { format!("{name} ({})", before + 1) });
    }
    out
}

/// The length a short message with this status byte has, if it is one.
fn length(status: u8) -> Option<usize> {
    match status {
        0x80..=0xBF | 0xE0..=0xEF | 0xF2 => Some(3),
        0xC0..=0xDF | 0xF1 | 0xF3 => Some(2),
        0xF6 | 0xF8..=0xFF => Some(1),
        _ => None,
    }
}

/// A whole short message: a status byte, then as many data bytes as it takes.
fn check(message: &[u8]) -> Result<(), String> {
    let Some(&status) = message.first() else { return Err("Empty MIDI message".into()) };
    match length(status) {
        Some(n) if n == message.len() && message[1..].iter().all(|b| *b < 0x80) => Ok(()),
        Some(n) => Err(format!("MIDI message {message:02X?} should be {n} bytes: a status byte, then data bytes below 0x80")),
        None => Err(format!("MIDI message {message:02X?} is not a short message")),
    }
}

/// A short message as `midiOutShortMsg` takes it: the status byte lowest.
#[cfg(any(target_os = "windows", test))]
fn pack(message: &[u8]) -> u32 {
    message.iter().enumerate().fold(0, |packed, (i, b)| packed | (u32::from(*b) << (8 * i)))
}

#[cfg(target_os = "macos")]
mod imp {
    use coremidi::{Client, Destination, Destinations, OutputPort, PacketBuffer};

    use super::CLIENT_NAME;

    fn name(destination: &Destination) -> String {
        // A virtual destination may have no display name of its own.
        destination.display_name().or_else(|| destination.name()).unwrap_or_else(|| "MIDI output".into())
    }

    pub fn outputs() -> Vec<(String, Destination)> {
        Destinations.into_iter().map(|d| (name(&d), d)).collect()
    }

    // Send without help: CoreMIDI's client, port and endpoint refs are
    // plain ids (u32), and CoreMIDI may be called from any thread.
    pub struct MidiOut {
        port: OutputPort,
        destination: Destination,
        // Last: the port goes before its client.
        _client: Client,
    }

    impl MidiOut {
        pub fn open(_: &str, destination: Destination) -> Result<Self, String> {
            let client = Client::new(CLIENT_NAME).map_err(|s| format!("CoreMIDI error {s}"))?;
            let port = client.output_port("Fixtures").map_err(|s| format!("CoreMIDI error {s}"))?;
            Ok(Self { port, destination, _client: client })
        }

        pub fn send(&mut self, message: &[u8]) -> Result<(), String> {
            // Timestamp 0: now.
            let packets = PacketBuffer::new(0, message);
            self.port.send(&self.destination, &packets).map_err(|s| format!("CoreMIDI error {s}"))
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::ffi::CString;

    use alsa::Direction;
    use alsa::seq::{Addr, ClientIter, MidiEvent, PortCap, PortIter, PortSubscribe, PortType, Seq};

    use super::CLIENT_NAME;

    fn error(e: alsa::Error) -> String {
        format!("ALSA sequencer: {e}")
    }

    /// A sequencer client of ours, named as the player.
    fn client() -> Result<Seq, String> {
        let seq = Seq::open(None, Some(Direction::Playback), true).map_err(error)?;
        let name = CString::new(CLIENT_NAME).unwrap_or_default();
        seq.set_client_name(&name).map_err(error)?;
        Ok(seq)
    }

    /// The port's name, after its client's when that is not already in it:
    /// "UM-ONE MIDI 1", "FLUID Synth (812): Synth input port (812:0)".
    fn name(client: &str, port: &str) -> String {
        if client.is_empty() || port.starts_with(client) { port.to_string() } else { format!("{client}: {port}") }
    }

    pub fn outputs() -> Vec<(String, Addr)> {
        let Ok(seq) = client() else { return Vec::new() };
        let Ok(me) = seq.client_id() else { return Vec::new() };
        let mut found = Vec::new();
        for client in ClientIter::new(&seq) {
            // Not the system's ports (timer, announcements), not the
            // player's own (its MIDI Show Control input); Midi Through stays.
            let id = client.get_client();
            let client_name = client.get_name().unwrap_or("");
            if id == 0 || id == me || client_name == CLIENT_NAME {
                continue;
            }
            for port in PortIter::new(&seq, id) {
                let caps = port.get_capability();
                if caps.contains(PortCap::WRITE | PortCap::SUBS_WRITE) && !caps.contains(PortCap::NO_EXPORT) {
                    found.push((name(client_name, port.get_name().unwrap_or("MIDI output")), port.addr()));
                }
            }
        }
        found
    }

    pub struct MidiOut {
        seq: Seq,
        /// Our port, connected to the output.
        port: i32,
        to: Addr,
        encoder: MidiEvent,
    }

    // The encoder is a heap buffer of ALSA's with no tie to a thread, used
    // only through `&mut self`; `Seq` is Send already.
    unsafe impl Send for MidiOut {}

    impl MidiOut {
        pub fn open(name: &str, to: Addr) -> Result<Self, String> {
            let seq = client()?;
            let me = seq.client_id().map_err(error)?;
            let port_name = CString::new("Fixtures").unwrap_or_default();
            let port = seq
                .create_simple_port(&port_name, PortCap::READ | PortCap::SUBS_READ, PortType::MIDI_GENERIC | PortType::APPLICATION)
                .map_err(error)?;
            let subscribe = PortSubscribe::empty().and_then(|s| {
                s.set_sender(Addr { client: me, port });
                s.set_dest(to);
                seq.subscribe_port(&s)
            });
            subscribe.map_err(|e| format!("MIDI output {name}: {}", error(e)))?;
            let encoder = MidiEvent::new(16).map_err(error)?;
            Ok(Self { seq, port, to, encoder })
        }

        pub fn send(&mut self, message: &[u8]) -> Result<(), String> {
            // Each message whole and on its own: no running status.
            self.encoder.reset_encode();
            let (_, event) = self.encoder.encode(message).map_err(error)?;
            let Some(mut event) = event else { return Err(format!("MIDI message {message:02X?} is incomplete")) };
            event.set_source(self.port);
            event.set_subs();
            event.set_direct();
            self.seq.event_output_direct(&mut event).map_err(error)?;
            Ok(())
        }
    }

    impl Drop for MidiOut {
        fn drop(&mut self) {
            if let Ok(me) = self.seq.client_id() {
                let _ = self.seq.unsubscribe_port(Addr { client: me, port: self.port }, self.to);
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use windows_sys::Win32::Media::Audio::{
        CALLBACK_NULL, HMIDIOUT, MIDIOUTCAPSW, midiOutClose, midiOutGetDevCapsW, midiOutGetErrorTextW, midiOutGetNumDevs, midiOutOpen,
        midiOutReset, midiOutShortMsg,
    };
    use windows_sys::Win32::Media::MMSYSERR_NOERROR;

    use super::pack;

    fn name(index: u32) -> Option<String> {
        let mut caps = MIDIOUTCAPSW::default();
        if unsafe { midiOutGetDevCapsW(index as usize, &mut caps, size_of::<MIDIOUTCAPSW>() as u32) } != MMSYSERR_NOERROR {
            return None;
        }
        let name = caps.szPname;
        let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        Some(String::from_utf16_lossy(&name[..len]))
    }

    fn error(code: u32) -> String {
        let mut text = [0u16; 256];
        if unsafe { midiOutGetErrorTextW(code, text.as_mut_ptr(), text.len() as u32) } == MMSYSERR_NOERROR {
            let len = text.iter().position(|c| *c == 0).unwrap_or(text.len());
            format!("WinMM: {}", String::from_utf16_lossy(&text[..len]))
        } else {
            format!("WinMM error {code}")
        }
    }

    pub fn outputs() -> Vec<(String, u32)> {
        (0..unsafe { midiOutGetNumDevs() }).filter_map(|i| Some((name(i)?, i))).collect()
    }

    pub struct MidiOut {
        handle: HMIDIOUT,
    }

    // HMIDIOUT is a pointer in windows-sys, but WinMM handles are not tied
    // to the thread that opened them, and this one is used only through
    // `&mut self`.
    unsafe impl Send for MidiOut {}

    impl MidiOut {
        pub fn open(name: &str, index: u32) -> Result<Self, String> {
            let mut handle: HMIDIOUT = std::ptr::null_mut();
            match unsafe { midiOutOpen(&mut handle, index, 0, 0, CALLBACK_NULL) } {
                MMSYSERR_NOERROR => Ok(Self { handle }),
                code => Err(format!("MIDI output {name}: {}", error(code))),
            }
        }

        pub fn send(&mut self, message: &[u8]) -> Result<(), String> {
            match unsafe { midiOutShortMsg(self.handle, pack(message)) } {
                MMSYSERR_NOERROR => Ok(()),
                code => Err(error(code)),
            }
        }
    }

    impl Drop for MidiOut {
        fn drop(&mut self) {
            unsafe {
                // Notes left on are turned off.
                midiOutReset(self.handle);
                midiOutClose(self.handle);
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod imp {
    pub fn outputs() -> Vec<(String, ())> {
        Vec::new()
    }

    pub struct MidiOut;

    impl MidiOut {
        pub fn open(_: &str, _: ()) -> Result<Self, String> {
            Err("MIDI is not supported on this system".into())
        }

        pub fn send(&mut self, _: &[u8]) -> Result<(), String> {
            Err("MIDI is not supported on this system".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_out_is_send() {
        fn send<T: Send>() {}
        send::<MidiOut>();
    }

    #[test]
    fn packs_status_byte_lowest() {
        assert_eq!(pack(&[0x90, 60, 127]), 0x007F_3C90);
        assert_eq!(pack(&[0xB0, 7, 100]), 0x0064_07B0);
        assert_eq!(pack(&[0xC3, 5]), 0x0000_05C3);
        assert_eq!(pack(&[0xE0, 0x00, 0x40]), 0x0040_00E0);
        assert_eq!(pack(&[0xF8]), 0x0000_00F8);
    }

    #[test]
    fn checks_short_messages() {
        assert!(check(&[0x90, 60, 127]).is_ok());
        assert!(check(&[0xC0, 5]).is_ok());
        assert!(check(&[0xF8]).is_ok());
        assert!(check(&[]).is_err());
        assert!(check(&[0x90, 60]).is_err());
        assert!(check(&[0xC0, 5, 6]).is_err());
        assert!(check(&[0x90, 0x80, 1]).is_err());
        assert!(check(&[60, 127]).is_err());
        assert!(check(&[0xF0, 0x7E, 0xF7]).is_err());
    }

    #[test]
    fn repeated_names_are_numbered() {
        let names = ["A", "B", "A", "A"].map(String::from).to_vec();
        assert_eq!(unique(names), ["A", "B", "A (2)", "A (3)"]);
    }

    /// A unique output name for a test.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn test_name() -> String {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        format!("AirSplice test {}-{nanos}", std::process::id())
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        use std::time::{Duration, Instant};
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut pause = Duration::from_millis(1);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(50));
        }
    }

    #[test]
    fn unknown_output_is_an_error() {
        #[cfg(target_os = "linux")]
        if !std::path::Path::new("/dev/snd/seq").exists() {
            eprintln!("No ALSA sequencer (/dev/snd/seq): skipped");
            return;
        }
        let Err(e) = MidiOut::open("No such MIDI output, surely") else { panic!("opened an output that is not there") };
        assert!(e.contains("No such MIDI output, surely"), "{e}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sends_to_a_virtual_destination() {
        use std::sync::{Arc, Mutex};

        use coremidi::{Client, PacketList};

        let name = test_name();
        let got = Arc::new(Mutex::new(Vec::<u8>::new()));
        let client = Client::new("AirSplice test").expect("CoreMIDI client");
        let sink = got.clone();
        let _destination = client
            .virtual_destination(&name, move |packets: &PacketList| {
                for packet in packets.iter() {
                    sink.lock().unwrap().extend_from_slice(packet.data());
                }
            })
            .expect("virtual destination");

        wait_for("the destination to be listed", || outputs().contains(&name));
        let mut out = MidiOut::open(&name).expect("open");
        out.send(&[0xB0, 7, 100]).expect("send CC");
        out.send(&[0x90, 60, 127]).expect("send note on");
        wait_for("six bytes", || got.lock().unwrap().len() >= 6);
        assert_eq!(*got.lock().unwrap(), [0xB0, 7, 100, 0x90, 60, 127]);
        assert!(out.send(&[0x90, 60]).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sends_to_a_sequencer_port() {
        use std::ffi::CString;

        use alsa::Direction;
        use alsa::seq::{MidiEvent, PortCap, PortType, Seq};

        if !std::path::Path::new("/dev/snd/seq").exists() {
            eprintln!("No ALSA sequencer (/dev/snd/seq): skipped");
            return;
        }
        assert!(outputs().iter().all(|n| !n.starts_with(CLIENT_NAME)));

        let name = test_name();
        let seq = Seq::open(None, Some(Direction::Capture), true).expect("sequencer");
        seq.set_client_name(&CString::new(name.clone()).unwrap()).unwrap();
        seq.create_simple_port(&CString::new("In").unwrap(), PortCap::WRITE | PortCap::SUBS_WRITE, PortType::MIDI_GENERIC | PortType::APPLICATION)
            .unwrap();
        let listed = format!("{name}: In");
        wait_for("the port to be listed", || outputs().contains(&listed));

        let mut out = MidiOut::open(&listed).expect("open");
        out.send(&[0xB0, 7, 100]).expect("send CC");
        out.send(&[0x90, 60, 127]).expect("send note on");

        let decoder = MidiEvent::new(16).unwrap();
        decoder.enable_running_status(false);
        let mut got = Vec::new();
        wait_for("six bytes", || {
            let mut input = seq.input();
            while let Ok(mut event) = input.event_input() {
                let mut buf = [0u8; 16];
                if let Ok(n) = decoder.decode(&mut buf, &mut event) {
                    got.extend_from_slice(&buf[..n]);
                }
            }
            got.len() >= 6
        });
        assert_eq!(got, [0xB0, 7, 100, 0x90, 60, 127]);
    }
}
