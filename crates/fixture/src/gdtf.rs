//! Fixtures from GDTF files (DIN SPEC 15800), the format manufacturers
//! publish: a zip whose `description.xml` lists the fixture's DMX modes.
//!
//! Each DMX channel with an offset becomes a control (virtual channels,
//! which have none, are left out). A channel on a geometry that the
//! fixture repeats through geometry references (each pixel of a bar) is
//! repeated for each reference, at its offset. Channel functions and their
//! channel sets become named ranges. Only a mode's first DMX break is
//! read; channels on other breaks (a second address) are reported.

use std::collections::{BTreeMap, HashMap};

use roxmltree::{Document, Node};

use super::{Attribute, Control, FixtureType, Mode, Protocol, Range};

/// A `.gdtf` file: its fixture type (keyed by `file_name`), and what of it
/// could not be used, why.
pub fn convert(file_name: &str, gdtf: &[u8]) -> Result<(FixtureType, Vec<String>), String> {
    let files = super::unzip::read(gdtf)?;
    let (_, xml) = files.iter().find(|(n, _)| n.eq_ignore_ascii_case("description.xml")).ok_or("not a GDTF file: no description.xml in it")?;
    let text = std::str::from_utf8(xml).map_err(|_| "description.xml is not UTF-8")?;
    let stem = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = stem.strip_suffix(".gdtf").unwrap_or(stem);
    convert_description(&format!("gdtf/{stem}"), text)
}

/// A GDTF `description.xml`.
pub fn convert_description(key: &str, xml: &str) -> Result<(FixtureType, Vec<String>), String> {
    let doc = Document::parse(xml).map_err(|e| format!("description.xml is not valid XML: {e}"))?;
    let ft = doc.descendants().find(|n| n.has_tag_name("FixtureType")).ok_or("no FixtureType in description.xml")?;
    let model = ft.attribute("LongName").filter(|s| !s.is_empty()).or(ft.attribute("Name")).ok_or("the fixture type has no name")?.to_string();
    let manufacturer = ft.attribute("Manufacturer").unwrap_or("").to_string();
    let wheels = wheel_slots(ft);
    let references = references(ft);
    let mut modes = Vec::new();
    let mut dropped = Vec::new();
    for m in ft.descendants().filter(|n| n.has_tag_name("DMXMode")) {
        let name = m.attribute("Name").unwrap_or("Mode").to_string();
        let mut controls: Vec<(u16, Control, String)> = Vec::new();
        let mut other_breaks = 0;
        for ch in m.descendants().filter(|n| n.has_tag_name("DMXChannel")) {
            let Some(offsets) = ch.attribute("Offset").and_then(parse_offsets) else { continue };
            if ch.attribute("DMXBreak").is_some_and(|b| b != "1" && b != "Overwrite") {
                other_breaks += 1;
                continue;
            }
            let geometry = ch.attribute("Geometry").unwrap_or("");
            let base = control(ch, offsets.clone(), &wheels);
            match references.get(geometry) {
                Some(refs) => {
                    for (ref_name, at) in refs {
                        let mut c = base.clone();
                        c.address = super::Address::Dmx(offsets.iter().map(|o| o + at - 1).collect());
                        controls.push((offsets[0] + at - 1, c, ref_name.clone()));
                    }
                }
                None => controls.push((offsets[0], base, geometry.to_string())),
            }
        }
        if other_breaks > 0 {
            dropped.push(format!("{name}: {other_breaks} channels on a second DMX address left out"));
        }
        controls.sort_by_key(|(o, _, _)| *o);
        // Names: the attribute's, then with its geometry where two share
        // one, then numbered.
        let mut count: HashMap<String, usize> = HashMap::new();
        for (_, c, _) in &controls {
            *count.entry(c.name.clone()).or_default() += 1;
        }
        let mut seen: HashMap<String, usize> = HashMap::new();
        let controls: Vec<Control> = controls
            .into_iter()
            .map(|(_, mut c, geometry)| {
                if count[&c.name] > 1 && !geometry.is_empty() {
                    c.name = format!("{geometry} {}", c.name);
                }
                let n = seen.entry(c.name.clone()).or_default();
                *n += 1;
                if *n > 1 {
                    c.name = format!("{} {n}", c.name);
                }
                c
            })
            .collect();
        let mode = Mode { name, protocol: Protocol::Dmx, controls };
        match mode.problem() {
            None if !mode.controls.is_empty() => modes.push(mode),
            None => dropped.push(format!("{}: no DMX channels", mode.name)),
            Some(p) => dropped.push(p),
        }
    }
    if modes.is_empty() {
        return Err(dropped.first().cloned().unwrap_or_else(|| "no DMX modes".into()));
    }
    Ok((FixtureType { key: key.into(), manufacturer, model, modes }, dropped))
}

/// "1,2" as [1, 2]; "None" (a virtual channel) as nothing.
fn parse_offsets(s: &str) -> Option<Vec<u16>> {
    let v: Vec<u16> = s.split(',').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    (!v.is_empty() && v.len() <= 3).then_some(v)
}

/// A GDTF DMX value ("128/1", "32768/2", or a bare number, 8 bit) in
/// `bytes` bytes.
fn dmx_value(s: &str, bytes: usize) -> Option<u32> {
    let (v, from) = match s.split_once('/') {
        Some((v, b)) => (v.trim().parse::<u64>().ok()?, b.trim().parse::<usize>().ok()?),
        None => (s.trim().parse::<u64>().ok()?, 1),
    };
    let max = (1u64 << (8 * bytes)) - 1;
    let shifted = if bytes >= from { v << (8 * (bytes - from)) } else { v >> (8 * (from - bytes)) };
    Some(shifted.min(max) as u32)
}

/// Wheel name: its slot names, from slot 1.
fn wheel_slots(ft: Node) -> HashMap<String, Vec<String>> {
    ft.descendants()
        .filter(|n| n.has_tag_name("Wheel"))
        .map(|w| (w.attribute("Name").unwrap_or("").to_string(), w.children().filter(|s| s.has_tag_name("Slot")).map(|s| s.attribute("Name").unwrap_or("").to_string()).collect()))
        .collect()
}

/// Geometry that is repeated: each reference's name and its DMX offset on
/// the first break.
fn references(ft: Node) -> HashMap<String, Vec<(String, u16)>> {
    let mut out: HashMap<String, Vec<(String, u16)>> = HashMap::new();
    for r in ft.descendants().filter(|n| n.has_tag_name("GeometryReference")) {
        let (Some(target), name) = (r.attribute("Geometry"), r.attribute("Name").unwrap_or("")) else { continue };
        let at = r
            .children()
            .filter(|b| b.has_tag_name("Break"))
            .find(|b| b.attribute("DMXBreak").is_none_or(|v| v == "1"))
            .and_then(|b| b.attribute("DMXOffset"))
            .and_then(|o| o.trim().parse().ok())
            .unwrap_or(1);
        out.entry(target.to_string()).or_default().push((name.to_string(), at));
    }
    out
}

/// A DMX channel as a control.
fn control(ch: Node, offsets: Vec<u16>, wheels: &HashMap<String, Vec<String>>) -> Control {
    let bytes = offsets.len();
    let logical = ch.children().find(|n| n.has_tag_name("LogicalChannel"));
    let attr = logical.and_then(|l| l.attribute("Attribute")).unwrap_or("");
    let functions: Vec<Node> = logical.into_iter().flat_map(|l| l.children().filter(|n| n.has_tag_name("ChannelFunction"))).collect();
    let attr = if attr.is_empty() { functions.first().and_then(|f| f.attribute("Attribute")).unwrap_or("") } else { attr };
    let attribute = attribute(attr);
    let name = if attribute == Attribute::Other || attribute == Attribute::Maintenance { spaced(attr) } else { attribute.label().to_string() };
    let mut c = Control::dmx(if name.is_empty() { "Channel" } else { &name }, attribute, offsets);
    let max = c.steps();
    // The default: the channel's own (GDTF 1.0), else its first
    // function's (1.1 and later).
    c.default = ch
        .attribute("Default")
        .or_else(|| ch.attribute("InitialFunction").and_then(|_| functions.first()).and_then(|f| f.attribute("Default")))
        .or_else(|| functions.first().and_then(|f| f.attribute("Default")))
        .and_then(|v| dmx_value(v, bytes))
        .unwrap_or(0)
        .min(max);
    // Functions run from their start to the next one's; sets likewise
    // within their function.
    let starts: Vec<u32> = functions.iter().map(|f| f.attribute("DMXFrom").and_then(|v| dmx_value(v, bytes)).unwrap_or(0)).collect();
    let mut ranges: BTreeMap<u32, Range> = BTreeMap::new();
    for (i, f) in functions.iter().enumerate() {
        let from = starts[i];
        let to = starts.iter().filter(|s| **s > from).min().map_or(max, |s| s - 1);
        let fname = f.attribute("Name").unwrap_or("").to_string();
        let wheel = f.attribute("Wheel").and_then(|w| wheels.get(w));
        let sets: Vec<Node> = f.children().filter(|n| n.has_tag_name("ChannelSet")).collect();
        let set_starts: Vec<u32> = sets.iter().map(|s| s.attribute("DMXFrom").and_then(|v| dmx_value(v, bytes)).unwrap_or(from)).collect();
        let mut covered = false;
        for (j, s) in sets.iter().enumerate() {
            let sf = set_starts[j].clamp(from, to);
            let st = set_starts.iter().filter(|x| **x > sf).min().map_or(to, |x| (x - 1).min(to));
            let slot = s.attribute("WheelSlotIndex").and_then(|v| v.parse::<usize>().ok()).and_then(|i| wheel.and_then(|w| w.get(i.wrapping_sub(1)))).filter(|n| !n.is_empty());
            let label = s.attribute("Name").filter(|n| !n.is_empty()).map(String::from).or(slot.cloned());
            if let Some(label) = label {
                ranges.insert(sf, Range { from: sf, to: st, label });
                covered |= sf == from;
            }
        }
        if !covered && functions.len() > 1 && !fname.is_empty() {
            ranges.entry(from).or_insert(Range { from, to, label: fname });
        }
    }
    c.ranges = ranges.into_values().collect();
    c
}

/// A GDTF attribute name ("ColorAdd_R", "Gobo1Pos") as ours.
fn attribute(name: &str) -> Attribute {
    let n = name;
    let strip_digits = |s: &str| s.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
    match n {
        "Dimmer" => return Attribute::Intensity,
        "Pan" | "PanRotate" => return Attribute::Pan,
        "Tilt" | "TiltRotate" => return Attribute::Tilt,
        "Zoom" | "ZoomModeSpot" | "ZoomModeBeam" => return Attribute::Zoom,
        "Iris" => return Attribute::Iris,
        "HSB_Hue" => return Attribute::Hue,
        "HSB_Saturation" => return Attribute::Saturation,
        "CTO" | "CTC" | "CTB" | "ColorTemperature" => return Attribute::ColorTemperature,
        "StrobeFrequency" | "StrobeDuration" | "StrobeRate" => return Attribute::Shutter,
        "Fog" | "Haze" | "FogOutput" | "FogType" => return Attribute::Fog,
        _ => {}
    }
    if let Some(c) = n.strip_prefix("ColorAdd_").or_else(|| n.strip_prefix("ColorSub_")).or_else(|| n.strip_prefix("ColorRGB_")) {
        return match c {
            "R" | "Red" => Attribute::Red,
            "G" | "Green" => Attribute::Green,
            "B" | "Blue" => Attribute::Blue,
            "W" | "CW" | "White" => Attribute::White,
            "WW" => Attribute::WarmWhite,
            "A" | "Amber" | "RY" => Attribute::Amber,
            "UV" => Attribute::Uv,
            "C" | "Cyan" => Attribute::Cyan,
            "M" | "Magenta" => Attribute::Magenta,
            "Y" | "Yellow" => Attribute::Yellow,
            "L" | "GY" | "Lime" => Attribute::Lime,
            _ => Attribute::Other,
        };
    }
    let family = strip_digits(n.split(['P', 'W', 'S', 'M', 'R']).next().unwrap_or(n));
    if n.starts_with("ColorMacro") || n.starts_with("ColorMixMode") {
        return Attribute::ColorMacro;
    }
    if family == "Color" || n.starts_with("Color") && n.chars().nth(5).is_some_and(|c| c.is_ascii_digit()) {
        return Attribute::ColorWheel;
    }
    if n.starts_with("Gobo") {
        return if n.contains("Pos") || n.contains("Spin") || n.contains("Rotate") { Attribute::GoboRotation } else { Attribute::Gobo };
    }
    if n.starts_with("Prism") {
        return if n.contains("Pos") || n.contains("Rotate") { Attribute::PrismRotation } else { Attribute::Prism };
    }
    if n.starts_with("Focus") {
        return Attribute::Focus;
    }
    if n.starts_with("Frost") {
        return Attribute::Frost;
    }
    if n.starts_with("Shutter") {
        return Attribute::Shutter;
    }
    if n.contains("MSpeed") || n.starts_with("PositionM") || n == "PanTiltMSpeed" {
        return Attribute::PanTiltSpeed;
    }
    if n.starts_with("Effects") || n.starts_with("Effect") {
        return if n.contains("Rate") || n.contains("Speed") { Attribute::EffectSpeed } else { Attribute::Effect };
    }
    if n.starts_with("Control") || n.starts_with("Function") || n.starts_with("Reset") || n.starts_with("Lamp") || n.ends_with("Mode") || n.starts_with("Fixture") {
        return Attribute::Maintenance;
    }
    Attribute::Other
}

/// "Effects1Rate" as "Effects 1 rate".
fn spaced(name: &str) -> String {
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for c in name.chars() {
        if c == '_' {
            out.push(' ');
        } else {
            let boundary = prev.is_some_and(|p| (c.is_uppercase() && p.is_lowercase()) || (c.is_ascii_digit() != p.is_ascii_digit() && p != '_'));
            if boundary && !out.ends_with(' ') {
                out.push(' ');
            }
            if boundary && c.is_uppercase() { out.extend(c.to_lowercase()) } else { out.push(c) }
        }
        prev = Some(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Address;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<GDTF DataVersion="1.2">
  <FixtureType Name="Bar" LongName="Pixel Bar 3" Manufacturer="Acme">
    <Wheels><Wheel Name="Color1"><Slot Name="Open"/><Slot Name="Deep blue"/></Wheel></Wheels>
    <Geometries>
      <Geometry Name="Base">
        <GeometryReference Name="Pixel 1" Geometry="Pixel"><Break DMXBreak="1" DMXOffset="3"/></GeometryReference>
        <GeometryReference Name="Pixel 2" Geometry="Pixel"><Break DMXBreak="1" DMXOffset="4"/></GeometryReference>
      </Geometry>
      <Geometry Name="Pixel"/>
    </Geometries>
    <DMXModes>
      <DMXMode Name="Standard" Geometry="Base">
        <DMXChannels>
          <DMXChannel DMXBreak="1" Offset="1" Geometry="Base">
            <LogicalChannel Attribute="Dimmer">
              <ChannelFunction Name="Dimmer" Attribute="Dimmer" DMXFrom="0/1" Default="255/1"/>
            </LogicalChannel>
          </DMXChannel>
          <DMXChannel DMXBreak="1" Offset="2" Geometry="Base">
            <LogicalChannel Attribute="Color1">
              <ChannelFunction Name="Wheel" Attribute="Color1" DMXFrom="0/1" Wheel="Color1">
                <ChannelSet Name="" DMXFrom="0/1" WheelSlotIndex="1"/>
                <ChannelSet Name="" DMXFrom="128/1" WheelSlotIndex="2"/>
              </ChannelFunction>
            </LogicalChannel>
          </DMXChannel>
          <DMXChannel DMXBreak="1" Offset="1" Geometry="Pixel">
            <LogicalChannel Attribute="ColorAdd_R">
              <ChannelFunction Name="Red" Attribute="ColorAdd_R" DMXFrom="0/1"/>
            </LogicalChannel>
          </DMXChannel>
          <DMXChannel DMXBreak="1" Offset="None" Geometry="Base">
            <LogicalChannel Attribute="Dimmer"/>
          </DMXChannel>
        </DMXChannels>
      </DMXMode>
      <DMXMode Name="Wide" Geometry="Base">
        <DMXChannels>
          <DMXChannel DMXBreak="1" Offset="1,2" Geometry="Base">
            <LogicalChannel Attribute="Pan">
              <ChannelFunction Name="Pan" Attribute="Pan" DMXFrom="0/1" Default="128/1"/>
            </LogicalChannel>
          </DMXChannel>
          <DMXChannel DMXBreak="1" Offset="3" Geometry="Base">
            <LogicalChannel Attribute="Shutter1">
              <ChannelFunction Name="Closed" Attribute="Shutter1" DMXFrom="0/1"/>
              <ChannelFunction Name="Open" Attribute="Shutter1" DMXFrom="32/1"/>
              <ChannelFunction Name="Strobe" Attribute="Shutter1Strobe" DMXFrom="64/1"/>
            </LogicalChannel>
          </DMXChannel>
          <DMXChannel DMXBreak="2" Offset="1" Geometry="Base">
            <LogicalChannel Attribute="Dimmer"/>
          </DMXChannel>
        </DMXChannels>
      </DMXMode>
    </DMXModes>
  </FixtureType>
</GDTF>"#;

    #[test]
    fn modes_channels_and_repeated_geometry() {
        let zip = crate::unzip::tests::zip(&[("description.xml", XML.as_bytes())]);
        let (t, dropped) = convert("Acme@Pixel_Bar.gdtf", &zip).unwrap();
        assert_eq!((t.key.as_str(), t.title().as_str()), ("gdtf/Acme@Pixel_Bar", "Acme Pixel Bar 3"));
        let m = t.mode("Standard").unwrap();
        let names: Vec<_> = m.controls.iter().map(|c| (c.name.as_str(), c.address.clone())).collect();
        assert_eq!(
            names,
            [("Intensity", Address::Dmx(vec![1])), ("Colour wheel", Address::Dmx(vec![2])), ("Pixel 1 Red", Address::Dmx(vec![3])), ("Pixel 2 Red", Address::Dmx(vec![4]))],
            "the virtual dimmer left out; red once per pixel"
        );
        assert_eq!(m.controls[0].default, 255);
        assert_eq!(m.controls[1].ranges, vec![Range { from: 0, to: 127, label: "Open".into() }, Range { from: 128, to: 255, label: "Deep blue".into() }]);
        let wide = t.mode("Wide").unwrap();
        assert_eq!((wide.controls[0].steps(), wide.controls[0].default), (65_535, 32_768), "an 8-bit default widened");
        assert_eq!(wide.controls[1].ranges.iter().map(|r| (r.from, r.to, r.label.as_str())).collect::<Vec<_>>(), [(0, 31, "Closed"), (32, 63, "Open"), (64, 255, "Strobe")]);
        assert_eq!(dropped, vec!["Wide: 1 channels on a second DMX address left out".to_string()]);
    }

    #[test]
    fn values_and_names() {
        assert_eq!(dmx_value("128/1", 2), Some(32768));
        assert_eq!(dmx_value("65535/2", 1), Some(255));
        assert_eq!(dmx_value("12", 1), Some(12));
        assert_eq!(attribute("Gobo1PosRotate"), Attribute::GoboRotation);
        assert_eq!(attribute("Color2"), Attribute::ColorWheel);
        assert_eq!(attribute("ColorSub_M"), Attribute::Magenta);
        assert_eq!(spaced("Effects1Rate"), "Effects 1 rate");
        assert!(convert("x.gdtf", b"nope").is_err());
        let empty = crate::unzip::tests::zip(&[("other.txt", b"x")]);
        assert_eq!(convert("x.gdtf", &empty).unwrap_err(), "not a GDTF file: no description.xml in it");
    }
}
