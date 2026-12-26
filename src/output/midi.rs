//! MIDI out for MIDI Show Control: a virtual MIDI source that other apps on
//! this computer (airsplice-player, show control software) see as an
//! input, as they would a desk's MIDI interface.

/// The MIDI input other apps see.
pub const PORT_NAME: &str = "Airsplice Lighting";

#[cfg(target_os = "macos")]
pub struct Out {
    _client: coremidi::Client,
    source: coremidi::VirtualSource,
}

#[cfg(target_os = "macos")]
impl Out {
    pub fn open() -> Result<Self, String> {
        let client = coremidi::Client::new(PORT_NAME).map_err(|s| format!("CoreMIDI error {s}"))?;
        let source = client.virtual_source(PORT_NAME).map_err(|s| format!("CoreMIDI error {s}"))?;
        Ok(Out { _client: client, source })
    }

    pub fn send(&mut self, message: &[u8]) -> Result<(), String> {
        self.source.received(&coremidi::PacketBuffer::new(0, message)).map_err(|s| format!("CoreMIDI error {s}"))
    }
}

#[cfg(not(target_os = "macos"))]
pub struct Out;

#[cfg(not(target_os = "macos"))]
impl Out {
    pub fn open() -> Result<Self, String> {
        Err("MIDI out needs macOS for now".into())
    }

    pub fn send(&mut self, _: &[u8]) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The DMX thread sends a follow's MIDI Show Control.
    #[test]
    fn out_is_send() {
        fn send<T: Send>() {}
        send::<Out>();
    }
}
