//! The settings screen: its tabs, picked on the left.

use super::*;
use crate::ui::icons::Icon;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    Dmx,
    ShowControl,
    Hue,
    Startup,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 4] = [SettingsTab::Dmx, SettingsTab::ShowControl, SettingsTab::Hue, SettingsTab::Startup];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::Dmx => "DMX",
            SettingsTab::ShowControl => "Show control",
            SettingsTab::Hue => "Philips Hue",
            SettingsTab::Startup => "Startup",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            SettingsTab::Dmx => Icon::Sliders,
            SettingsTab::ShowControl => Icon::Remote,
            SettingsTab::Hue => Icon::Bulb,
            SettingsTab::Startup => Icon::Play,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            SettingsTab::Dmx => "settings-tab-dmx",
            SettingsTab::ShowControl => "settings-tab-show-control",
            SettingsTab::Hue => "settings-tab-hue",
            SettingsTab::Startup => "settings-tab-startup",
        }
    }
}

impl Console {
    /// Show one of the settings' tabs, opening them if need be.
    pub(in crate::ui) fn show_settings_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        (self.settings_open, self.settings_tab) = (true, tab);
        cx.notify();
    }

    pub(in crate::ui) fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.settings_open = false;
        cx.notify();
    }
}
