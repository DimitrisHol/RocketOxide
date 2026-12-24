//! Puts the icons and the version into the exe, where Windows looks for them.

use std::env::var;
use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok().filter(|o| o.status.success())?;
    String::from_utf8(out.stdout).ok().map(|s| s.trim().to_owned())
}

fn main() {
    for file in ["rocketoxide.rc", "icons/app/oxide.ico", "icons/app/orbit.ico", "icons/app/pixels.ico", "icons/app/close-up.ico"] {
        println!("cargo:rerun-if-changed={file}");
    }
    let [major, minor, patch, text] = ["MAJOR", "MINOR", "PATCH", ""].map(|part| var(format!("CARGO_PKG_VERSION_{part}").trim_end_matches('_')).unwrap());
    let values = [format!("VERSION_NUMBERS={major},{minor},{patch},0"), format!("VERSION_TEXT=\"{text}\"")];
    // The commit, because many builds have the same version. There is none in a copy of the source without its history.
    println!("cargo:rustc-env=BUILT_FROM={}", git(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_default());
    // Changes with every commit. A file that isn't there would mean building again every time.
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"]).filter(|p| Path::new(p).exists()) {
        println!("cargo:rerun-if-changed={log}");
    }
    // Required, or a build without icons would go unnoticed.
    embed_resource::compile("rocketoxide.rc", &values).manifest_required().unwrap();
}
