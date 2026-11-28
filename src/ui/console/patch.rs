//! The patch and the output settings.

use super::*;

impl Console {
    pub(in crate::ui) fn set_add_kind(&mut self, kind: FixtureKind, cx: &mut Context<Self>) {
        self.add.kind = kind;
        self.add.address = self.show.next_address(self.add.universe, kind.footprint()).unwrap_or(self.add.address);
        cx.notify();
    }

    pub(in crate::ui) fn add_fixtures(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let a = &self.add;
        match self.show.add_fixtures(a.kind, a.count, a.channel, a.universe, a.address) {
            Ok(()) => {
                let (kind, count, channel) = (a.kind, a.count, a.channel);
                self.set_notice(
                    if count == 1 { format!("Patched channel {channel}: {}", kind.label()) } else { format!("Patched channels {channel} thru {}: {}", channel + count - 1, kind.label()) },
                    false,
                );
                self.reset_add_form();
            }
            Err(e) => self.set_notice(e.to_string(), true),
        }
        self.changed(cx);
    }

    pub(in crate::ui) fn remove_fixture(&mut self, channel: u32, cx: &mut Context<Self>) {
        self.show.remove_fixture(channel);
        self.selected.remove(&channel);
        self.engine.programmer.retain(|(c, _), _| *c != channel);
        self.reset_add_form();
        self.changed(cx);
    }

    pub(in crate::ui) fn set_protocol(&mut self, protocol: Protocol, cx: &mut Context<Self>) {
        self.show.output.protocol = protocol;
        self.changed(cx);
    }

    pub(in crate::ui) fn set_msc_format(&mut self, format: MscFormat, cx: &mut Context<Self>) {
        self.show.output.msc_format = format;
        self.changed(cx);
    }
}
