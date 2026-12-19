//! movo-cli: the recorded conversations the user opened to agents, as commands and as an MCP server (`movo-cli mcp`).
//! Works on the files; Movo need not run.

mod mcp;
mod tools;

use std::io::Write;
use std::process::ExitCode;

use serde_json::{Map, Value};
use tools::{Kind, TOOLS, Tool};

fn main() -> ExitCode {
    texts::set(texts::windows());
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    match args.first().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => say(&help()),
        Some("--version" | "-V") => say(&format!("movo-cli {}\n", env!("CARGO_PKG_VERSION"))),
        Some("mcp") if args.len() == 1 => match mcp::serve(&records::root(), std::io::stdin().lock(), std::io::stdout().lock()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(1, &e.to_string()),
        },
        Some(c) => match TOOLS.iter().find(|t| t.command == c) {
            None => fail(2, &format!("unknown command: {c}\n\n{}", help())),
            Some(t) if args[1..].iter().any(|a| a == "--help" || a == "-h") => say(&usage(t)),
            Some(t) => match parse(t, &args[1..]) {
                Err(e) => fail(2, &format!("{e}\n\n{}", usage(t))),
                Ok(given) => match tools::call(&records::root(), t, &given) {
                    Ok(text) => say(&text),
                    Err(e) => fail(1, &e),
                },
            },
        },
    }
}

/// A reader that closed its end (`| head`) is no failure.
fn say(text: &str) -> ExitCode {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes());
    if !text.ends_with('\n') {
        let _ = out.write_all(b"\n");
    }
    ExitCode::SUCCESS
}

fn fail(code: u8, text: &str) -> ExitCode {
    let _ = writeln!(std::io::stderr(), "{text}");
    ExitCode::from(code)
}

/// `args` of a command as the tool takes them: what is needed by its place, the rest as `--name value`.
fn parse(tool: &Tool, args: &[String]) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let mut places = tool.params.iter().filter(|p| p.required);
    let mut args = args.iter();
    let mut only_places = false;
    while let Some(a) = args.next() {
        if a == "--" && !only_places {
            only_places = true;
            continue;
        }
        let Some(option) = a.strip_prefix("--").filter(|_| !only_places) else {
            let p = places.next().ok_or_else(|| format!("too many arguments: {a} (put text with spaces in quotes)"))?;
            out.insert(p.name.into(), a.as_str().into());
            continue;
        };
        let (name, with) = option.split_once('=').map_or((option, None), |(n, v)| (n, Some(v.to_string())));
        let p = tool.params.iter().find(|p| p.name == name && !p.required).ok_or_else(|| format!("unknown option: --{name}"))?;
        let value = match p.kind {
            Kind::Flag if with.is_some() => return Err(format!("--{name} takes no value")),
            Kind::Flag => true.into(),
            kind => {
                let v = with.or_else(|| args.next().cloned()).ok_or_else(|| format!("--{name} needs a value"))?;
                if kind == Kind::Number { v.parse::<u64>().map_err(|_| format!("--{name} must be a whole number"))?.into() } else { v.into() }
            }
        };
        out.insert(name.into(), value);
    }
    Ok(out)
}

fn help() -> String {
    let mut s = String::from("movo-cli: the conversations recorded by Movo that you opened to agents\n\n");
    for t in TOOLS {
        s += &format!("  {}\n", line(t));
    }
    s += "  movo-cli mcp\n\n  movo-cli <command> --help    what it does and its options\n  movo-cli mcp                 an MCP server over stdin and stdout, for agents\n\nWhich records are open is chosen in Movo, section «Агенти» (Agents).\n";
    s
}

fn line(t: &Tool) -> String {
    let places: String = t.params.iter().filter(|p| p.required).map(|p| format!(" <{}>", p.name)).collect();
    format!("movo-cli {}{places}{}", t.command, if t.params.iter().any(|p| !p.required) { " [options]" } else { "" })
}

fn usage(t: &Tool) -> String {
    let mut s = format!("{}\n\n{}\n\n", line(t), t.about);
    for p in t.params {
        let name = match (p.required, p.kind) {
            (true, _) => format!("<{}>", p.name),
            (_, Kind::Flag) => format!("--{}", p.name),
            (_, Kind::Number) => format!("--{} <number>", p.name),
            (_, Kind::Date) => format!("--{} <date>", p.name),
            (_, Kind::Text) => format!("--{} <text>", p.name),
        };
        s += &format!("  {name:<20} {}\n", p.about);
    }
    s
}
