# Development

## Building

airsplice-lighting needs airsplice-player checked out beside it: the
`.airsplice` file format's crate lives there, at
`../airsplice-player/crates/file`.

```sh
git clone git@github.com:techiemac/airsplice-player.git
git clone git@github.com:techiemac/airsplice-lighting.git
cd airsplice-lighting
cargo run --release
```

The Rust version is pinned in `rust-toolchain.toml`. On macOS GPUI's
shaders compile at launch, so the Xcode command line tools are enough.
MIDI Show Control out needs macOS for now; elsewhere the console builds
and runs without it. It has been built and tested on macOS, and built and tested on Linux in airsplice-player's Docker image. USB DMX
interfaces and MIDI fixtures use termios and CoreMIDI on macOS, termios and
the ALSA sequencer on Linux, and Win32 on Windows.

## Before a push

Run each of these once, after the last edit, and push only when all pass:

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

A change to airsplice-player's `crates/file` also needs that repository's
gates.

## The Open Fixture Library

```sh
cargo run -p airsplice-fixture --example ofl            # download and convert
cargo run -p airsplice-fixture --example ofl -- --from download.ofl
```

downloads the Open Fixture Library (or reads a downloaded bundle) and
converts it into `crates/fixture/library/ofl.json.z`, the fixture types
the console ships with; it reports any mode it could not convert. The
same download always gives the same file. OFL's own JSON can change
without notice, so it is converted here and never read live.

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

## File format

See [file-format](file-format.md).
