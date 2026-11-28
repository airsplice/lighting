//! The bytes on the wire: Art-Net and sACN DMX packets, OSC messages and
//! MIDI Show Control, each built to its spec.

/// Art-Net's UDP port.
pub const ARTNET_PORT: u16 = 6454;
/// sACN's UDP port.
pub const SACN_PORT: u16 = 5568;

/// An ArtDmx packet: 512 levels for a 15-bit port-address.
pub fn artnet(universe: u16, sequence: u8, slots: &[u8; 512]) -> Vec<u8> {
    let mut p = b"Art-Net\0".to_vec();
    // OpDmx (low byte first), protocol version 14, sequence, physical port.
    p.extend([0x00, 0x50, 0, 14, sequence, 0]);
    // The port-address: SubUni, then Net.
    p.extend([(universe & 0xff) as u8, (universe >> 8) as u8 & 0x7f]);
    p.extend(512u16.to_be_bytes());
    p.extend(slots);
    p
}

/// This console's sACN component id.
pub const CID: [u8; 16] = *b"airsplice-light!";
/// sACN's default priority.
pub const SACN_PRIORITY: u8 = 100;

/// An E1.31 data packet. `terminated` tells receivers this source has
/// stopped, so they let go of it at once rather than after a timeout.
pub fn sacn(universe: u16, sequence: u8, slots: &[u8; 512], terminated: bool) -> Vec<u8> {
    let mut p = Vec::with_capacity(638);
    // Root layer.
    p.extend([0x00, 0x10, 0x00, 0x00]);
    p.extend(b"ASC-E1.17\0\0\0");
    p.extend([0, 0]); // flags and length, filled in below
    p.extend(4u32.to_be_bytes());
    p.extend(CID);
    // Framing layer.
    p.extend([0, 0]);
    p.extend(2u32.to_be_bytes());
    let mut name = [0u8; 64];
    name[..18].copy_from_slice(b"airsplice-lighting");
    p.extend(name);
    p.push(SACN_PRIORITY);
    p.extend([0, 0]); // synchronization address: none
    p.push(sequence);
    p.push(if terminated { 0x40 } else { 0 });
    p.extend(universe.to_be_bytes());
    // DMP layer: set property, levels from address 0.
    p.extend([0, 0]);
    p.extend([0x02, 0xa1, 0, 0, 0, 1]);
    p.extend(513u16.to_be_bytes());
    p.push(0); // start code
    p.extend(slots);
    // Each layer's flags (0x7) and length, from its own start.
    let len = p.len();
    for at in [16, 38, 115] {
        p[at..at + 2].copy_from_slice(&(0x7000 | (len - at) as u16).to_be_bytes());
    }
    p
}

/// The multicast group sACN receivers join for a universe.
pub fn sacn_group(universe: u16) -> std::net::Ipv4Addr {
    let [hi, lo] = universe.to_be_bytes();
    std::net::Ipv4Addr::new(239, 255, hi, lo)
}

// ---- OSC --------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum OscArg {
    Int(i32),
    Float(f32),
    Str(String),
}

fn osc_string(out: &mut Vec<u8>, s: &str) {
    out.extend(s.as_bytes());
    out.push(0);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

pub fn osc_message(address: &str, args: &[OscArg]) -> Vec<u8> {
    let mut out = Vec::new();
    osc_string(&mut out, address);
    let tags: String = std::iter::once(',')
        .chain(args.iter().map(|a| match a {
            OscArg::Int(_) => 'i',
            OscArg::Float(_) => 'f',
            OscArg::Str(_) => 's',
        }))
        .collect();
    osc_string(&mut out, &tags);
    for a in args {
        match a {
            OscArg::Int(i) => out.extend(i.to_be_bytes()),
            OscArg::Float(f) => out.extend(f.to_be_bytes()),
            OscArg::Str(s) => osc_string(&mut out, s),
        }
    }
    out
}

/// A cue's OSC text as messages: `/address arg arg`, several separated by
/// `;`. Whole numbers are sent as ints, other numbers as floats, the rest
/// as strings (in double quotes when they hold spaces).
pub fn parse_osc(text: &str) -> Result<Vec<(String, Vec<OscArg>)>, String> {
    let mut out = Vec::new();
    for part in text.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let mut words = Vec::new();
        let mut chars = part.chars().peekable();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
            } else if c == '"' {
                chars.next();
                let word: String = chars.by_ref().take_while(|c| *c != '"').collect();
                words.push((word, true));
            } else {
                let mut word = String::new();
                while let Some(&c) = chars.peek().filter(|c| !c.is_whitespace()) {
                    word.push(c);
                    chars.next();
                }
                words.push((word, false));
            }
        }
        let Some(((address, _), args)) = words.split_first() else { continue };
        if !address.starts_with('/') || address.contains(['#', '*', '?', ',', '[', ']', '{', '}']) {
            return Err(format!("an OSC address starts with / ({address})"));
        }
        let args = args
            .iter()
            .map(|(w, quoted)| {
                if *quoted {
                    OscArg::Str(w.clone())
                } else if let Ok(i) = w.parse() {
                    OscArg::Int(i)
                } else if let Ok(f) = w.parse::<f32>() {
                    OscArg::Float(f)
                } else {
                    OscArg::Str(w.clone())
                }
            })
            .collect();
        out.push((address.clone(), args));
    }
    Ok(out)
}

// ---- MIDI Show Control ------------------------------------------------------

/// The commands a cue can send.
pub const MSC_COMMANDS: &str = "GO, STOP, RESUME, LOAD, ALL_OFF, RESET, GO_OFF, FIRE";

/// A cue's MSC text as a SysEx message: a command and, for most, a cue
/// number and optionally a cue list (`GO 3`, `GO 3 1`, `ALL_OFF`,
/// `FIRE 12` for a macro).
pub fn parse_msc(text: &str, device: u8, format: u8) -> Result<Vec<u8>, String> {
    let upper = text.trim().to_uppercase();
    let mut words: Vec<&str> = upper.split_whitespace().collect();
    // "ALL OFF" and "GO OFF" as two words.
    if words.len() >= 2 && words[1] == "OFF" && matches!(words[0], "ALL" | "GO") {
        words.splice(0..2, [if words[0] == "ALL" { "ALL_OFF" } else { "GO_OFF" }]);
    }
    let Some((command, rest)) = words.split_first() else { return Err("no command".into()) };
    let number = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit() || b == b'.') && w.bytes().filter(|b| *b == b'.').count() <= 1;
    if let Some(bad) = rest.iter().find(|w| !number(w)) {
        return Err(format!("a cue number, not {bad}"));
    }
    let code = match *command {
        "GO" => 0x01,
        "STOP" => 0x02,
        "RESUME" => 0x03,
        "LOAD" => 0x05,
        "FIRE" => 0x07,
        "ALL_OFF" => 0x08,
        "RESET" => 0x0a,
        "GO_OFF" => 0x0b,
        _ => return Err(format!("not an MSC command: {command} (use {MSC_COMMANDS})")),
    };
    let data: Vec<u8> = match code {
        0x07 => {
            let [m] = rest else { return Err("FIRE takes a macro number, 0 to 127".into()) };
            match m.parse::<u8>() {
                Ok(m) if m <= 127 => vec![m],
                _ => return Err("FIRE takes a macro number, 0 to 127".into()),
            }
        }
        0x08 | 0x0a => {
            if !rest.is_empty() {
                return Err(format!("{command} takes no cue number"));
            }
            Vec::new()
        }
        _ => {
            if code == 0x05 && rest.is_empty() {
                return Err("LOAD takes a cue number".into());
            }
            if rest.len() > 2 {
                return Err("a cue number and a cue list at most".into());
            }
            rest.join("\0").into_bytes()
        }
    };
    let mut m = vec![0xf0, 0x7f, device, 0x02, format, code];
    m.extend(data);
    m.push(0xf7);
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artnet_and_sacn_packets_are_laid_out_to_spec() {
        let mut slots = [0u8; 512];
        slots[..3].copy_from_slice(&[1, 2, 3]);
        let a = artnet(0x0123, 7, &slots);
        assert_eq!(a.len(), 530);
        assert_eq!(&a[..12], b"Art-Net\0\x00\x50\x00\x0e");
        assert_eq!((a[12], a[14], a[15], &a[16..18], &a[18..21]), (7, 0x23, 0x01, &[2, 0][..], &[1, 2, 3][..]));
        let s = sacn(7, 9, &slots, false);
        assert_eq!(s.len(), 638);
        // The lengths the standard asks for, from each layer's start.
        assert_eq!((&s[16..18], &s[38..40], &s[115..117]), (&[0x72, 0x6e][..], &[0x72, 0x58][..], &[0x72, 0x0b][..]));
        assert_eq!((s[108], s[111], s[112], &s[113..115], s[125], &s[126..129]), (100, 9, 0, &[0, 7][..], 0, &[1, 2, 3][..]));
        assert_eq!(sacn(7, 9, &slots, true)[112], 0x40, "stream terminated");
        assert_eq!(sacn_group(0x0102).octets(), [239, 255, 1, 2]);
    }

    #[test]
    fn osc_text_becomes_messages() {
        assert_eq!(parse_osc("/airsplice/clip/2"), Ok(vec![("/airsplice/clip/2".into(), vec![])]));
        assert_eq!(
            parse_osc(r#" /a 1 0.5 word "two words"; /b "#),
            Ok(vec![
                ("/a".into(), vec![OscArg::Int(1), OscArg::Float(0.5), OscArg::Str("word".into()), OscArg::Str("two words".into())]),
                ("/b".into(), vec![]),
            ])
        );
        assert_eq!(parse_osc(""), Ok(vec![]));
        assert!(parse_osc("clip 2").is_err());
        let m = osc_message("/ab", &[OscArg::Int(2), OscArg::Str("x".into())]);
        assert_eq!(m, b"/ab\0,is\0\0\0\0\x02x\0\0\0");
    }

    #[test]
    fn msc_text_becomes_sysex() {
        assert_eq!(parse_msc("GO 3", 1, 0x01), Ok(vec![0xf0, 0x7f, 1, 2, 1, 1, b'3', 0xf7]));
        assert_eq!(parse_msc("go 3.5 2", 127, 0x7f), Ok([&[0xf0, 0x7f, 127, 2, 0x7f, 1][..], b"3.5\x002", &[0xf7]].concat()));
        assert_eq!(parse_msc("GO", 1, 1), Ok(vec![0xf0, 0x7f, 1, 2, 1, 1, 0xf7]));
        assert_eq!(parse_msc("all off", 1, 1), Ok(vec![0xf0, 0x7f, 1, 2, 1, 8, 0xf7]));
        assert_eq!(parse_msc("FIRE 12", 1, 1), Ok(vec![0xf0, 0x7f, 1, 2, 1, 7, 12, 0xf7]));
        for bad in ["", "SPIN 3", "GO three", "LOAD", "ALL_OFF 2", "FIRE 200", "GO 1 2 3", "GO 1..2"] {
            assert!(parse_msc(bad, 1, 1).is_err(), "{bad:?}");
        }
    }
}
