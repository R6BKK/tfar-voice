//! For the build scripts of the two programs: the icon and the details Windows shows.

#[path = "link/src/icon.rs"]
mod icon;

use std::path::PathBuf;
use std::process::Command;

pub fn embed(name: &str, colour: icon::Colour) {
    println!("cargo::rerun-if-changed=../resource.rs");
    println!("cargo::rerun-if-changed=../link/src/icon.rs");
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("set by cargo"));
    let version = std::env::var("CARGO_PKG_VERSION").expect("set by cargo");
    let numbers = version.split('.').chain(["0"]).collect::<Vec<_>>().join(",");
    let text = format!(
        "1 ICON \"icon.ico\"\n1 VERSIONINFO\nFILEVERSION {numbers}\nPRODUCTVERSION {numbers}\nFILEOS 0x4\nFILETYPE 0x1\nBEGIN\n\
         BLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904B0\"\nBEGIN\n\
         VALUE \"FileDescription\", \"{name}\"\nVALUE \"ProductName\", \"TFAR Voice\"\nVALUE \"FileVersion\", \"{version}\"\n\
         VALUE \"ProductVersion\", \"{version}\"\nVALUE \"OriginalFilename\", \"{name}.exe\"\n\
         VALUE \"LegalCopyright\", \"GNU GPL v3, see LICENSE\"\nEND\nEND\n\
         BLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x409, 1200\nEND\nEND\n"
    );
    std::fs::write(out.join("icon.ico"), icon::ico(colour)).expect("writing the icon");
    std::fs::write(out.join("program.rc"), text).expect("writing the details");
    let made = Command::new("windres").args(["program.rc", "-O", "coff", "-o", "program.res.o"]).current_dir(&out).status();
    if made.is_ok_and(|s| s.success()) {
        println!("cargo::rustc-link-arg-bins={}", out.join("program.res.o").display());
    } else {
        println!("cargo::warning=windres isn't there, so {name}.exe gets no icon");
    }
}
