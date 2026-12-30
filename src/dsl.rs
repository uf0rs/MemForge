//! **MemForge DSL** - the informal command language.
//!
//! Commands read like a human talking to the tool, in English or Russian:
//!
//! ```text
//! grab 1234 regions exec -> "C:\out\app.mfdp"
//! схвати 1234 все -> "dump.mfdp"
//! где 1234
//! hunt 1234 48 8B ?? 40
//! найди 1234 "password"
//! sniff "dump.mfdp"
//! twin a.mfdp vs b.mfdp
//! hash out.mfdp
//! кто я
//! lang ru
//! ```
//!
//! The parser is hand-rolled: tokenize (quote aware), match the verb against
//! an alias table (both languages), then parse the arguments for that verb.

use crate::config::Lang;
use crate::dumper::RegionFilter;

/// What to scan during a `hunt` command.
#[derive(Debug, Clone)]
pub enum HuntTarget {
    /// Live process memory.
    Process(u32),
    /// An MFDP dump (virtual addresses preserved).
    Dump(String),
    /// A raw file (file offsets).
    Raw(String),
}

/// Everything the DSL can ask the application to do.
///
/// Implemented by the TUI [`crate::app::App`] and by the CLI host, so the
/// same language works in both modes.
pub trait DslHost {
    fn dsl_list_procs(&mut self) -> Result<String, String>;
    fn dsl_list_regions(&mut self, pid: u32) -> Result<String, String>;
    fn dsl_grab(
        &mut self,
        pid: u32,
        filter: RegionFilter,
        out: Option<String>,
    ) -> Result<String, String>;
    fn dsl_peek(&mut self, pid: u32, addr: u64, len: usize) -> Result<String, String>;
    fn dsl_hunt(&mut self, target: HuntTarget, pattern: &str) -> Result<String, String>;
    fn dsl_sniff(&mut self, path: &str) -> Result<String, String>;
    fn dsl_twin(&mut self, a: &str, b: &str) -> Result<String, String>;
    fn dsl_hash(&mut self, path: &str) -> Result<String, String>;
    fn dsl_status(&self) -> String;
    fn dsl_sys(&self) -> String;
    fn dsl_lang(&mut self, lang: Lang) -> Result<String, String>;
    fn dsl_export(&mut self, what: &str, path: &str, fmt: &str) -> Result<String, String>;
    fn dsl_forget(&mut self) -> Result<String, String>;
    fn dsl_clear(&mut self);
    fn dsl_help(&self) -> String;
    fn dsl_quit(&mut self) {}
}

// --- tokenizer ------------------------------------------------------------

/// Split on whitespace, keeping `"quoted strings"` together.
pub fn tokenize(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if in_quotes {
                    out.push(std::mem::take(&mut cur));
                    in_quotes = false;
                } else {
                    in_quotes = true;
                }
            }
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            '\\' if in_quotes => {
                if let Some(&n) = chars.peek() {
                    if n == '"' {
                        cur.push('"');
                        chars.next();
                    } else {
                        cur.push('\\');
                    }
                } else {
                    cur.push('\\');
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

// --- aliases --------------------------------------------------------------

fn alias_verb(tokens: &[String]) -> Option<&'static str> {
    let first = tokens.first()?.to_lowercase();
    let second = tokens.get(1).map(|s| s.to_lowercase());
    let pair = second.as_deref().map(|s| format!("{first} {s}"));

    // Multi-word aliases first.
    match pair.as_deref() {
        Some("что умеешь") | Some("что ты умеешь") | Some("кто я") | Some("am i") => {
            return Some(if first == "кто" { "who" } else { "help" })
        }
        _ => {}
    }
    if first == "кто" || first == "who" {
        return Some("who");
    }

    match first.as_str() {
        // help
        "help" | "h" | "?" | "помощь" | "помоги" | "хелп" | "подскажи" => Some("help"),
        // list
        "list" | "ls" | "procs" | "processes" | "покажи" | "покаж" | "процессы" | "лист"
        | "список" => Some("list"),
        // whoami (slash-style spelling)
        "whoami" => Some("who"),
        // where
        "where" | "где" | "регионы" | "реги" => Some("where"),
        // grab
        "grab" | "dump" | "take" | "схвати" | "дампуй" | "дамп" | "выгрузи" | "возьми"
        | "скинь" => Some("grab"),
        // peek
        "peek" | "read" | "глянь" | "погляди" | "прочитай" | "посмотри" | "открой" => Some("peek"),
        // hunt
        "hunt" | "find" | "search" | "scan" | "найди" | "ищи" | "поищи" | "поиск" => Some("hunt"),
        // sniff
        "sniff" | "analyze" | "analyse" | "обнюхай" | "проанализируй" | "анализ" | "изучи"
        | "исследуй" => Some("sniff"),
        // twin
        "twin" | "compare" | "diff" | "сравни" | "диф" | "разница" => Some("twin"),
        // hash
        "hash" | "sha" | "checksum" | "хэш" | "хеш" | "целостность" => Some("hash"),
        // sys
        "sys" | "system" | "инфо" | "система" | "сведения" | "системная" => Some("sys"),
        // lang
        "lang" | "language" | "язык" | "языки" => Some("lang"),
        // clear
        "clear" | "cls" | "очисти" | "очистить" | "сброс" => Some("clear"),
        // export
        "export" | "save" | "экспорт" | "сохрани" | "выгрузи-в-файл" => Some("export"),
        // forget
        "forget" | "забудь" | "забыл" => Some("forget"),
        // quit
        "quit" | "exit" | "выход" | "закрой" | "хватит" => Some("quit"),
        // friendly no-ops
        "thanks" | "спасибо" | "мерси" | "coffee" | "кофе" | "cheers" => Some("kindness"),
        _ => None,
    }
}

// --- argument helpers -----------------------------------------------------

fn parse_pid(tok: &str) -> Result<u32, String> {
    match tok.to_lowercase().as_str() {
        "me" | "self" | "я" | "себя" | "сам" => Ok(std::process::id()),
        _ => tok
            .parse::<u32>()
            .map_err(|_| format!("'{tok}' is not a pid (use a number or `me`)")),
    }
}

fn parse_addr(tok: &str) -> Result<u64, String> {
    let t = tok.trim().trim_start_matches('$');
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).map_err(|_| format!("bad address '{tok}'"));
    }
    if t.chars().any(|c| matches!(c, 'a'..='f' | 'A'..='F')) {
        return u64::from_str_radix(t, 16).map_err(|_| format!("bad address '{tok}'"));
    }
    t.parse::<u64>()
        .map_err(|_| format!("bad address '{tok}' (try 0x7ff60000)"))
}

fn filter_from_label(s: &str) -> Option<RegionFilter> {
    match s.to_lowercase().as_str() {
        "all" | "все" | "всё" | "любые" => Some(RegionFilter::All),
        "private" | "приват" | "анон" | "anon" | "anonymous" => Some(RegionFilter::Private),
        "exec" | "x" | "исполняемые" | "код" => Some(RegionFilter::Executable),
        "rw" | "write" | "запись" | "записываемые" => Some(RegionFilter::Writable),
        "image" | "образ" | "модули" => Some(RegionFilter::Image),
        _ => RegionFilter::from_label(s),
    }
}

fn is_filter_label(s: &str) -> bool {
    filter_from_label(s).is_some()
}

// --- the runner -----------------------------------------------------------

/// Execute one DSL line. Returns the (possibly multi-line) reply.
///
/// A leading `/` is accepted as well (`/grab 1234 -> out.mfdp`), so the
/// completion list shown by the console maps 1:1 to real commands.
pub fn run(host: &mut dyn DslHost, input: &str) -> Result<String, String> {
    let line = input.trim();
    let line = match line.strip_prefix('/') {
        Some(rest) => rest.trim(),
        None => line,
    };
    if line.is_empty() {
        return Err("say something - try `help` or start with `/` to pick a command".into());
    }
    let tokens = tokenize(line);
    if tokens.is_empty() {
        return Err("say something - try `help`".into());
    }
    let verb = match alias_verb(&tokens) {
        Some(v) => v,
        None => {
            return Err(format!(
                "i have no idea what '{}' means - try `help` (or `помощи`)",
                tokens[0]
            ))
        }
    };
    let args = &tokens[1..];

    match verb {
        "help" => Ok(host.dsl_help()),
        "sys" => Ok(host.dsl_sys()),
        "who" => Ok(host.dsl_status()),
        "clear" => {
            host.dsl_clear();
            Ok(String::new())
        }
        "kindness" => Ok(match tokens[0].to_lowercase().as_str() {
            "coffee" | "кофе" => "fresh dump-o-ccino served. now go find some bytes.".into(),
            "спасибо" | "мерси" | "thanks" => "any time. type `help` when you need me.".into(),
            _ => "cheers!".into(),
        }),
        "quit" => {
            host.dsl_quit();
            Ok("bye - dumping dreams until next time.".into())
        }
        "lang" => {
            let code = args
                .first()
                .ok_or_else(|| "usage: lang <ru|en|fr>".to_string())?;
            let lang = Lang::from_code(code)
                .ok_or_else(|| format!("unknown language '{code}' (ru, en, fr)"))?;
            host.dsl_lang(lang)
        }
        "forget" => host.dsl_forget(),
        "list" => {
            let what = args.first().map(|s| s.to_lowercase()).unwrap_or_default();
            match what.as_str() {
                "regions" | "регионы" | "реги" | "map" | "карта" => {
                    let pid_tok = args
                        .get(1)
                        .ok_or_else(|| "usage: list regions <pid>".to_string())?;
                    let pid = parse_pid(pid_tok)?;
                    host.dsl_list_regions(pid)
                }
                "" | "procs" | "processes" | "процессы" | "проц" => host.dsl_list_procs(),
                other => Err(format!(
                    "list what? try `list procs` or `list regions <pid>` (got '{other}')"
                )),
            }
        }
        "where" => {
            let pid_tok = args
                .first()
                .ok_or_else(|| "usage: where <pid> - which memory belongs to whom".to_string())?;
            let pid = parse_pid(pid_tok)?;
            host.dsl_list_regions(pid)
        }
        "grab" => parse_grab(args, host),
        "peek" => parse_peek(args, host),
        "hunt" => parse_hunt(args, host),
        "sniff" => {
            let path = args
                .first()
                .ok_or_else(|| "usage: sniff <dump.mfdp>".to_string())?;
            host.dsl_sniff(path)
        }
        "twin" => parse_twin(args, host),
        "hash" => {
            let path = args
                .first()
                .ok_or_else(|| "usage: hash <file>".to_string())?;
            host.dsl_hash(path)
        }
        "export" => parse_export(args, host),
        _ => Err("unhandled verb - this is a bug, try `help`".into()),
    }
}

/// `grab <pid> [regions <filter>] [-> | to | в] <path>`
fn parse_grab(args: &[String], host: &mut dyn DslHost) -> Result<String, String> {
    if args.is_empty() {
        return Err(
            "usage: grab <pid> [regions <all|private|exec|rw|image>] [-> \"file.mfdp\"]".into(),
        );
    }
    let pid = parse_pid(&args[0])?;
    let mut filter = RegionFilter::All;
    let mut out: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        let tok = args[i].to_lowercase();
        match tok.as_str() {
            "regions" | "регион" | "регионы" | "filter" | "где" => {
                if let Some(next) = args.get(i + 1) {
                    filter = filter_from_label(next).ok_or_else(|| {
                        format!("unknown filter '{next}' (all, private, exec, rw, image)")
                    })?;
                    i += 2;
                } else {
                    return Err("regions needs a filter: all, private, exec, rw, image".into());
                }
            }
            "->" | "=>" | "to" | "в" | "in" => {
                if let Some(path) = args.get(i + 1) {
                    out = Some(path.clone());
                    i += 2;
                } else {
                    return Err("missing file path after '->'".into());
                }
            }
            _ => {
                // Bare path without arrow.
                if out.is_none()
                    && (args[i].contains('.') || args[i].contains('/') || args[i].contains('\\'))
                {
                    out = Some(args[i].clone());
                }
                i += 1;
            }
        }
    }
    host.dsl_grab(pid, filter, out)
}

/// `peek <pid> @ <addr> [len <n>]` / `peek <pid> <addr> [n]`
fn parse_peek(args: &[String], host: &mut dyn DslHost) -> Result<String, String> {
    if args.len() < 2 {
        return Err("usage: peek <pid> @ 0x7ff60000 [len 64]".into());
    }
    let pid = parse_pid(&args[0])?;
    let mut idx = 1;
    if args[idx] == "@" || args[idx] == "at" || args[idx] == "на" {
        idx += 1;
    }
    let addr = args.get(idx).ok_or("missing address")?;
    let addr = parse_addr(addr)?;
    idx += 1;
    let mut len = 64usize;
    while idx < args.len() {
        match args[idx].to_lowercase().as_str() {
            "len" | "size" | "байт" | "размер" | "сколько" => {
                let v = args.get(idx + 1).ok_or("len needs a number")?;
                len = v.parse().map_err(|_| format!("'{v}' is not a number"))?;
                idx += 2;
            }
            _ => {
                // Bare number at the end = length.
                if let Ok(v) = args[idx].parse::<usize>() {
                    len = v;
                }
                idx += 1;
            }
        }
    }
    if len == 0 || len > 64 * 1024 {
        return Err("len must be between 1 and 65536".into());
    }
    host.dsl_peek(pid, addr, len)
}

/// `hunt <pid> [in <filter>] <pattern...>` or `hunt file:<path> <pattern...>`
fn parse_hunt(args: &[String], host: &mut dyn DslHost) -> Result<String, String> {
    if args.len() < 2 {
        return Err(
            "usage: hunt <pid> 48 8B ?? 40   |   hunt file:dump.mfdp \"secret\"".into(),
        );
    }
    let target_tok = &args[0];
    let (target, rest_start) = if let Some(path) = target_tok.strip_prefix("file:") {
        (HuntTarget::Dump(path.to_string()), 1)
    } else if target_tok.to_lowercase() == "file"
        || target_tok.to_lowercase() == "файл"
        || target_tok.to_lowercase() == "dump"
        || target_tok.to_lowercase() == "дамп"
    {
        // `hunt file <path> <pattern...>`
        let path = args.get(1).ok_or("hunt file needs a path")?;
        (HuntTarget::Dump(path.clone()), 2)
    } else if target_tok.to_lowercase() == "raw" {
        let path = args.get(1).ok_or("hunt raw needs a path")?;
        (HuntTarget::Raw(path.clone()), 2)
    } else if target_tok.chars().all(|c| c.is_ascii_digit())
        || matches!(target_tok.to_lowercase().as_str(), "me" | "self" | "я")
    {
        (HuntTarget::Process(parse_pid(target_tok)?), 1)
    } else if target_tok.contains('.') || target_tok.contains('\\') || target_tok.contains('/') {
        (HuntTarget::Dump(target_tok.clone()), 1)
    } else {
        return Err(format!(
            "hunt target '{target_tok}' should be a pid, `file:<path>` or `raw:<path>`"
        ));
    };

    // Optional `in <filter>` / `в <filter>` scope (live processes only).
    let mut end = args.len();
    let mut i = rest_start;
    while i + 1 < args.len() {
        let t = args[i].to_lowercase();
        if (t == "in" || t == "в" || t == "scope") && is_filter_label(&args[i + 1]) {
            end = i;
            break;
        }
        i += 1;
    }
    let pat_tokens = &args[rest_start..end];
    if pat_tokens.is_empty() {
        return Err("hunt needs a pattern, e.g. `48 8B ?? 40` or `\"password\"`".into());
    }
    let pattern = pat_tokens.join(" ");
    host.dsl_hunt(target, &pattern)
}

/// `twin <a> [vs|и|против] <b>`
fn parse_twin(args: &[String], host: &mut dyn DslHost) -> Result<String, String> {
    let rest: Vec<&String> = args
        .iter()
        .filter(|t| {
            let l = t.to_lowercase();
            !(l == "vs" || l == "и" || l == "с" || l == "против" || l == "versus")
        })
        .collect();
    if rest.len() != 2 {
        return Err("usage: twin first.mfdp vs second.mfdp".into());
    }
    host.dsl_twin(rest[0], rest[1])
}

/// `export <analysis|compare|search> [to] <path> [as <json|csv|md|txt>]`
fn parse_export(args: &[String], host: &mut dyn DslHost) -> Result<String, String> {
    if args.len() < 2 {
        return Err("usage: export analysis report.json as json".into());
    }
    let what = args[0].to_lowercase();
    let skip_sep = matches!(
        args.get(1).map(|s| s.to_lowercase()).as_deref(),
        Some("to") | Some("в") | Some("as") | Some("как")
    );
    let path_idx = if skip_sep { 2 } else { 1 };
    let path = args
        .get(path_idx)
        .ok_or_else(|| "export needs an output path".to_string())?;
    let mut fmt = String::new();
    if let Some(next) = args.get(path_idx + 1) {
        let l = next.to_lowercase();
        if l == "as" || l == "как" {
            fmt = args
                .get(path_idx + 2)
                .cloned()
                .ok_or_else(|| "as needs a format (json, csv, md, txt)".to_string())?;
        } else if matches!(l.as_str(), "json" | "csv" | "md" | "txt" | "markdown") {
            fmt = l;
        }
    }
    if fmt.is_empty() {
        fmt = match path.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
            "json" => "json".into(),
            "csv" => "csv".into(),
            "md" | "markdown" => "md".into(),
            _ => "json".into(),
        };
    }
    host.dsl_export(&what, path, &fmt)
}

/// Built-in help text (English; the TUI prepends localized hints).
pub fn help_text() -> &'static str {
    "MEMFORGE DSL - talk to the dumper like to a friend\n\
     \n\
     list / покажи [procs|regions <pid>]         who am i / кто я      sys / система\n\
     where <pid> / где <pid>                     lang ru|en|fr / язык  clear / очисти\n\
     grab <pid> [regions <filter>] [-> file] / схвати ...\n\
     peek <pid> @ 0xADDR [len N] / глянь ...\n\
     hunt <pid> <pattern> / найди ...            hunt file:x.mfdp <pattern>\n\
     sniff <dump.mfdp> / обнюхай ...             twin <a> vs <b> / сравни ...\n\
     hash <file> / хэш ...                       export analysis out.json as json\n\
     forget / забудь                             quit / выход\n\
     \n\
     Filters: all, private, exec, rw, image (все, приват, код, запись, образ)\n\
     Patterns: `48 8B ?? 40`, `488B??40`, \"ascii string\"\n\
     Pid: a number, or `me` to mean this process.\n\
     Start a line with `/` to get the command list while you type.\n\
     Wild example: `grab me regions exec -> \"mine.mfdp\"`"
}

// --- slash completion ------------------------------------------------------

/// One entry of the console completion list (shown when the input starts
/// with `/`).
pub struct SlashCmd {
    /// Canonical command, including the leading slash.
    pub name: &'static str,
    /// Argument hint shown after the name (empty when the command takes none).
    pub args: &'static str,
    /// i18n key for the one-line description.
    pub desc: &'static str,
}

/// Every slash command the console offers. Order = display order.
pub const SLASH: &[SlashCmd] = &[
    SlashCmd { name: "/help", args: "", desc: "dsl.cmd.help" },
    SlashCmd { name: "/list", args: "[regions <pid>]", desc: "dsl.cmd.list" },
    SlashCmd { name: "/where", args: "<pid>", desc: "dsl.cmd.where" },
    SlashCmd { name: "/grab", args: "<pid> [regions <filter>] [-> file]", desc: "dsl.cmd.grab" },
    SlashCmd { name: "/peek", args: "<pid> @ 0xADDR [len N]", desc: "dsl.cmd.peek" },
    SlashCmd { name: "/hunt", args: "<pid|file:x.mfdp> <pattern>", desc: "dsl.cmd.hunt" },
    SlashCmd { name: "/sniff", args: "<dump.mfdp>", desc: "dsl.cmd.sniff" },
    SlashCmd { name: "/twin", args: "<a.mfdp> vs <b.mfdp>", desc: "dsl.cmd.twin" },
    SlashCmd { name: "/hash", args: "<file>", desc: "dsl.cmd.hash" },
    SlashCmd { name: "/sys", args: "", desc: "dsl.cmd.sys" },
    SlashCmd { name: "/whoami", args: "", desc: "dsl.cmd.whoami" },
    SlashCmd { name: "/lang", args: "<ru|en|fr>", desc: "dsl.cmd.lang" },
    SlashCmd { name: "/export", args: "analysis <path> as json|csv|md", desc: "dsl.cmd.export" },
    SlashCmd { name: "/forget", args: "", desc: "dsl.cmd.forget" },
    SlashCmd { name: "/clear", args: "", desc: "dsl.cmd.clear" },
    SlashCmd { name: "/quit", args: "", desc: "dsl.cmd.quit" },
];

/// Commands matching what the user has typed so far.
///
/// Only active while the first token is being typed: once there is a space
/// (arguments have started) the list closes.
pub fn completions(input: &str) -> Vec<&'static SlashCmd> {
    let t = input.trim_start();
    if !t.starts_with('/') || t.chars().any(char::is_whitespace) {
        return Vec::new();
    }
    let q = t.to_lowercase();
    SLASH.iter().filter(|c| c.name.starts_with(&q)).collect()
}

/// A few example commands for the console placeholder.
pub fn examples() -> &'static [&'static str] {
    &[
        "grab me regions exec -> \"self.mfdp\"",
        "покажи процессы",
        "hunt me 4D 5A ?? ?? 40",
        "sniff self.mfdp",
        "кто я",
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizer_quotes() {
        let t = tokenize(r#"grab 1234 -> "my dump.mfdp""#);
        assert_eq!(t, vec!["grab", "1234", "->", "my dump.mfdp"]);
    }

    #[test]
    fn aliases_both_languages() {
        let a = tokenize("схвати 5");
        assert_eq!(alias_verb(&a), Some("grab"));
        let b = tokenize("найди 5 41 41");
        assert_eq!(alias_verb(&b), Some("hunt"));
        let c = tokenize("who am i");
        assert_eq!(alias_verb(&c), Some("who"));
    }

    #[test]
    fn slash_completions() {
        assert_eq!(completions("/").len(), SLASH.len());
        let got: Vec<&str> = completions("/gr").iter().map(|c| c.name).collect();
        assert_eq!(got, vec!["/grab"]);
        let got: Vec<&str> = completions("/s").iter().map(|c| c.name).collect();
        assert_eq!(got, vec!["/sniff", "/sys"]);
        // Once arguments start, the list closes.
        assert!(completions("/grab 1234").is_empty());
        assert!(completions("grab").is_empty());
    }

    #[test]
    fn addr_parsing() {
        assert_eq!(parse_addr("0x10").unwrap(), 16);
        assert_eq!(parse_addr("16").unwrap(), 16);
        assert_eq!(parse_addr("ff00").unwrap(), 0xff00);
    }
}
