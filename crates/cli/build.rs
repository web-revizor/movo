// The version details of movo-cli.exe; the two link lines are those every program linking crates/diarize repeats.
fn main() {
    println!("cargo:rustc-link-arg=/DELAYLOAD:sherpa-onnx-c-api.dll");
    println!("cargo:rustc-link-arg=delayimp.lib");
    println!("cargo:rerun-if-changed=../app/icons/app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../app/icons/app.ico");
        res.set("ProductName", "Movo");
        res.set("FileDescription", "Movo: records for agents");
        res.set("CompanyName", "Web Revizor");
        res.set("LegalCopyright", "Copyright (C) 2026 Vitalii Nykyforenko, Web Revizor. GPL-3.0-or-later");
        if let Err(e) = res.compile() {
            panic!("the icon resource did not build: {e}");
        }
    }
}
