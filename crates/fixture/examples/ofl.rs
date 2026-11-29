//! Bundle the Open Fixture Library: download it (or read a downloaded
//! `download.ofl`) and write `library/ofl.json.z`.
//!
//! ```sh
//! cargo run -p airsplice-fixture --example ofl [-- --from FILE]
//! ```

use std::fs;
use std::path::Path;
use std::process::{Command, ExitCode};

type Result<T = ()> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let from = match args.as_slice() {
        [] => None,
        [flag, file] if flag == "--from" => Some(file.as_str()),
        _ => {
            eprintln!("usage: cargo run -p airsplice-fixture --example ofl [-- --from FILE]");
            return ExitCode::from(2);
        }
    };
    match ofl(from) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ofl: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Where the Open Fixture Library's bundle is downloaded from.
const OFL_URL: &str = "https://open-fixture-library.org/download.ofl";

fn ofl(from: Option<&str>) -> Result {
    let zip = match from {
        Some(file) => fs::read(file).map_err(|e| format!("{file}: {e}"))?,
        None => {
            let out = Command::new("curl").args(["-fsSL", OFL_URL]).output().map_err(|e| format!("curl: {e}"))?;
            if !out.status.success() {
                return Err(format!("downloading {OFL_URL} failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
            }
            out.stdout
        }
    };
    let (types, skipped) = airsplice_fixture::ofl::convert_bundle(&zip)?;
    let modes: usize = types.iter().map(|t| t.modes.len()).sum();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("library/ofl.json.z");
    fs::write(&path, airsplice_fixture::library::pack(&types)).map_err(|e| format!("{}: {e}", path.display()))?;
    for s in &skipped {
        println!("left out: {s}");
    }
    println!("{} fixtures, {modes} modes, {} left out; wrote {}", types.len(), skipped.len(), path.display());
    Ok(())
}

