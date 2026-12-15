//! The speech models Movo knows: the catalog (`catalog.json`, one entry per model), where the ones the user downloads
//! live and in what state they are (`store`), their download (`download`), and the clean-up of what a model writes for
//! noise (`fillers`). Nothing here shows text to the user: the program words the states and errors itself.
//!
//! A new model is a new entry in `catalog.json`; a new engine is a new `Engine` and a new `records::Recognize` in the
//! program.

pub mod download;
pub mod fillers;
pub mod store;

use serde_json::Value;

/// How a model's files are run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// tinyasr, built into the program
    TinyAsr,
    /// a NeMo transducer (encoder, decoder, joiner, tokens) run by sherpa-onnx
    NemoTransducer,
}

/// What a model can be used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Dictation,
    Records,
}

/// Who made a model (or the version Movo uses), and their role in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credit {
    pub role: Role,
    pub name: String,
    pub url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// made the model
    Author,
    /// made the model this one is trained from
    Base,
    /// trained it for a language
    Language,
    /// packed (and compressed) the files Movo downloads
    Build,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct License {
    pub name: String,
    pub url: String,
}

/// One file of a downloadable model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub url: String,
    /// the same file elsewhere, asked when `url` does not answer
    pub mirror: Option<String>,
    pub size: u64,
    /// lower-case hex
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    /// stable: settings and folders use it
    pub id: String,
    /// changes when the files change
    pub version: String,
    pub name: String,
    pub engine: Engine,
    pub tasks: Vec<Task>,
    /// ISO 639-1 codes
    pub languages: Vec<String>,
    /// shipped with the program: nothing to download or delete
    pub built_in: bool,
    pub disk_bytes: u64,
    /// the most memory it takes while it works, MB
    pub memory_mb: u64,
    /// what the program took with it on a recording of about an hour, where that is much more than `memory_mb`
    pub memory_long_mb: Option<u64>,
    /// for a model of both tasks: what the program took with it on a recording of a few minutes (`memory_mb` is dictation's)
    pub memory_records_mb: Option<u64>,
    pub license: License,
    pub credits: Vec<Credit>,
    /// changed from the model its authors published (another language, compressed)
    pub modified: bool,
    /// the files come from someone other than the model's authors
    pub third_party_build: bool,
    pub files: Vec<File>,
}

impl Model {
    pub fn does(&self, t: Task) -> bool {
        self.tasks.contains(&t)
    }
}

/// The id of the model that ships with the program and takes over whenever another one cannot be used.
pub const BUILT_IN: &str = "tinyasr";

/// The catalog compiled into the program.
pub fn all() -> &'static [Model] {
    static ALL: std::sync::OnceLock<Vec<Model>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| parse(include_str!("../catalog.json")).expect("catalog.json"))
}

/// The model `id` in the catalog.
pub fn find(id: &str) -> Option<&'static Model> {
    all().iter().find(|m| m.id == id)
}

/// Reads a catalog; every entry is checked (`check`).
pub fn parse(text: &str) -> Result<Vec<Model>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let list = v["models"].as_array().ok_or("no \"models\" list")?;
    let models: Vec<Model> = list.iter().enumerate().map(|(i, m)| model(m).map_err(|e| format!("model {i}: {e}"))).collect::<Result<_, _>>()?;
    for (i, m) in models.iter().enumerate() {
        if models[..i].iter().any(|o| o.id == m.id) {
            return Err(format!("{}: listed twice", m.id));
        }
    }
    if !models.iter().any(|m| m.id == BUILT_IN && m.built_in) {
        return Err(format!("no built-in {BUILT_IN}"));
    }
    Ok(models)
}

fn text(v: &Value, key: &str) -> Result<String, String> {
    v[key].as_str().filter(|s| !s.trim().is_empty()).map(str::to_string).ok_or(format!("no \"{key}\""))
}

fn texts(v: &Value, key: &str) -> Result<Vec<String>, String> {
    v[key].as_array().ok_or(format!("no \"{key}\" list"))?.iter().map(|x| x.as_str().map(str::to_string).ok_or(format!("\"{key}\": not text"))).collect()
}

fn number(v: &Value, key: &str) -> Result<u64, String> {
    v[key].as_u64().ok_or(format!("no \"{key}\" number"))
}

fn flag(v: &Value, key: &str) -> Result<bool, String> {
    v[key].as_bool().ok_or(format!("no \"{key}\" true/false"))
}

/// A folder or file name: letters, digits, `.`, `-`, `_`, no leading dot and no `..`.
fn plain_name(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('.') && !s.contains("..") && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn model(v: &Value) -> Result<Model, String> {
    let id = text(v, "id")?;
    if !plain_name(&id) {
        return Err(format!("{id}: not a plain name"));
    }
    let engine = match text(v, "engine")?.as_str() {
        "tinyasr" => Engine::TinyAsr,
        "nemo-transducer" => Engine::NemoTransducer,
        e => return Err(format!("{id}: unknown engine {e}")),
    };
    let tasks = texts(v, "tasks")?
        .iter()
        .map(|t| match t.as_str() {
            "dictation" => Ok(Task::Dictation),
            "records" => Ok(Task::Records),
            t => Err(format!("{id}: unknown task {t}")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if tasks.is_empty() {
        return Err(format!("{id}: no tasks"));
    }
    let languages = texts(v, "languages")?;
    if languages.is_empty() || languages.iter().any(|l| l.len() != 2 || !l.chars().all(|c| c.is_ascii_lowercase())) {
        return Err(format!("{id}: languages must be two-letter codes"));
    }
    let lic = &v["license"];
    let license = License { name: text(lic, "name")?, url: text(lic, "url")? };
    let credits = v["credits"]
        .as_array()
        .ok_or(format!("{id}: no \"credits\" list"))?
        .iter()
        .map(|c| {
            let role = match text(c, "role")?.as_str() {
                "author" => Role::Author,
                "base" => Role::Base,
                "language" => Role::Language,
                "build" => Role::Build,
                r => return Err(format!("unknown role {r}")),
            };
            Ok(Credit { role, name: text(c, "name")?, url: c["url"].as_str().map(str::to_string) })
        })
        .collect::<Result<Vec<_>, String>>()
        .map_err(|e| format!("{id}: {e}"))?;
    let files = v["files"]
        .as_array()
        .ok_or(format!("{id}: no \"files\" list"))?
        .iter()
        .map(|f| {
            let name = text(f, "name")?;
            let url = text(f, "url")?;
            let sha256 = text(f, "sha256")?.to_ascii_lowercase();
            if !plain_name(&name) {
                return Err(format!("{name}: not a plain file name"));
            }
            let mirror = f["mirror"].as_str().map(str::to_string);
            if !url.starts_with("https://") || mirror.as_ref().is_some_and(|m| !m.starts_with("https://")) {
                return Err(format!("{name}: the address must be https"));
            }
            if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(format!("{name}: sha256 must be 64 hex digits"));
            }
            let size = number(f, "size")?;
            if size == 0 {
                return Err(format!("{name}: size 0"));
            }
            Ok(File { name, url, mirror, size, sha256 })
        })
        .collect::<Result<Vec<_>, String>>()
        .map_err(|e| format!("{id}: {e}"))?;
    let built_in = flag(v, "built_in")?;
    if built_in != files.is_empty() {
        return Err(format!("{id}: a built-in model lists no files, a downloaded one lists its files"));
    }
    for (i, f) in files.iter().enumerate() {
        if files[..i].iter().any(|o| o.name.eq_ignore_ascii_case(&f.name)) {
            return Err(format!("{id}: {} listed twice", f.name));
        }
    }
    let disk_bytes = number(v, "disk_bytes")?;
    if !built_in && disk_bytes != files.iter().map(|f| f.size).sum::<u64>() {
        return Err(format!("{id}: disk_bytes is not the sum of its files"));
    }
    if engine == Engine::NemoTransducer {
        for need in ["encoder", "decoder", "joiner", "tokens"] {
            if !files.iter().any(|f| f.name.starts_with(need)) {
                return Err(format!("{id}: a transducer needs its {need} file"));
            }
        }
    }
    Ok(Model {
        version: text(v, "version")?,
        name: text(v, "name")?,
        engine,
        tasks,
        languages,
        built_in,
        disk_bytes,
        memory_mb: number(v, "memory_mb")?,
        memory_long_mb: v["memory_long_mb"].as_u64(),
        memory_records_mb: v["memory_records_mb"].as_u64(),
        license,
        credits,
        modified: flag(v, "modified")?,
        third_party_build: flag(v, "third_party_build")?,
        files,
        id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_reads_and_holds_both_models() {
        let all = all();
        let tiny = find(BUILT_IN).unwrap();
        assert!(tiny.built_in && tiny.does(Task::Dictation) && tiny.does(Task::Records) && tiny.files.is_empty());
        let p = find("parakeet-uk").unwrap();
        assert!(!p.built_in && p.does(Task::Records) && !p.does(Task::Dictation), "Parakeet is for records only");
        assert_eq!(p.engine, Engine::NemoTransducer);
        assert_eq!(p.files.len(), 4);
        assert_eq!(p.disk_bytes, 671_130_513);
        assert_eq!(p.license.name, "CC BY 4.0");
        assert!(p.modified && p.third_party_build);
        let roles: Vec<(Role, &str)> = p.credits.iter().map(|c| (c.role, c.name.as_str())).collect();
        assert_eq!(roles, [(Role::Base, "NVIDIA"), (Role::Language, "ihnatov-yuri"), (Role::Build, "byte24")]);
        assert!(p.files.iter().all(|f| f.url.contains(&p.version[..7]) && f.mirror.as_ref().unwrap().contains(&p.version)), "every file is pinned to the version");
        assert_eq!(all.len(), 2);
    }

    fn one(extra: &str) -> String {
        format!(
            r#"{{"models": [{{"id": "tinyasr", "version": "1", "name": "t", "engine": "tinyasr", "tasks": ["dictation"],
            "languages": ["uk"], "built_in": true, "disk_bytes": 1, "memory_mb": 1, "license": {{"name": "x", "url": "u"}},
            "credits": [], "modified": false, "third_party_build": false, "files": []}}{extra}]}}"#
        )
    }

    fn downloaded(id: &str, file: &str, size: u64, sha: &str, url: &str) -> String {
        format!(
            r#", {{"id": "{id}", "version": "1", "name": "n", "engine": "nemo-transducer", "tasks": ["records"],
            "languages": ["uk"], "built_in": false, "disk_bytes": {total}, "memory_mb": 1,
            "license": {{"name": "x", "url": "u"}}, "credits": [], "modified": false, "third_party_build": false,
            "files": [{{"name": "{file}", "url": "{url}", "size": {size}, "sha256": "{sha}"}},
                      {{"name": "decoder.onnx", "url": "https://h/d", "size": 1, "sha256": "{h}"}},
                      {{"name": "joiner.onnx", "url": "https://h/j", "size": 1, "sha256": "{h}"}},
                      {{"name": "tokens.txt", "url": "https://h/t", "size": 1, "sha256": "{h}"}}]}}"#,
            total = size + 3,
            h = "a".repeat(64)
        )
    }

    #[test]
    fn a_new_model_is_a_new_entry() {
        let ok = parse(&one(&downloaded("next", "encoder.onnx", 5, &"b".repeat(64), "https://h/e"))).unwrap();
        assert_eq!(ok.len(), 2);
        assert_eq!(ok[1].files[0].size, 5);
    }

    #[test]
    fn bad_entries_are_refused() {
        let sha = "b".repeat(64);
        for (bad, why) in [
            (one(&downloaded("../up", "encoder.onnx", 5, &sha, "https://h/e")), "a path in the id"),
            (one(&downloaded("m", "../encoder.onnx", 5, &sha, "https://h/e")), "a path in a file name"),
            (one(&downloaded("m", "encoder.onnx", 5, "abc", "https://h/e")), "a short checksum"),
            (one(&downloaded("m", "encoder.onnx", 5, &sha, "http://h/e")), "plain http"),
            (one(&downloaded("m", "encoder.onnx", 0, &sha, "https://h/e")), "an empty file"),
            (one(&downloaded("m", "model.onnx", 5, &sha, "https://h/e")), "a transducer without its encoder"),
            (one(&downloaded("tinyasr", "encoder.onnx", 5, &sha, "https://h/e")), "the same id twice"),
            (one("").replace("\"built_in\": true", "\"built_in\": false"), "no built-in model"),
        ] {
            assert!(parse(&bad).is_err(), "{why} was accepted");
        }
    }
}
