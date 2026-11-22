//! The app icons are kept in git as hex text (`icons/*.hex`), like every other
//! binary in this repository; write out the real files before Tauri reads them.

use std::fs;
use std::path::Path;

fn main() {
    let dir = Path::new("icons");
    for entry in fs::read_dir(dir).expect("icons directory") {
        let path = entry.expect("icon entry").path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let Some(target) = name.strip_suffix(".hex") else { continue };
        println!("cargo:rerun-if-changed={}", path.display());
        let text = fs::read_to_string(&path).expect("read icon hex");
        let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
        let bytes: Vec<u8> = digits
            .chunks(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).expect("hex digit"))
            .collect();
        let out = dir.join(target);
        if fs::read(&out).ok().as_deref() != Some(bytes.as_slice()) {
            fs::write(&out, &bytes).expect("write icon");
        }
    }
    tauri_build::build()
}
