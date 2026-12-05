// Links TEN VAD (vendor/ten-vad: ten_vad.lib import library) and copies ten_vad.dll next to the built exe.
use std::path::PathBuf;

fn main() {
    let ten = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../vendor/ten-vad");
    let ten = ten.canonicalize().expect("vendor/ten-vad is missing");
    println!("cargo:rustc-link-search=native={}", ten.display());
    println!("cargo:rustc-link-lib=dylib=ten_vad");
    println!("cargo:rerun-if-changed={}", ten.join("ten_vad.dll").display());
    // OUT_DIR = target/<profile>/build/<pkg>-<hash>/out
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let profile_dir = out.ancestors().nth(4).unwrap();
    std::fs::copy(ten.join("ten_vad.dll"), profile_dir.join("ten_vad.dll")).expect("copy ten_vad.dll");
}
