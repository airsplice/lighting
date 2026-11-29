//! Embedded stroke icons, served to GPUI's `svg()` element as assets. The
//! same set and style as airsplice-player, with a few for lighting.

use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    SkipBack,
    Stop,
    Record,
    Plus,
    Close,
    ChevronRight,
    Settings,
    Check,
    Warning,
    Remote,
    Bulb,
    Grid,
    Sliders,
    Info,
    Trash,
    Move,
    Refresh,
}

impl Icon {
    pub fn path(self) -> SharedString {
        format!("icons/{}.svg", self.name()).into()
    }

    fn name(self) -> &'static str {
        match self {
            Icon::Play => "play",
            Icon::SkipBack => "skip-back",
            Icon::Stop => "stop",
            Icon::Record => "record",
            Icon::Plus => "plus",
            Icon::Close => "close",
            Icon::ChevronRight => "chevron-right",
            Icon::Settings => "settings",
            Icon::Check => "check",
            Icon::Warning => "warning",
            Icon::Remote => "remote",
            Icon::Bulb => "bulb",
            Icon::Grid => "grid",
            Icon::Sliders => "sliders",
            Icon::Info => "info",
            Icon::Trash => "trash",
            Icon::Move => "move",
            Icon::Refresh => "refresh",
        }
    }

    fn body(self) -> &'static str {
        match self {
            Icon::Play => r##"<path d="M7 4.5v15l12-7.5z" fill="#fff" stroke-linejoin="round"/>"##,
            Icon::SkipBack => r##"<path d="M18 5v14L8 12z" fill="#fff"/><path d="M6 5v14"/>"##,
            Icon::Stop => r##"<rect x="6" y="6" width="12" height="12" rx="1.5" fill="#fff"/>"##,
            Icon::Record => r##"<circle cx="12" cy="12" r="6.5" fill="#fff"/>"##,
            Icon::Plus => r##"<path d="M12 5v14M5 12h14"/>"##,
            Icon::Close => r##"<path d="M6 6l12 12M18 6L6 18"/>"##,
            Icon::ChevronRight => r##"<path d="M9 6l6 6-6 6"/>"##,
            Icon::Check => r##"<path d="M5 12.5l4.5 4.5L19 7"/>"##,
            Icon::Warning => r##"<path d="M12 3.5L2.5 20h19z"/><path d="M12 10v4.5M12 17.5h.01"/>"##,
            Icon::Info => r##"<circle cx="12" cy="12" r="9"/><path d="M12 16v-5M12 8h.01"/>"##,
            // A signal going out both ways.
            Icon::Remote => r##"<circle cx="12" cy="12" r="2" fill="#fff"/><path d="M8.5 8.5a5 5 0 0 0 0 7M15.5 8.5a5 5 0 0 1 0 7M5.6 5.6a9 9 0 0 0 0 12.8M18.4 5.6a9 9 0 0 1 0 12.8"/>"##,
            Icon::Settings => r##"<circle cx="12" cy="12" r="3"/><circle cx="12" cy="12" r="6.5"/><path d="M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1"/>"##,
            // A lamp and its beam.
            Icon::Bulb => r##"<path d="M9 3h6l-1 6h-4z"/><path d="M10 9l-5 12h14l-5-12"/>"##,
            Icon::Grid => r##"<rect x="3.5" y="3.5" width="7" height="7" rx="1"/><rect x="13.5" y="3.5" width="7" height="7" rx="1"/><rect x="3.5" y="13.5" width="7" height="7" rx="1"/><rect x="13.5" y="13.5" width="7" height="7" rx="1"/>"##,
            Icon::Sliders => r##"<path d="M6 4v16M12 4v16M18 4v16"/><path d="M4 15h4M10 8h4M16 13h4"/>"##,
            Icon::Trash => r##"<path d="M4 7h16M10 7V4.5h4V7M6.5 7l1 13h9l1-13"/>"##,
            // Four ways to drag.
            Icon::Move => r##"<path d="M12 3v18M3 12h18M9 6l3-3 3 3M9 18l3 3 3-3M6 9l-3 3 3 3M18 9l3 3-3 3"/>"##,
            // Two arrows chasing each other round.
            Icon::Refresh => r##"<path d="M20 11a8 8 0 0 0-14.5-4.5L4 8"/><path d="M4 3.5V8h4.5"/><path d="M4 13a8 8 0 0 0 14.5 4.5L20 16"/><path d="M20 20.5V16h-4.5"/>"##,
        }
    }

    const ALL: [Icon; 18] = [
        Icon::Play,
        Icon::SkipBack,
        Icon::Stop,
        Icon::Record,
        Icon::Plus,
        Icon::Close,
        Icon::ChevronRight,
        Icon::Settings,
        Icon::Check,
        Icon::Warning,
        Icon::Remote,
        Icon::Bulb,
        Icon::Grid,
        Icon::Sliders,
        Icon::Info,
        Icon::Trash,
        Icon::Move,
        Icon::Refresh,
    ];
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let Some(icon) = Icon::ALL.iter().find(|i| i.path().as_ref() == path) else {
            return Ok(None);
        };
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</svg>"##,
            icon.body()
        );
        Ok(Some(Cow::Owned(svg.into_bytes())))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Icon::ALL.iter().map(|i| i.path()).filter(|p| p.starts_with(path)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_parses_with_the_renderer_gpui_uses() {
        for icon in Icon::ALL {
            let data = Assets.load(&icon.path()).unwrap().expect("icon served");
            let tree = usvg::Tree::from_data(&data, &usvg::Options::default());
            assert!(tree.is_ok(), "{icon:?}: {:?}", tree.err());
            assert!(tree.unwrap().root().has_children(), "{icon:?} is empty");
        }
        assert!(Assets.load("icons/missing.svg").unwrap().is_none());
    }
}
