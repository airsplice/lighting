//! Fixtures from the Open Fixture Library (open-fixture-library.org, MIT
//! licensed): its JSON format turned into ours.
//!
//! OFL's format may change without notice (its documentation says so), so
//! fixtures are converted when the library is bundled, not read live. A
//! mode becomes a DMX mode with one control per coarse channel; fine
//! channels join their coarse one. Pixel fixtures' template channels are
//! expanded for every pixel and pixel group; a channel that switches
//! meaning with another (`switchChannels`) takes its default meaning.
//! Each capability becomes a named range.
//!
//! See github.com/OpenLightingProject/open-fixture-library, docs/
//! fixture-format.md and schemas/.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

use serde_json::{Map, Value};

use super::{Attribute, Control, FixtureType, Mode, Protocol, Range};

/// A whole OFL bundle (`open-fixture-library.org/download.ofl`, a zip of
/// `manufacturers.json` and `<manufacturer>/<fixture>.json`): every
/// fixture that converts, sorted by key, and what did not, why.
pub fn convert_bundle(zip: &[u8]) -> Result<(Vec<FixtureType>, Vec<String>), String> {
    let files = super::unzip::read(zip)?;
    let manufacturers: Map<String, Value> = files
        .iter()
        .find(|(name, _)| name.trim_start_matches("./") == "manufacturers.json")
        .ok_or("no manufacturers.json in the bundle")
        .and_then(|(_, b)| serde_json::from_slice(b).map_err(|_| "manufacturers.json is not JSON"))?;
    let mut types = Vec::new();
    let mut skipped = Vec::new();
    for (name, bytes) in &files {
        let name = name.trim_start_matches("./");
        let Some((man, file)) = name.split_once('/') else { continue };
        let Some(fixture) = file.strip_suffix(".json") else { continue };
        let man_name = manufacturers.get(man).and_then(|m| m.get("name")).and_then(Value::as_str).unwrap_or(man);
        let text = String::from_utf8_lossy(bytes);
        match convert(man, man_name, fixture, &text) {
            Ok((t, dropped)) => {
                skipped.extend(dropped.into_iter().map(|d| format!("{man}/{fixture}: {d}")));
                types.push(t);
            }
            Err(e) => skipped.push(format!("{man}/{fixture}: {e}")),
        }
    }
    types.sort_by(|a, b| a.key.cmp(&b.key));
    skipped.sort();
    Ok((types, skipped))
}

/// One OFL fixture file, and the modes it had that could not be used, why.
pub fn convert(manufacturer_key: &str, manufacturer: &str, fixture_key: &str, json: &str) -> Result<(FixtureType, Vec<String>), String> {
    let d: Value = serde_json::from_str(json).map_err(|e| format!("not JSON: {e}"))?;
    if d.get("redirectTo").is_some() {
        return Err("a redirect to another fixture".into());
    }
    let model = d.get("name").and_then(Value::as_str).ok_or("no name")?.to_string();
    let channels = Channels::new(&d);
    let mut modes = Vec::new();
    let mut dropped = Vec::new();
    for m in d.get("modes").and_then(Value::as_array).ok_or("no modes")? {
        let name = m.get("name").and_then(Value::as_str).unwrap_or("Mode").to_string();
        match channels.mode(&d, m) {
            Ok(controls) => {
                let mode = Mode { name: name.clone(), protocol: Protocol::Dmx, controls };
                match mode.problem() {
                    None => modes.push(mode),
                    Some(p) => dropped.push(p),
                }
            }
            Err(e) => dropped.push(format!("{name}: {e}")),
        }
    }
    if modes.is_empty() {
        return Err(dropped.first().cloned().unwrap_or_else(|| "no usable modes".into()));
    }
    // Mode names are unique in OFL; numbered here in case.
    let mut seen: HashMap<String, usize> = HashMap::new();
    for m in &mut modes {
        let n = seen.entry(m.name.clone()).or_default();
        *n += 1;
        if *n > 1 {
            m.name = format!("{} {n}", m.name);
        }
    }
    Ok((FixtureType { key: format!("ofl/{manufacturer_key}/{fixture_key}"), manufacturer: manufacturer.into(), model, modes }, dropped))
}

/// A fixture's channels by key: its own, and its template channels for
/// every pixel and pixel group.
struct Channels<'a> {
    defs: HashMap<String, Def<'a>>,
    /// Fine channel key: (coarse key, 1 for the first fine, 2 for the next).
    fine: HashMap<String, (String, usize)>,
    /// Channels that stand for another depending on a third: the default.
    switching: HashMap<String, String>,
    pixels: Pixels,
}

struct Def<'a> {
    name: String,
    json: &'a Value,
    /// The pixel or group key a template channel was made for.
    sub: Option<String>,
    /// Fine channels it has.
    fines: usize,
}

/// A matrix's pixel keys with their positions, and its group keys.
#[derive(Default)]
struct Pixels {
    keys: Vec<(String, (usize, usize, usize))>,
    groups: Vec<String>,
}

impl<'a> Channels<'a> {
    fn new(d: &'a Value) -> Self {
        let pixels = Pixels::new(d.get("matrix"));
        let mut defs = HashMap::new();
        let mut fine = HashMap::new();
        let mut add = |key: String, json: &'a Value, sub: Option<&str>| {
            let swap = |s: &str| sub.map_or(s.to_string(), |k| s.replace("$pixelKey", k));
            let aliases: Vec<String> = json.get("fineChannelAliases").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(swap).collect();
            for (i, a) in aliases.iter().enumerate() {
                fine.insert(a.clone(), (key.clone(), i + 1));
            }
            let name = json.get("name").and_then(Value::as_str).map(swap).unwrap_or_else(|| key.clone());
            defs.insert(key, Def { name, json, sub: sub.map(String::from), fines: aliases.len() });
        };
        if let Some(own) = d.get("availableChannels").and_then(Value::as_object) {
            for (k, v) in own {
                add(k.clone(), v, None);
            }
        }
        if let Some(templates) = d.get("templateChannels").and_then(Value::as_object) {
            let subs: Vec<&str> = pixels.keys.iter().map(|(k, _)| k.as_str()).chain(pixels.groups.iter().map(String::as_str)).collect();
            for (k, v) in templates {
                for s in &subs {
                    add(k.replace("$pixelKey", s), v, Some(s));
                }
            }
        }
        // A switching channel's default: what its first capability says.
        let mut switching = HashMap::new();
        for def in defs.values() {
            for cap in capabilities(def.json) {
                if let Some(sw) = cap.get("switchChannels").and_then(Value::as_object) {
                    for (alias, target) in sw {
                        if let Some(t) = target.as_str() {
                            let swap = |s: &str| def.sub.as_deref().map_or(s.to_string(), |k| s.replace("$pixelKey", k));
                            switching.entry(swap(alias)).or_insert_with(|| swap(t));
                        }
                    }
                }
            }
        }
        Self { defs, fine, switching, pixels }
    }

    /// A mode's controls.
    fn mode(&self, d: &Value, m: &Value) -> Result<Vec<Control>, String> {
        let mut keys: Vec<Option<String>> = Vec::new();
        for entry in m.get("channels").and_then(Value::as_array).ok_or("no channels")? {
            match entry {
                Value::Null => keys.push(None),
                Value::String(k) => keys.push(Some(k.clone())),
                Value::Object(ins) if ins.get("insert").and_then(Value::as_str) == Some("matrixChannels") => {
                    let repeat = self.pixels.repeat(ins.get("repeatFor").ok_or("a matrix insert without repeatFor")?)?;
                    // A null template is an unused channel.
                    let templates: Vec<Option<&str>> = ins.get("templateChannels").and_then(Value::as_array).into_iter().flatten().map(Value::as_str).collect();
                    let per_pixel = ins.get("channelOrder").and_then(Value::as_str) != Some("perChannel");
                    let key = |t: &Option<&str>, p: &str| t.map(|t| t.replace("$pixelKey", p));
                    if per_pixel {
                        for p in &repeat {
                            keys.extend(templates.iter().map(|t| key(t, p)));
                        }
                    } else {
                        for t in &templates {
                            keys.extend(repeat.iter().map(|p| key(t, p)));
                        }
                    }
                }
                _ => return Err("a channel entry this does not read".into()),
            }
        }
        // Coarse channel key: its control's channels by position.
        let mut slots: BTreeMap<String, (usize, Vec<Option<u16>>)> = BTreeMap::new();
        let mut order = 0;
        for (i, key) in keys.iter().enumerate() {
            let Some(key) = key else { continue };
            let offset = (i + 1) as u16;
            let key = self.switching.get(key).unwrap_or(key);
            let (coarse, pos) = match self.fine.get(key) {
                Some((c, n)) => (c.clone(), *n),
                None => (key.clone(), 0),
            };
            let def = self.defs.get(&coarse).ok_or_else(|| format!("no channel {coarse}"))?;
            let e = slots.entry(coarse).or_insert_with(|| {
                order += 1;
                (order, vec![None; def.fines + 1])
            });
            if pos < e.1.len() {
                e.1[pos] = Some(offset);
            }
        }
        let mut controls: Vec<(usize, Control)> = Vec::new();
        for (key, (order, chans)) in slots {
            // The coarse channel and the fine ones the mode has, in order;
            // a fine without its coarse one is dropped.
            let channels: Vec<u16> = chans.iter().map_while(|c| *c).collect();
            if channels.is_empty() {
                continue;
            }
            let def = &self.defs[&key];
            controls.push((order, control(d, &def.name, def.json, channels, def.fines)));
        }
        controls.sort_by_key(|(o, _)| *o);
        let mut controls: Vec<Control> = controls.into_iter().map(|(_, c)| c).collect();
        // Names unique in the mode (a switching channel's name can repeat
        // its target's).
        let mut seen: HashMap<String, usize> = HashMap::new();
        for c in &mut controls {
            let n = seen.entry(c.name.clone()).or_default();
            *n += 1;
            if *n > 1 {
                c.name = format!("{} {n}", c.name);
            }
        }
        Ok(controls)
    }
}

impl Pixels {
    fn new(matrix: Option<&Value>) -> Self {
        let Some(m) = matrix else { return Self::default() };
        let mut keys = Vec::new();
        if let Some(z_layers) = m.get("pixelKeys").and_then(Value::as_array) {
            for (z, ys) in z_layers.iter().enumerate() {
                for (y, xs) in ys.as_array().into_iter().flatten().enumerate() {
                    for (x, k) in xs.as_array().into_iter().flatten().enumerate() {
                        if let Some(k) = k.as_str() {
                            keys.push((k.to_string(), (x, y, z)));
                        }
                    }
                }
            }
        } else if let Some(count) = m.get("pixelCount").and_then(Value::as_array) {
            let n: Vec<usize> = (0..3).map(|i| count.get(i).and_then(Value::as_u64).unwrap_or(1) as usize).collect();
            let dims = n.iter().filter(|c| **c > 1).count();
            for z in 0..n[2] {
                for y in 0..n[1] {
                    for x in 0..n[0] {
                        let key = match dims {
                            0 | 1 => (x + y + z + 1).to_string(),
                            2 => {
                                let pos: Vec<usize> = [(x, n[0]), (y, n[1]), (z, n[2])].iter().filter(|(_, c)| *c > 1).map(|(p, _)| p + 1).collect();
                                format!("({}, {})", pos[0], pos[1])
                            }
                            _ => format!("({}, {}, {})", x + 1, y + 1, z + 1),
                        };
                        keys.push((key, (x, y, z)));
                    }
                }
            }
        }
        let groups = m.get("pixelGroups").and_then(Value::as_object).map(|g| g.keys().cloned().collect()).unwrap_or_default();
        Self { keys, groups }
    }

    /// The pixel or group keys a matrix insert repeats for.
    fn repeat(&self, how: &Value) -> Result<Vec<String>, String> {
        if let Some(list) = how.as_array() {
            return Ok(list.iter().filter_map(Value::as_str).map(String::from).collect());
        }
        let how = how.as_str().ok_or("repeatFor is neither a list nor a name")?;
        if how == "eachPixelGroup" {
            return Ok(self.groups.clone());
        }
        if how == "eachPixelABC" {
            let mut keys: Vec<String> = self.keys.iter().map(|(k, _)| k.clone()).collect();
            keys.sort_by(|a, b| natural(a, b));
            return Ok(keys);
        }
        // eachPixelXYZ and its orders: the first axis changes fastest.
        let axes = how.strip_prefix("eachPixel").filter(|a| a.len() == 3).ok_or_else(|| format!("repeatFor {how}"))?;
        let axis = |c: char| match c {
            'X' => Some(0),
            'Y' => Some(1),
            'Z' => Some(2),
            _ => None,
        };
        let order: Vec<usize> = axes.chars().map(axis).collect::<Option<_>>().ok_or_else(|| format!("repeatFor {how}"))?;
        let mut keys = self.keys.clone();
        keys.sort_by_key(|(_, (x, y, z))| {
            let p = [*x, *y, *z];
            (p[order[2]], p[order[1]], p[order[0]])
        });
        Ok(keys.into_iter().map(|(k, _)| k).collect())
    }
}

/// Text with runs of digits compared as numbers: "2" before "10".
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        it.next();
                    }
                    s.trim_start_matches('0').to_string()
                };
                let (na, nb) = (take(&mut a), take(&mut b));
                match na.len().cmp(&nb.len()).then(na.cmp(&nb)) {
                    Ordering::Equal => {}
                    o => return o,
                }
            }
            (Some(x), Some(y)) => {
                match x.cmp(&y) {
                    Ordering::Equal => {}
                    o => return o,
                }
                a.next();
                b.next();
            }
        }
    }
}

fn capabilities(ch: &Value) -> Vec<&Value> {
    match (ch.get("capabilities").and_then(Value::as_array), ch.get("capability")) {
        (Some(list), _) => list.iter().collect(),
        (None, Some(one)) => vec![one],
        _ => Vec::new(),
    }
}

/// A channel as a control on `channels` (coarse first).
fn control(d: &Value, name: &str, ch: &Value, channels: Vec<u16>, fines: usize) -> Control {
    let caps = capabilities(ch);
    let used = channels.len();
    // Values in the file are at the channel's own resolution (8 bit
    // unless it says, or it has fine channels: then its finest), scaled
    // here to the channels the mode uses.
    let written = match ch.get("dmxValueResolution").and_then(Value::as_str) {
        Some("8bit") => 1,
        Some("16bit") => 2,
        Some("24bit") => 3,
        _ => fines + 1,
    };
    let scale = |v: u64, high: bool| -> u32 {
        let v = v as i64;
        let shift = 8 * (used as i64 - written as i64);
        let s = if shift >= 0 { (v << shift) | if high { (1 << shift) - 1 } else { 0 } } else { v >> -shift };
        s.clamp(0, (1i64 << (8 * used)) - 1) as u32
    };
    let mut c = Control::dmx(name, attribute(d, name, &caps), channels);
    let steps = c.steps();
    c.default = match ch.get("defaultValue") {
        Some(Value::Number(n)) => scale(n.as_u64().unwrap_or(0), false),
        Some(Value::String(p)) => p.trim_end_matches('%').trim().parse::<f64>().map_or(0, |pc| ((pc / 100.0).clamp(0.0, 1.0) * steps as f64).round() as u32),
        _ => 0,
    };
    if caps.len() > 1 {
        c.ranges = caps
            .iter()
            .filter_map(|cap| {
                let r = cap.get("dmxRange")?.as_array()?;
                let (from, to) = (r.first()?.as_u64()?, r.get(1)?.as_u64()?);
                Some(Range { from: scale(from, false), to: scale(to, true).max(scale(from, false)), label: describe(d, name, cap) })
            })
            .collect();
    }
    c
}

/// What a channel does, from its first capability that does something.
fn attribute(d: &Value, name: &str, caps: &[&Value]) -> Attribute {
    fn kind<'v>(c: &&'v Value) -> &'v str {
        c.get("type").and_then(Value::as_str).unwrap_or("")
    }
    // The kind of capability that covers most of the channel, leaving out
    // those that do nothing.
    let span = |c: &&Value| -> u64 {
        let r = c.get("dmxRange").and_then(Value::as_array);
        r.and_then(|r| Some(r.get(1)?.as_u64()? + 1 - r.first()?.as_u64()?)).unwrap_or(1)
    };
    let mut cover: Vec<(&str, u64, usize)> = Vec::new();
    for (i, c) in caps.iter().enumerate() {
        match cover.iter_mut().find(|(k, _, _)| *k == kind(c)) {
            Some(e) => e.1 += span(c),
            None => cover.push((kind(c), span(c), i)),
        }
    }
    let best = cover.iter().filter(|(k, _, _)| !matches!(*k, "NoFunction" | "Generic" | "Maintenance")).max_by_key(|(_, n, i)| (*n, std::cmp::Reverse(*i)));
    let main = best.map(|(_, _, i)| &caps[*i]).or(caps.first());
    let Some(cap) = main else { return Attribute::Other };
    let wheel_kind = || {
        let wheel = cap.get("wheel").and_then(Value::as_str).unwrap_or(name);
        let slots = d.get("wheels").and_then(|w| w.get(wheel)).and_then(|w| w.get("slots")).and_then(Value::as_array);
        let types: Vec<&str> = slots.into_iter().flatten().filter_map(|s| s.get("type").and_then(Value::as_str)).collect();
        if types.contains(&"Color") {
            "color"
        } else if types.iter().any(|t| t.starts_with("Gobo") || t.starts_with("AnimationGobo")) {
            "gobo"
        } else if types.contains(&"Prism") {
            "prism"
        } else if name.to_lowercase().contains("colo") {
            "color"
        } else {
            "gobo"
        }
    };
    match kind(cap) {
        "Intensity" => Attribute::Intensity,
        "ColorIntensity" => match cap.get("color").and_then(Value::as_str).unwrap_or("") {
            "Red" => Attribute::Red,
            "Green" => Attribute::Green,
            "Blue" => Attribute::Blue,
            "Cyan" => Attribute::Cyan,
            "Magenta" => Attribute::Magenta,
            "Yellow" => Attribute::Yellow,
            "Amber" => Attribute::Amber,
            "Warm White" => Attribute::WarmWhite,
            "White" | "Cold White" => Attribute::White,
            "UV" | "Indigo" => Attribute::Uv,
            "Lime" => Attribute::Lime,
            _ => Attribute::Other,
        },
        "ColorPreset" => Attribute::ColorMacro,
        "ColorTemperature" => Attribute::ColorTemperature,
        "WheelSlot" | "WheelShake" => match wheel_kind() {
            "color" => Attribute::ColorWheel,
            "prism" => Attribute::Prism,
            _ => Attribute::Gobo,
        },
        "WheelRotation" | "WheelSlotRotation" => match wheel_kind() {
            "color" => Attribute::ColorWheel,
            "prism" => Attribute::PrismRotation,
            _ => Attribute::GoboRotation,
        },
        "ShutterStrobe" | "StrobeSpeed" | "StrobeDuration" => Attribute::Shutter,
        "Pan" | "PanContinuous" => Attribute::Pan,
        "Tilt" | "TiltContinuous" => Attribute::Tilt,
        "PanTiltSpeed" => Attribute::PanTiltSpeed,
        "Zoom" | "BeamAngle" => Attribute::Zoom,
        "Focus" => Attribute::Focus,
        "Iris" | "IrisEffect" => Attribute::Iris,
        "Prism" => Attribute::Prism,
        "PrismRotation" => Attribute::PrismRotation,
        "Frost" | "FrostEffect" => Attribute::Frost,
        "Effect" | "EffectParameter" | "EffectDuration" | "SoundSensitivity" => Attribute::Effect,
        "EffectSpeed" => Attribute::EffectSpeed,
        "Speed" | "Time" => Attribute::Speed,
        "Fog" | "FogOutput" | "FogType" => Attribute::Fog,
        "Maintenance" => Attribute::Maintenance,
        _ => Attribute::Other,
    }
}

/// A capability as a range's label: "Strobe slow to fast", "Red".
fn describe(d: &Value, channel: &str, cap: &Value) -> String {
    let s = |k: &str| cap.get(k).and_then(|v| v.as_str().map(String::from).or_else(|| v.as_f64().map(|n| n.to_string())));
    let span = |base: &str| -> Option<String> {
        match (s(&format!("{base}Start")), s(&format!("{base}End"))) {
            (Some(a), Some(b)) if a == b => Some(a),
            (Some(a), Some(b)) => Some(format!("{a} to {b}")),
            _ => s(base),
        }
    };
    let kind = cap.get("type").and_then(Value::as_str).unwrap_or("");
    let mut text = match kind {
        "NoFunction" => "No function".to_string(),
        "ShutterStrobe" => {
            let effect = s("shutterEffect").unwrap_or_default();
            words(&effect)
        }
        "ColorIntensity" => s("color").unwrap_or_else(|| "Colour".into()),
        "ColorPreset" => s("comment").unwrap_or_else(|| "Colour".into()),
        "WheelSlot" => {
            // The wheel is the channel's namesake unless it says.
            let wheel = cap.get("wheel").and_then(Value::as_str).unwrap_or(channel);
            let slot = s("slotNumber").and_then(|n| n.parse::<f64>().ok());
            // A slot by its name, else its kind and number ("Gobo 3");
            // between two (split colours, 1.5), both.
            let slot_name = |slots: &Vec<Value>, n: usize| -> String {
                let slot = slots.get(n.wrapping_sub(1));
                let named = slot.and_then(|s| s.get("name").and_then(Value::as_str).map(String::from));
                let kind = slot.and_then(|s| s.get("type").and_then(Value::as_str)).unwrap_or("Slot");
                named.unwrap_or_else(|| if kind == "Open" || kind == "Closed" { kind.into() } else { format!("{} {n}", words(kind)) })
            };
            match (slot, d.get("wheels").and_then(|w| w.get(wheel)?.get("slots")?.as_array())) {
                (Some(n), Some(slots)) if n.fract() == 0.0 => slot_name(slots, n as usize),
                (Some(n), Some(slots)) => format!("{} / {}", slot_name(slots, n.floor() as usize), slot_name(slots, n.ceil() as usize)),
                (Some(n), _) => format!("Slot {n}"),
                _ => match span("slotNumber") {
                    Some(r) => format!("Slots {r}"),
                    None => "Wheel slot".into(),
                },
            }
        }
        "Effect" => s("effectName").or_else(|| s("effectPreset").map(|p| words(&p))).unwrap_or_else(|| "Effect".into()),
        _ => words(kind),
    };
    for detail in ["speed", "angle", "brightness", "colorTemperature", "duration", "time", "distance", "openPercent", "parameter", "soundSensitivity", "frostIntensity", "fogOutput", "insertion", "shakeSpeed"] {
        if let Some(v) = span(detail) {
            text.push(' ');
            text.push_str(&v);
        }
    }
    // Its own comment, when the label is generic.
    if let Some(c) = s("comment")
        && kind != "ColorPreset"
        && !text.contains(&c)
    {
        text = if kind == "Generic" || kind == "Maintenance" { c } else { format!("{text} ({c})") };
    }
    text
}

/// "PanTiltSpeed" as "Pan tilt speed".
fn words(camel: &str) -> String {
    let mut out = String::new();
    for (i, c) in camel.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Address;

    const PAR: &str = r##"{
      "name": "Mega Par",
      "availableChannels": {
        "Dimmer": { "fineChannelAliases": ["Dimmer fine"], "defaultValue": 0, "capability": { "type": "Intensity" } },
        "Red": { "capability": { "type": "ColorIntensity", "color": "Red" } },
        "Strobe": { "defaultValue": "50%", "capabilities": [
          { "dmxRange": [0, 9], "type": "ShutterStrobe", "shutterEffect": "Open" },
          { "dmxRange": [10, 255], "type": "ShutterStrobe", "shutterEffect": "Strobe", "speedStart": "slow", "speedEnd": "fast" }
        ] },
        "Colours": { "capabilities": [
          { "dmxRange": [0, 127], "type": "WheelSlot", "slotNumber": 1 },
          { "dmxRange": [128, 255], "type": "WheelSlot", "slotNumber": 2 }
        ] }
      },
      "wheels": { "Colours": { "slots": [ { "type": "Open" }, { "type": "Color", "name": "Deep red" } ] } },
      "modes": [
        { "name": "4ch", "channels": ["Dimmer", "Red", "Strobe", "Colours"] },
        { "name": "6ch", "channels": ["Dimmer", "Dimmer fine", "Red", null, "Strobe", "Colours"] }
      ]
    }"##;

    #[test]
    fn channels_capabilities_and_fine_channels() {
        let (t, dropped) = convert("acme", "Acme", "mega-par", PAR).unwrap();
        assert!(dropped.is_empty());
        assert_eq!((t.key.as_str(), t.title().as_str()), ("ofl/acme/mega-par", "Acme Mega Par"));
        let four = t.mode("4ch").unwrap();
        assert_eq!(four.controls.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Dimmer", "Red", "Strobe", "Colours"]);
        assert_eq!(four.controls[0].address, Address::Dmx(vec![1]), "the fine channel is not in this mode");
        let strobe = &four.controls[2];
        assert_eq!((strobe.attribute, strobe.default), (Attribute::Shutter, 128));
        assert_eq!(strobe.ranges[1], Range { from: 10, to: 255, label: "Strobe slow to fast".into() });
        assert_eq!(four.controls[3].attribute, Attribute::ColorWheel);
        assert_eq!(four.controls[3].ranges[1].label, "Deep red");
        let six = t.mode("6ch").unwrap();
        assert_eq!(six.controls[0].address, Address::Dmx(vec![1, 2]));
        assert_eq!(six.controls[2].address, Address::Dmx(vec![5]), "after the unused channel");
        assert_eq!(six.footprint(), 6);
        // 16 bit: the 8-bit ranges and default widen.
        assert_eq!(six.controls[2].default, 128);
    }

    #[test]
    fn values_widen_to_the_channels_a_mode_uses() {
        let json = r#"{ "name": "Mover", "availableChannels": {
            "Pan": { "fineChannelAliases": ["Pan fine"], "defaultValue": 32768, "capabilities": [
              { "dmxRange": [0, 32767], "type": "Pan", "angleStart": "0deg", "angleEnd": "270deg" },
              { "dmxRange": [32768, 65535], "type": "Pan", "angleStart": "270deg", "angleEnd": "540deg" } ] } },
          "modes": [ { "name": "8bit", "channels": ["Pan"] }, { "name": "16bit", "channels": ["Pan", "Pan fine"] } ] }"#;
        let (t, _) = convert("m", "M", "mover", json).unwrap();
        let narrow = &t.mode("8bit").unwrap().controls[0];
        assert_eq!((narrow.default, narrow.ranges[0].to, narrow.ranges[1].from), (128, 127, 128), "16-bit values narrowed");
        let wide = &t.mode("16bit").unwrap().controls[0];
        assert_eq!((wide.default, wide.ranges[1].to), (32768, 65535));
        assert_eq!(wide.ranges[0].label, "Pan 0deg to 270deg");
    }

    #[test]
    fn pixel_channels_expand_per_pixel_and_group() {
        let json = r#"{ "name": "Bar",
          "matrix": { "pixelCount": [3, 1, 1], "pixelGroups": { "All": "all" } },
          "templateChannels": {
            "Red $pixelKey": { "capability": { "type": "ColorIntensity", "color": "Red" } },
            "Dimmer $pixelKey": { "capability": { "type": "Intensity" } } },
          "modes": [
            { "name": "Pixels", "channels": ["Dimmer All", { "insert": "matrixChannels", "repeatFor": "eachPixelXYZ", "channelOrder": "perPixel", "templateChannels": ["Red $pixelKey"] }] },
            { "name": "Per channel", "channels": [{ "insert": "matrixChannels", "repeatFor": ["3", "1"], "channelOrder": "perChannel", "templateChannels": ["Dimmer $pixelKey", "Red $pixelKey"] }] } ] }"#;
        let (t, _) = convert("b", "B", "bar", json).unwrap();
        let names = |m: &str| t.mode(m).unwrap().controls.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(names("Pixels"), ["Dimmer All", "Red 1", "Red 2", "Red 3"]);
        assert_eq!(names("Per channel"), ["Dimmer 3", "Dimmer 1", "Red 3", "Red 1"]);
        assert_eq!(t.mode("Per channel").unwrap().controls[2].address, Address::Dmx(vec![3]));
    }

    #[test]
    fn switching_channels_take_their_default_and_redirects_are_refused() {
        let json = r#"{ "name": "S", "availableChannels": {
            "Mode": { "capabilities": [
              { "dmxRange": [0, 127], "type": "Generic", "comment": "Speed", "switchChannels": { "Speed / Sound": "Speed" } },
              { "dmxRange": [128, 255], "type": "Generic", "comment": "Sound", "switchChannels": { "Speed / Sound": "Sound" } } ] },
            "Speed": { "capability": { "type": "Speed", "speedStart": "slow", "speedEnd": "fast" } },
            "Sound": { "capability": { "type": "SoundSensitivity" } } },
          "modes": [ { "name": "2ch", "channels": ["Mode", "Speed / Sound"] } ] }"#;
        let (t, _) = convert("s", "S", "s", json).unwrap();
        let c = &t.modes[0].controls[1];
        assert_eq!((c.name.as_str(), c.attribute, c.address.clone()), ("Speed", Attribute::Speed, Address::Dmx(vec![2])));
        assert!(convert("s", "S", "old", r#"{ "redirectTo": "s/s", "name": "Old" }"#).is_err());
    }

    #[test]
    fn pixel_keys_sort_naturally() {
        let mut v = vec!["10", "2", "A1", "1"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["1", "2", "10", "A1"]);
    }
}
