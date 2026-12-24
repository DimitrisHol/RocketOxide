//! Puts the icons and the version into the exe, where Windows looks for them.

use std::env::var;

fn main() {
    for file in ["rocketoxide.rc", "icons/app/oxide.ico", "icons/app/orbit.ico", "icons/app/pixels.ico", "icons/app/close-up.ico"] {
        println!("cargo:rerun-if-changed={file}");
    }
    let [major, minor, patch, text] = ["MAJOR", "MINOR", "PATCH", ""].map(|part| var(format!("CARGO_PKG_VERSION_{part}").trim_end_matches('_')).unwrap());
    let values = [format!("VERSION_NUMBERS={major},{minor},{patch},0"), format!("VERSION_TEXT=\"{text}\"")];
    // Required, or a build without icons would go unnoticed.
    embed_resource::compile("rocketoxide.rc", &values).manifest_required().unwrap();
}
