# Development

## Building

The `.airsplice` file format and the fixture types are crates of
[airsplice-common](https://github.com/airsplice/common), which Cargo fetches by the tag or branch in `Cargo.toml`.
So is GPUI itself: every Airsplice tool is built on the patched copy
there (`[patch.crates-io]` in `Cargo.toml`), with its blade-graphics and
xattr. Nothing needs checking out beside this repository. That repository's
README says how to change a crate there and this tool together.

```sh
git clone git@github.com:airsplice/lighting.git
cd lighting
cargo run --release
```

The Rust version is pinned in `rust-toolchain.toml`. On macOS GPUI's
shaders compile at launch, so the Xcode command line tools are enough.
MIDI Show Control out needs macOS for now; elsewhere the console builds
and runs without it. It has been built and tested on macOS, and built and tested on Linux in airsplice-player's Docker image. USB DMX
interfaces and MIDI fixtures use termios and CoreMIDI on macOS, termios and
the ALSA sequencer on Linux, and Win32 on Windows.

## Icons and packages

The icon is `assets/icon.svg`. `cargo xtask icons` draws the two icons the
build uses from it, committed beside it: `icon.png`, the Dock icon when
run with `cargo run` on macOS, and `icon.ico`, which `build.rs` embeds in
the Windows exe with the title. Rerun it after changing the SVG. Both
tasks are airsplice-common's `airsplice-package`, which every tool's
`xtask` calls with its own names.

On macOS `cargo run` goes through `xtask/macos-run.sh` (the runner in
`.cargo/config.toml`), which starts the app from a bare bundle beside the
binary so the menu bar and Dock say "Airsplice Lighting".
`cargo xtask bundle` builds a release and packages it in `target/bundle`:
`Airsplice Lighting.app` on macOS (signed for this Mac only), and on Linux a `bin`
and `share` tree with the desktop entry and icons, to copy into `~/.local`
or `/usr/local`.

## Before a push

Run each of these once, after the last edit, and push only when all pass:

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

A change to one of airsplice-common's crates also needs that repository's
gates.

## The Open Fixture Library

The fixture types the console ships with are converted from the Open
Fixture Library in [airsplice-common](https://github.com/airsplice/common), by its `airsplice-fixture`
crate; its README says how. OFL's own JSON can change without notice, so
it is converted there and never read live.

## Releases

A release is the commit that makes it, tagged with an annotated tag named
for the version with no `v` (`0.1.0`), with the message
`airsplice-lighting 0.1.0`. When a release follows other work, bump the
version in `Cargo.toml` and `Cargo.lock` in a commit of its own titled
`Version X.Y.Z`, as airsplice-player does.

## Conventions

- Never run `cargo fmt`. Match the surrounding style by hand.
- UI copy is short and plain. No em dashes in anything a user reads, and
  no ellipses: text that does not fit is cut off at its edge.
- Never commit hosts, keys or passwords.
- Tests that use the network listen on ports of their own, never on 6454
  (Art-Net), 5568 (sACN) or 8000 (OSC), where a running airsplice-player
  may be listening.
- New state that needs no window goes in a model under `ui/console/` with
  unit tests; drawing goes in `ui/view/`. See [architecture](architecture.md).

## GPUI tests

The window tests in `src/ui/console/tests/` run on GPUI's test platform.
What they have taught us:

- A test window's first frame takes no clicks. `tests::console` redraws
  once after opening.
- A click needs the pointer to arrive first: `tests::click` moves, then
  clicks.
- A test window draws only after input, not on every `notify`.
- `debug_bounds` reads a map GPUI never clears between frames. It can show
  that something was drawn, not that it is gone; check state for that.
- Single-key shortcuts (Space, F, O) are bound only in the
  `Console && !editing` key context, so typing in a field never fires them.
- Save and open dialogs are answered with `simulate_new_path_selection`,
  and prompts with `simulate_prompt_answer`.
- Saving a show file runs on the background executor, which a test drives
  with `run_until_parked`. A test that holds the file's lock with
  `airsplice_file::Lock::take_within` makes a save wait; its 5 second limit
  passes with `cx.executor().advance_clock`.

## File format

See [file-format](file-format.md).
