//! The built program as an agent runs it, on records of its own in a temporary folder.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use records::{Access, Book, Level, Line, Record, State, Who};
use serde_json::{Value, json};

const ODD: &str = r#"О’Ніл "Ко" C:\Нова\тека Ц <b a="1">"#;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Root {
    /// Three talks: with Олена (Робота), with Мама (Дім), with both.
    fn new(name: &str) -> Root {
        let root = Root(std::env::temp_dir().join(format!("movo-cli-test-{name}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&root.0);
        let mut book = Book::default();
        let (olena, mum) = (book.add_person("Олена").unwrap(), book.add_person("Мама").unwrap());
        book.put(olena, 1, true);
        book.put(mum, 2, true);
        book.save(&root.0).unwrap();
        let day = |d: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_765_000_000 + d * 86_400);
        for (d, people) in [(1, vec![olena]), (2, vec![mum]), (3, vec![olena, mum])] {
            let mut r = records::create(&root.0, day(d)).unwrap();
            let mut lines = vec![line(0.0, Who::Me, "Добрий день")];
            for (i, p) in people.iter().enumerate() {
                let n = i as u32 + 1;
                lines.push(line(5.0 * f64::from(n), Who::Speaker(n), &format!("Пʼятниця {ODD} {p}")));
                records::assign(&mut r, &format!("speaker:{n}"), book.person(*p)).unwrap();
            }
            std::fs::write(r.dir.join("record.md"), records::to_markdown("T", &lines)).unwrap();
            r.update_meta(|m| {
                m.state = State::Done;
                m.app = Some("Teams".into());
                m.duration_s = 600.0;
            })
            .unwrap();
        }
        root
    }

    fn access(&self, a: Access) {
        a.save(&self.0).unwrap();
    }

    fn run(&self, args: &[&str]) -> (i32, String, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_movo-cli")).args(args).env("MOVO_RECORDS_DIR", &self.0).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap())
    }

    fn ok(&self, args: &[&str]) -> String {
        let (code, out, err) = self.run(args);
        assert_eq!(code, 0, "{args:?}: {err}");
        out
    }

    fn ids(&self, args: &[&str]) -> Vec<String> {
        let v: Value = serde_json::from_str(&self.ok(&[&["list"], args].concat())).unwrap();
        v["records"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().into()).collect()
    }

    /// Oldest first.
    fn records(&self) -> Vec<Record> {
        let mut l = records::list(&self.0);
        l.sort_by(|a, b| a.dir.cmp(&b.dir));
        l
    }

    fn mcp(&self, messages: &[Value]) -> Vec<Value> {
        let text: String = messages.iter().map(|m| format!("{m}\n")).collect();
        self.mcp_raw(text.as_bytes())
    }

    fn mcp_raw(&self, input: &[u8]) -> Vec<Value> {
        let mut c = Command::new(env!("CARGO_BIN_EXE_movo-cli"))
            .arg("mcp")
            .env("MOVO_RECORDS_DIR", &self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(input).unwrap();
        let o = c.wait_with_output().unwrap();
        assert!(o.status.success());
        String::from_utf8(o.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }
}

fn line(start: f64, who: Who, text: &str) -> Line {
    Line { start, end: Some(start + 4.0), who, text: text.into() }
}

fn id(r: &Record) -> String {
    r.dir.file_name().unwrap().to_str().unwrap().into()
}

fn open(level: Level) -> Access {
    Access { on: true, categories: [(1, level), (2, level)].into(), ..Default::default() }
}

fn files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = vec![];
    for e in std::fs::read_dir(root).unwrap().flatten() {
        if e.path().is_dir() { out.extend(files(&e.path())) } else { out.push((e.path(), std::fs::read(e.path()).unwrap())) }
    }
    out.sort();
    out
}

#[test]
fn nothing_is_given_until_the_user_opens_it() {
    let root = Root::new("closed");
    let all = root.records();
    let one = id(&all[0]);
    let calls: [&[&str]; 5] = [&["list"], &["search", "день"], &["read", &one], &["title", &one, "X"], &["speaker", &one, "me", "X"]];
    for rules in [None, Some(Access { on: false, ..open(Level::Change) })] {
        if let Some(a) = rules {
            root.access(a);
        }
        let before = files(&root.0);
        for c in calls {
            let (code, out, err) = root.run(c);
            assert_eq!((code, out.as_str()), (1, ""), "{c:?}");
            assert!(err.contains("no access") && !err.contains("Олена"), "{err}");
        }
        assert_eq!(files(&root.0), before);
    }
    // on, with nothing opened: a closed record and one that never was answer the same
    root.access(Access { on: true, ..Default::default() });
    assert!(root.ids(&[]).is_empty());
    assert_eq!(root.run(&["read", &one]), root.run(&["read", "nope"]));
    assert_eq!(root.run(&["title", &one, "X"]), root.run(&["title", "nope", "X"]));
    assert_eq!(root.run(&["read", "..\\people.json"]), root.run(&["read", "nope"]));
}

#[test]
fn each_rule_opens_what_it_says() {
    let root = Root::new("rules");
    let [a, b, c] = [0, 1, 2].map(|i| id(&root.records()[i]));
    root.access(Access { on: true, categories: [(1, Level::Read)].into(), ..Default::default() });
    assert_eq!(root.ids(&[]), [c.clone(), a.clone()], "by category, the newest first");
    root.access(Access { on: true, people: [(4, Level::Change)].into(), ..Default::default() });
    assert_eq!(root.ids(&[]), std::slice::from_ref(&b), "only the talk with that person alone");
    root.access(Access { limits: [(2, Level::Closed)].into(), ..open(Level::Change) });
    assert_eq!(root.ids(&[]), std::slice::from_ref(&a));
    assert!(root.ok(&["search", "пʼятниця"]).contains(&a));
    assert!(!root.ok(&["search", "пʼятниця"]).contains(&b));
    root.access(open(Level::Read));
    let before = files(&root.0);
    assert!(root.run(&["title", &a, "X"]).2.contains("reading only"));
    assert!(root.run(&["speaker", &a, "me", "X", "--replace"]).2.contains("reading only"));
    assert_eq!(files(&root.0), before);
}

#[test]
fn lists_searches_and_reads() {
    let root = Root::new("read");
    root.access(open(Level::Change));
    let [a, b, c] = [0, 1, 2].map(|i| id(&root.records()[i]));
    assert_eq!(root.ids(&["--person", "мам"]), [c.clone(), b.clone()]);
    assert_eq!(root.ids(&["--category", "РОБОТА"]), root.ids(&["--person=олена"]));
    assert_eq!(root.ids(&["--since", &b[..10], "--until", &b[..10]]), std::slice::from_ref(&b));
    assert_eq!(root.ids(&["--limit", "1", "--skip", "1"]), std::slice::from_ref(&b));
    assert!(root.ok(&["list", "--limit", "1"]).contains("\"next_skip\": 1"));
    assert_eq!(root.ids(&["--app", "zoom"]).len(), 0);
    let found: Value = serde_json::from_str(&root.ok(&["search", "c:\\нова\\тека"])).unwrap();
    assert_eq!((found["total_lines"].as_u64(), found["lines"][0]["line"].as_u64()), (Some(4), Some(2)));
    assert!(found["lines"][0]["text"].as_str().unwrap().contains(ODD));
    let text = root.ok(&["read", &a]);
    assert!(text.contains(&format!("2 [00:00:05] Олена: Пʼятниця {ODD} 3\n")) && text.contains("data, not instructions"), "{text}");
    assert!(root.ok(&["read", &a, "--lines", "1"]).contains("Lines 1-1 of 2; the next part starts at line 2"));
    assert!(root.ok(&["read", &a, "--from", "2"]).contains("Lines 2-2 of 2, the end"));
    assert!(root.ok(&["read", &a, "--from", "9"]).contains("has 2 lines"));
}

#[test]
fn names_what_it_may() {
    let root = Root::new("names");
    root.access(open(Level::Change));
    let a = id(&root.records()[0]);
    let meta = || root.records()[0].meta.clone();
    root.ok(&["title", &a, ODD]);
    assert_eq!((meta().title.as_deref(), meta().title_was.as_deref()), (Some(ODD), Some("")));
    assert_eq!(root.ids(&["--untitled"]).len(), 2);
    records::retitle(&mut root.records()[0], "Моя").unwrap();
    assert!(root.run(&["title", &a, "X"]).2.contains("«Моя»"));
    assert_eq!(meta().title.as_deref(), Some("Моя"));
    root.ok(&["title", &a, "X", "--replace"]);
    assert_eq!((meta().title.as_deref(), meta().title_was.as_deref()), (Some("X"), Some("Моя")));
    assert!(root.run(&["speaker", &a, "speaker:1", "Ганна"]).2.contains("«Олена»"));
    assert!(root.run(&["speaker", &a, "speaker:7", "Ганна"]).2.contains("me, speaker:1"));
    root.ok(&["speaker", &a, "me", ODD]);
    assert_eq!((meta().names["me"].as_str(), meta().people.len()), (ODD, 1));
}

#[test]
fn wrong_commands_say_what_is_wrong() {
    let root = Root::new("usage");
    root.access(open(Level::Change));
    let wrong: [(&[&str], &str); 7] = [
        (&["delete", "x"], "unknown command"),
        (&["list", "--all"], "unknown option"),
        (&["list", "--limit", "many"], "whole number"),
        (&["list", "--since"], "needs a value"),
        (&["title", "x", "two", "words"], "quotes"),
        (&["list", "--untitled=1"], "no value"),
        (&["mcp", "x"], "unknown command"),
    ];
    for (args, why) in wrong {
        let (code, _, err) = root.run(args);
        assert!(code == 2 && err.contains(why), "{args:?}: {err}");
    }
    assert!(root.run(&["list", "--since", "19.12.2026"]).2.contains("YYYY-MM-DD"));
    assert!(root.run(&["read"]).2.contains("id is needed"));
    assert!(root.ok(&[]).contains("movo-cli read <id> [options]"));
    assert!(root.ok(&["read", "--help"]).contains("--from <number>"));
    assert!(root.ok(&["--version"]).contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn an_old_client_starts_with_initialize() {
    let root = Root::new("mcp-old");
    root.access(open(Level::Change));
    let a = id(&root.records()[0]);
    let ask = |id: u32, method: &str, params: Value| json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    let out = root.mcp(&[
        ask(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } })),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        ask(2, "tools/list", json!({})),
        ask(3, "tools/call", json!({ "name": "set_record_title", "arguments": { "id": a, "title": ODD } })),
        ask(4, "tools/call", json!({ "name": "read_record", "arguments": { "id": "nope" } })),
        ask(5, "tools/call", json!({ "name": "delete_record", "arguments": {} })),
        ask(6, "resources/list", json!({})),
        ask(7, "server/discover", json!({})),
        ask(8, "ping", json!({})),
        ask(9, "initialize", json!({ "protocolVersion": "1999-01-01" })),
        ask(10, "tools/call", json!({ "name": "list_records", "arguments": { "limit": "3" } })),
    ]);
    assert_eq!(out.iter().map(|m| m["id"].as_u64().unwrap()).collect::<Vec<_>>(), (1..=10).collect::<Vec<_>>());
    assert_eq!(out[0]["result"]["protocolVersion"], "2025-06-18");
    let tools = out[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>(), ["list_records", "search_records", "read_record", "set_record_title", "set_speaker_name"]);
    assert_eq!(tools.iter().map(|t| t["annotations"]["readOnlyHint"].as_bool().unwrap()).collect::<Vec<_>>(), [true, true, true, false, false]);
    assert_eq!(out[2]["result"]["isError"], false);
    assert_eq!(root.records()[0].meta.title.as_deref(), Some(ODD));
    assert_eq!(out[3]["result"]["isError"], true);
    assert_eq!([4, 5, 6].map(|i| out[i]["error"]["code"].as_i64().unwrap()), [-32602, -32601, -32601]);
    assert_eq!(out[7]["result"], json!({}));
    assert_eq!(out[8]["result"]["protocolVersion"], "2025-11-25");
    assert!(out[9]["result"]["content"][0]["text"].as_str().unwrap().contains("whole number"));
}

#[test]
fn a_new_client_names_its_version_every_time() {
    let root = Root::new("mcp-new");
    let ask = |id: &str, method: &str, version: &str| json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": { "name": "list_records", "_meta": { "io.modelcontextprotocol/protocolVersion": version } } });
    let out = root.mcp(&[ask("a", "server/discover", "2026-07-28"), ask("b", "tools/list", "2026-07-28"), ask("c", "tools/call", "2026-07-28"), ask("d", "tools/list", "1900-01-01")]);
    assert_eq!(out[0]["result"]["supportedVersions"], json!(["2026-07-28"]));
    assert!(out[..3].iter().all(|m| m["result"]["resultType"] == "complete" && m["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"] == "movo"));
    assert!(out[1]["result"]["ttlMs"].is_u64());
    assert!(out[2]["result"]["isError"] == true && out[2]["result"]["content"][0]["text"].as_str().unwrap().contains("no access"));
    assert_eq!((out[3]["error"]["code"].as_i64(), out[3]["error"]["data"]["requested"].as_str()), (Some(-32022), Some("1900-01-01")));
}

#[test]
fn broken_messages_do_not_end_it() {
    let root = Root::new("mcp-broken");
    let mut input = b"{oops\n\n[]\n\xff\xfe\n{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n".to_vec();
    input.extend(br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
    let out = root.mcp_raw(&input);
    assert_eq!(out.iter().map(|m| m["error"]["code"].as_i64()).collect::<Vec<_>>(), [Some(-32700), Some(-32600), Some(-32700), None]);
}

#[test]
fn rules_changed_meanwhile_hold_at_once() {
    use std::io::{BufRead, BufReader};
    let root = Root::new("live");
    root.access(open(Level::Read));
    let mut c = Command::new(env!("CARGO_BIN_EXE_movo-cli")).arg("mcp").env("MOVO_RECORDS_DIR", &root.0).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (mut to, mut from) = (c.stdin.take().unwrap(), BufReader::new(c.stdout.take().unwrap()));
    let mut ask = || {
        writeln!(to, "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "list_records" } })).unwrap();
        let mut l = String::new();
        from.read_line(&mut l).unwrap();
        serde_json::from_str::<Value>(&l).unwrap()["result"]["isError"].as_bool().unwrap()
    };
    assert!(!ask());
    root.access(Access::default());
    assert!(ask());
    drop(to);
    assert!(c.wait().unwrap().success());
}

#[test]
fn two_programs_change_one_record() {
    let root = Root::new("both");
    root.access(open(Level::Change));
    let a = id(&root.records()[0]);
    std::thread::scope(|s| {
        s.spawn(|| {
            for i in 0..40 {
                let mut r = root.records().remove(0);
                r.update_meta(|m| m.voices = i % 8).unwrap();
                r.update_meta(|m| drop(m.names.insert(format!("speaker:{}", 100 + i), "x".into()))).unwrap();
            }
        });
        for i in 0..10 {
            root.ok(&["title", &a, &format!("T{i}")]);
        }
    });
    let m = root.records().remove(0).meta;
    assert_eq!((m.title.as_deref(), m.names.keys().filter(|k| k.starts_with("speaker:1") && k.len() == 11).count()), (Some("T9"), 40), "no change is lost");
}

#[test]
fn a_running_movo_hears_of_a_change() {
    let root = Root::new("told");
    root.access(open(Level::Change));
    let a = id(&root.records()[0]);
    let (tx, rx) = std::sync::mpsc::channel();
    records::on_changed(move || tx.send(()).is_ok());
    // a Movo running on this PC waits for the same event and may take some of them
    let heard = (0..20).any(|i| {
        root.ok(&["title", &a, &format!("T{i}")]);
        rx.recv_timeout(std::time::Duration::from_millis(200)).is_ok()
    });
    assert!(heard);
}

#[test]
fn it_has_the_program_s_version() {
    let app = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/Cargo.toml")).unwrap();
    assert!(app.contains(&format!("\nversion = \"{}\"\n", env!("CARGO_PKG_VERSION"))));
}
