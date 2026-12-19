//! The user's replacements of words, in a file beside the settings.

use std::path::Path;

use texts::swap::{Replacements, Swap, Swaps};

pub const FILE: &str = "replacements.json";

/// The defaults when there is no file; a file that cannot be understood is an error, never an empty list that a save
/// would write over the user's.
pub fn load(dir: &Path) -> Result<Replacements, String> {
    let f = dir.join(FILE);
    let text = match std::fs::read_to_string(&f) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Replacements::default()),
        Err(e) => return Err(format!("{}: {e}", f.display())),
    };
    from_json(&text).map_err(|e| format!("{}: {e}", f.display()))
}

fn from_json(text: &str) -> Result<Replacements, String> {
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let on = |k: &str| v.get(k).and_then(serde_json::Value::as_bool).unwrap_or(true);
    let list = v.get("list").and_then(serde_json::Value::as_array).ok_or("list")?;
    let strings = |v: &serde_json::Value| v.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect::<Vec<_>>());
    let list = list.iter().map(|s| Swap { heard: s.get("heard").and_then(strings).unwrap_or_default(), write: s["write"].as_str().unwrap_or_default().into() });
    Ok(Replacements { dictation: on("dictation"), records: on("records"), list: list.collect() })
}

fn to_json(r: &Replacements) -> String {
    let list: Vec<_> = r.list.iter().map(|s| serde_json::json!({ "heard": s.heard, "write": s.write })).collect();
    let v = serde_json::json!({ "version": 1, "dictation": r.dictation, "records": r.records, "list": list });
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

pub fn save(dir: &Path, r: &Replacements) -> Result<(), String> {
    load(dir)?;
    records::write_atomic(&dir.join(FILE), to_json(r).as_bytes())
}

/// Those for the dictation.
pub fn dictation(dir: &Path) -> Swaps {
    load(dir).ok().filter(|r| r.dictation).map(|r| Swaps::new(&r.list)).unwrap_or_default()
}

/// Those for the records.
pub fn records(dir: &Path) -> Swaps {
    load(dir).ok().filter(|r| r.records).map(|r| Swaps::new(&r.list)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_comes_back_as_it_was_and_a_broken_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("movo-replacements-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load(&dir), Ok(Replacements::default()));
        let odd = r#"м'ята "C:\нова\u0426" «<b class='x'>»"#;
        let r = Replacements { dictation: false, records: true, list: vec![Swap { heard: vec!["верцель".into(), odd.into()], write: odd.into() }] };
        save(&dir, &r).unwrap();
        assert_eq!(load(&dir), Ok(r));
        assert!(dictation(&dir).is_empty());
        assert_eq!(records(&dir).apply("Верцель"), odd);
        std::fs::write(dir.join(FILE), "{ зламано").unwrap();
        assert!(load(&dir).is_err() && save(&dir, &Replacements::default()).is_err());
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), "{ зламано");
        assert!(records(&dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
