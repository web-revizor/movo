//! The few parts of a gettext .po file the translations use: `msgid` / `msgstr` pairs, strings split over lines,
//! comments. Shared by the build script and the tests.

/// (msgid, msgstr) in file order, the header (empty msgid) included.
pub fn parse(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let (mut id, mut s): (Option<String>, Option<String>) = (None, None);
    // which one the continuation lines add to: false msgid, true msgstr
    let mut in_str = false;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let err = |e: String| format!("line {}: {e}", n + 1);
        if let Some(rest) = line.strip_prefix("msgid ") {
            if let (Some(i), Some(t)) = (id.take(), s.take()) {
                out.push((i, t));
            }
            id = Some(unquote(rest).map_err(err)?);
            in_str = false;
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            s = Some(unquote(rest).map_err(err)?);
            in_str = true;
        } else if line.starts_with('"') {
            let more = unquote(line).map_err(err)?;
            match if in_str { s.as_mut() } else { id.as_mut() } {
                Some(v) => v.push_str(&more),
                None => return Err(err("a string with no msgid before it".into())),
            }
        } else {
            return Err(err(format!("not understood: {line}")));
        }
    }
    if let (Some(i), Some(t)) = (id, s) {
        out.push((i, t));
    }
    Ok(out)
}

fn unquote(q: &str) -> Result<String, String> {
    let inner = q.strip_prefix('"').and_then(|r| r.strip_suffix('"')).ok_or_else(|| format!("not a quoted string: {q}"))?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => return Err("a backslash at the end".into()),
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}
