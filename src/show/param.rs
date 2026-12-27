//! What a fixture can be set to: a parameter is one of its type's controls,
//! by name ("Dimmer", "Red", "Gobo wheel"), and how its values are typed and
//! shown follows from that control.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Mutex;

use airsplice_fixture::{Attribute, Control};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A parameter: a control's name. Copied freely; names are kept for the
/// life of the program (there are only as many as fixture types use).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Param(&'static str);

/// Names already kept, so each is kept once.
static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);

thread_local! {
    /// The names this thread has already asked for, as `NAMES` keeps them.
    /// Rendering asks for a name for every control of every fixture at
    /// every step, on the DMX thread and the window's at once; with this
    /// neither takes the lock, or waits for the other, once it has seen a
    /// name.
    static SEEN: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
}

impl Param {
    /// Intensity on a fixture with no dimmer of its own: an LED dimmed by
    /// scaling its colors, so it still has a fader. Also the built-in
    /// types' dimmer.
    pub const INTENSITY: Param = Param("Intensity");
    pub const RED: Param = Param("Red");
    pub const GREEN: Param = Param("Green");
    pub const BLUE: Param = Param("Blue");
    pub const WHITE: Param = Param("White");
    pub const PAN: Param = Param("Pan");
    pub const TILT: Param = Param("Tilt");
    pub const CLIP: Param = Param("Clip");
    pub const CONTROL: Param = Param("Control");
    pub const VOLUME: Param = Param("Volume");
    /// Sorts before every other, to find a channel's first parameter.
    pub const FIRST: Param = Param("");

    pub fn named(name: &str) -> Param {
        if let Some(n) = SEEN.with(|seen| seen.borrow().get(name).copied()) {
            return Param(n);
        }
        let n = Self::kept(name);
        SEEN.with(|seen| seen.borrow_mut().insert(n));
        Param(n)
    }

    /// `name` as kept for the life of the program, kept now if it was not.
    fn kept(name: &str) -> &'static str {
        let mut names = NAMES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let names = names.get_or_insert_with(HashSet::new);
        match names.get(name) {
            Some(n) => n,
            None => {
                let n: &'static str = Box::leak(name.to_string().into_boxed_str());
                names.insert(n);
                n
            }
        }
    }

    pub fn name(self) -> &'static str {
        self.0
    }
}

impl std::fmt::Debug for Param {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Bare, as the enum it replaced printed: field ids are made from it.
        f.write_str(self.0)
    }
}

impl Serialize for Param {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for Param {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Ok(Param::named(&name))
    }
}

/// A named part of a parameter's travel, such as "Loop" on the player's
/// control channel, in its control's steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range {
    pub label: String,
    pub low: u32,
    pub high: u32,
    /// The control's highest step.
    pub steps: u32,
}

impl Range {
    /// The value a button for the range sets: its middle, so it lands well
    /// inside the range on any receiver.
    pub fn value(&self) -> f32 {
        ((self.low as u64 + self.high as u64) / 2) as f32 / self.steps as f32
    }

    pub fn contains(&self, value: f32) -> bool {
        let step = (value.clamp(0.0, 1.0) * self.steps as f32).round() as u32;
        (self.low..=self.high).contains(&step)
    }
}

/// How a parameter behaves, from its control (or, for a fixture dimmed by
/// its colors, the intensity it is given).
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub param: Param,
    pub attribute: Attribute,
    /// Its highest step: 255 for an 8-bit channel.
    pub steps: u32,
    pub ranges: Vec<Range>,
    /// With nothing set.
    pub home: f32,
}

impl Info {
    /// The intensity of a fixture dimmed by scaling its colors.
    pub fn virtual_intensity() -> Info {
        Info { param: Param::INTENSITY, attribute: Attribute::Intensity, steps: 255, ranges: Vec::new(), home: 0.0 }
    }

    pub fn of(control: &Control) -> Info {
        let steps = control.steps();
        let ranges = control.ranges.iter().map(|r| Range { label: r.label.clone(), low: r.from, high: r.to, steps }).collect();
        Info { param: Param::named(&control.name), attribute: control.attribute, steps, ranges, home: home(control) }
    }

    pub fn label(&self) -> &'static str {
        self.param.name()
    }

    /// Jumps to its new value at the start of a fade instead of fading: a
    /// clip, a wheel slot or a mode has no in-between, so desks snap them.
    pub fn snaps(&self) -> bool {
        snaps(self.attribute)
    }

    /// Shown and set as a level (0 to 255 for an 8-bit channel) rather
    /// than a percentage: a clip number, or anything with named ranges.
    pub fn is_level(&self) -> bool {
        matches!(self.attribute, Attribute::Clip | Attribute::MediaControl) || !self.ranges.is_empty()
    }

    /// A light-emitting color, which the color picker sets.
    pub fn is_color(&self) -> bool {
        is_emitter(self.attribute)
    }

    /// The value as typed into the programmer: "75" (percent, with a
    /// decimal when it has one, as a 16-bit pan can), or a level "92".
    pub fn typed(&self, value: f32) -> String {
        if self.is_level() {
            return format!("{}", (value * self.steps as f32).round() as u32);
        }
        let pct = value * 100.0;
        if (pct - pct.round()).abs() < 0.05 { format!("{}", pct.round() as u32) } else { format!("{pct:.1}") }
    }

    /// A typed value: a level 0 to its steps, or a percentage 0 to 100
    /// ("75", "75%", "33.5", "full").
    pub fn parse_typed(&self, text: &str) -> Option<f32> {
        let t = text.trim().trim_end_matches('%').trim().to_ascii_lowercase();
        if !self.is_level() && (t == "full" || t == "fl") {
            return Some(1.0);
        }
        let n: f32 = t.parse().ok().filter(|n: &f32| n.is_finite())?;
        let max = if self.is_level() { self.steps as f32 } else { 100.0 };
        (0.0..=max).contains(&n).then(|| if self.is_level() { n.round() / self.steps as f32 } else { n / 100.0 })
    }

    /// What `parse_typed` takes, for the status bar.
    pub fn typed_range(&self) -> String {
        if self.is_level() { format!("{}: a level, 0 to {}", self.label(), self.steps) } else { format!("{}: a percentage, 0 to 100", self.label()) }
    }

    /// The value as the console shows it: "75%", or a level such as "3".
    pub fn format(&self, value: f32) -> String {
        if self.is_level() { format!("{}", (value * self.steps as f32).round() as u32) } else { format!("{}%", (value * 100.0).round() as u32) }
    }

    /// The named range a value falls in.
    pub fn range_of(&self, value: f32) -> Option<&Range> {
        self.ranges.iter().find(|r| r.contains(value))
    }
}

/// A control's value with nothing set: dark, colors full (so raising
/// intensity gives white) and movers pointing straight, unless its type
/// gives it a default.
pub fn home(control: &Control) -> f32 {
    match control.attribute {
        Attribute::Red | Attribute::Green | Attribute::Blue | Attribute::White if control.default == 0 => 1.0,
        Attribute::Pan | Attribute::Tilt if control.default == 0 => 0.5,
        _ => control.default_level() as f32,
    }
}

/// Whether a parameter doing `a` jumps to its new value rather than fading.
pub fn snaps(a: Attribute) -> bool {
    matches!(a, Attribute::Clip | Attribute::MediaControl | Attribute::ColorWheel | Attribute::ColorMacro | Attribute::Gobo | Attribute::Prism | Attribute::Effect | Attribute::Maintenance)
}

/// Colors a fixture makes light in, which a dimmer-less fixture's
/// intensity scales.
pub fn is_emitter(a: Attribute) -> bool {
    matches!(a, Attribute::Red | Attribute::Green | Attribute::Blue | Attribute::White | Attribute::WarmWhite | Attribute::Amber | Attribute::Lime | Attribute::Uv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airsplice_fixture::Range as Span;

    #[test]
    fn values_are_typed_as_percentages_or_levels() {
        let dimmer = Info::of(&Control::dmx("Dimmer", Attribute::Intensity, vec![1]));
        assert_eq!(dimmer.parse_typed("50"), Some(0.5));
        assert_eq!(dimmer.parse_typed(" 75% "), Some(0.75));
        assert_eq!(dimmer.parse_typed("Full"), Some(1.0));
        assert_eq!(dimmer.parse_typed("101"), None);
        assert_eq!(dimmer.parse_typed("-1"), None);
        assert_eq!(dimmer.parse_typed("NaN"), None);
        let pan = Info::of(&Control::dmx("Pan", Attribute::Pan, vec![1, 2]));
        assert_eq!((pan.parse_typed("33.5"), pan.typed(0.335), pan.home), (Some(0.335), "33.5".into(), 0.5));
        let clip = Info::of(&Control::dmx("Clip", Attribute::Clip, vec![1]));
        assert_eq!(clip.parse_typed("9"), Some(9.0 / 255.0));
        assert_eq!(clip.parse_typed("256"), None);
        assert_eq!(clip.parse_typed("full"), None, "a clip number is not a level of light");
        assert!(clip.snaps() && !dimmer.snaps());
        let mut gobo = Control::dmx("Gobo", Attribute::Gobo, vec![1, 2]);
        gobo.ranges = vec![Span { from: 0, to: 32767, label: "Open".into(), other: Default::default() }, Span { from: 32768, to: 65535, label: "Stars".into(), other: Default::default() }];
        let gobo = Info::of(&gobo);
        assert!(gobo.is_level(), "named ranges are set as levels");
        assert_eq!((gobo.format(1.0), gobo.range_of(0.9).unwrap().label.as_str()), ("65535".into(), "Stars"));
        let r = &gobo.ranges[1];
        assert!(r.contains(r.value()), "a range's button lands inside it");
        assert_eq!(Info::of(&Control::dmx("Red", Attribute::Red, vec![1])).home, 1.0, "colors home at full");
    }

    #[test]
    fn names_are_kept_once_and_compare_by_text() {
        let a = Param::named("Gobo wheel");
        let b = Param::named(&String::from("Gobo wheel"));
        assert_eq!(a, b);
        assert!(std::ptr::eq(a.name(), b.name()));
        assert_eq!(Param::named("Intensity"), Param::INTENSITY);
        assert_eq!(serde_json::to_string(&a).unwrap(), r#""Gobo wheel""#);
        assert_eq!(serde_json::from_str::<Param>(r#""Red""#).unwrap(), Param::RED);
    }

    #[test]
    fn a_name_seen_before_is_found_without_the_shared_lock() {
        use std::sync::mpsc::channel;
        use std::time::Duration;
        let (seen, rx_seen) = channel();
        let (go, rx_go) = channel::<()>();
        let (done, rx_done) = channel();
        // A thread that renders: it has asked for the name before.
        let renderer = std::thread::spawn(move || {
            let p = Param::named("Shutter speed");
            seen.send(()).unwrap();
            rx_go.recv().unwrap();
            for _ in 0..1000 {
                assert_eq!(Param::named("Shutter speed"), p);
            }
            done.send(p.name()).unwrap();
        });
        rx_seen.recv().unwrap();
        // Another thread holds the lock (keeping a new name, say).
        let names = NAMES.lock().unwrap();
        go.send(()).unwrap();
        let found = rx_done.recv_timeout(Duration::from_secs(5));
        drop(names);
        renderer.join().unwrap();
        let found = found.expect("asking for a name seen before waited for the shared lock");
        assert!(std::ptr::eq(found, Param::named("Shutter speed").name()), "one copy of each name, whichever thread kept it");
    }
}
