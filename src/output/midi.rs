//! MIDI out, through airsplice-midi: MIDI Show Control from a virtual
//! source that other apps on this computer (airsplice-player, show control
//! software) see as an input, as they would a desk's MIDI interface; and
//! short messages to MIDI fixtures and controllers on outputs chosen by
//! name.

use airsplice_midi::{Names, Output, VirtualSource};

/// The MIDI input other apps see, and the name we show other MIDI
/// software.
pub const PORT_NAME: &str = "Airsplice Lighting";

/// Our client, and the port MIDI fixtures' messages come from.
const NAMES: Names = Names { client: PORT_NAME, port: "Fixtures" };

/// The virtual source MIDI Show Control goes out from (macOS only).
pub fn open() -> Result<VirtualSource, String> {
    VirtualSource::open(PORT_NAME)
}

/// The MIDI outputs the OS has, by name, sorted.
pub fn outputs() -> Vec<String> {
    airsplice_midi::outputs(NAMES)
}

/// Connect to the output called `name`.
pub fn open_output(name: &str) -> Result<Output, String> {
    Output::open(NAMES, name)
}
