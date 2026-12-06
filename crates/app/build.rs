// Puts the app icon into movo.exe (Explorer, shortcuts, the taskbar of a window with no icon of its own).
// sherpa-onnx's DLL is delay-loaded (see crates/diarize/build.rs): `diarize::Diarizer::new` loads it by full path.
fn main() {
    println!("cargo:rustc-link-arg=/DELAYLOAD:sherpa-onnx-c-api.dll");
    println!("cargo:rustc-link-arg=delayimp.lib");
    println!("cargo:rerun-if-changed=icons/app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("icons/app.ico");
        res.set("ProductName", "Movo");
        res.set("FileDescription", "Movo");
        res.set("CompanyName", "Web Revizor");
        res.set("LegalCopyright", "Copyright (C) 2026 Vitalii Nykyforenko, Web Revizor. GPL-3.0-or-later");
        if let Err(e) = res.compile() {
            panic!("the icon resource did not build: {e}");
        }
    }
}
