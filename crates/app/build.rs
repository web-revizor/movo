// Puts the app icon into movo.exe (Explorer, shortcuts, the taskbar of a window with no icon of its own).
fn main() {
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
