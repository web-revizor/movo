//! Turns translations/<lang>/LC_MESSAGES/texts.po into a sorted table compiled into the crate.

use std::fmt::Write as _;
use std::path::Path;

#[path = "src/po.rs"]
mod po;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../translations");
    let en = root.join("en/LC_MESSAGES/texts.po");
    // relative: worktrees that share a build cache each watch their own file
    println!("cargo:rerun-if-changed=../../translations/en/LC_MESSAGES/texts.po");
    let text = std::fs::read_to_string(&en).unwrap_or_else(|e| panic!("{}: {e}", en.display()));
    let mut pairs = po::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", en.display()));
    pairs.retain(|(id, s)| !id.is_empty() && !s.is_empty());
    pairs.sort();
    let mut out = String::from("pub static EN: &[(&str, &str)] = &[\n");
    for (id, s) in &pairs {
        let _ = writeln!(out, "    ({id:?}, {s:?}),");
    }
    out.push_str("];\n");
    let dest = Path::new(&std::env::var("OUT_DIR").unwrap()).join("en.rs");
    std::fs::write(dest, out).unwrap();
}
