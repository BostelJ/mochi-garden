//! The words around the garden: what a session is called, what it is doing, which project it is
//! in, how long ago something was. No state, no drawing.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sprites::{FLAVOURS, Flavour};

fn squeeze(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn text<'a>(input: &'a Value, key: &str) -> &'a str {
    input[key].as_str().unwrap_or("")
}

/// The last part of a path, whichever way its slashes lean.
fn base(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or("")
}

/// What a session is doing, in a few words, from the tool it's about to use.
pub fn doing_of(tool: Option<&str>, input: &Value) -> String {
    let one = |key: &str, n: usize| cut(&squeeze(text(input, key)), n);
    let Some(name) = tool.filter(|t| !t.is_empty()) else { return "thinking…".into() };
    match name {
        "Bash" if !text(input, "description").is_empty() => one("description", 70),
        "Bash" => format!("$ {}", one("command", 70)),
        "Read" => format!("reading {}", base(text(input, "file_path"))),
        "Edit" | "MultiEdit" | "Write" => format!("writing {}", base(text(input, "file_path"))),
        "NotebookEdit" => format!("writing {}", base(text(input, "notebook_path"))),
        "Grep" => format!("searching for {}", one("pattern", 40)),
        "Glob" => format!("looking for {}", one("pattern", 40)),
        "WebSearch" => "searching the web".into(),
        "WebFetch" => "reading the web".into(),
        "Agent" | "Task" => "sending out a helper".into(),
        "TodoWrite" => "writing a to-do list".into(),
        "AskUserQuestion" => "has a question for you".into(),
        _ if name.starts_with("mcp__garden__") => "tending its garden".into(),
        _ => match name.strip_prefix("mcp__") {
            Some(rest) => format!("using {}", rest.split("__").next().unwrap_or(rest).replace(['_', '-'], " ")),
            None => format!("using {name}"),
        },
    }
}

/// What a tool call is about, in one line: its command, file, address or search.
pub fn describe_tool(input: &Value) -> String {
    ["command", "file_path", "url", "pattern", "path", "query", "description"].iter().map(|k| text(input, k)).find(|t| !t.is_empty()).map_or(String::new(), |t| cut(&squeeze(t), 160))
}

/// How much of `path` is a home folder ("/Users/josh", "C:\Users\josh"), in bytes.
fn home_len(path: &str) -> Option<usize> {
    let rest = |start: usize| {
        let name = path[start..].find(['/', '\\']).unwrap_or(path.len() - start);
        (name > 0).then_some(start + name)
    };
    for root in ["/Users/", "/home/"] {
        if path.starts_with(root) {
            return rest(root.len());
        }
    }
    let b = path.as_bytes();
    let drive = b.len() > 9 && b[0].is_ascii_alphabetic() && path.get(1..9).is_some_and(|s| s.replace('/', "\\") == ":\\Users\\");
    if drive { rest(9) } else { None }
}

/// A folder as a project's name: its last part (a home folder is "~").
pub fn project_name(cwd: &str) -> String {
    let trimmed = cwd.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() || home_len(cwd) == Some(trimmed.len()) { "~".into() } else { base(trimmed).into() }
}

/// A folder shortened for showing: the home folder as "~".
pub fn short_path(cwd: &str) -> String {
    match home_len(cwd) {
        _ if cwd.is_empty() => "~".into(),
        Some(n) => format!("~{}", &cwd[n..]),
        None => cwd.into(),
    }
}

/// The folder a project folder sits in, the way the menu says it: "~/code" for ~/code/skyline.
pub fn parent_path(path: &str) -> String {
    let short = short_path(path);
    let short = short.trim_end_matches(['/', '\\']);
    match short.rfind(['/', '\\']) {
        Some(0) => "/".into(),
        Some(cut) => short[..cut].into(),
        None => String::new(),
    }
}

/// How long ago, in the fewest characters: now, 4m, 2h, 3d.
pub fn ago(ms: f64) -> String {
    let s = (ms.max(0.0) / 1000.0) as u64;
    match s {
        0..60 => "now".into(),
        60..3600 => format!("{}m", s / 60),
        3600..86400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

/// A project's colour: one of the mochi flavours, the same one every time for the same name.
pub fn project_flavour(name: &str) -> &'static Flavour {
    // by UTF-16 unit of each character's first half, as the browser version counted
    let h = name.chars().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c.encode_utf16(&mut [0; 2])[0] as u32));
    &FLAVOURS[h as usize % FLAVOURS.len()]
}

/// "claude-opus-5-5" as ("opus", "Opus 5.5"); anything else as it is.
pub fn model_label(id: &str) -> Option<(String, String)> {
    if id.is_empty() {
        return None;
    }
    let parse = || {
        let mut parts = id[id.find("claude-")? + 7..].split('-');
        let family = parts.next().filter(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_lowercase()))?;
        let digits = |p: &str| -> String { p.chars().take_while(char::is_ascii_digit).collect() };
        let major = parts.next().map(digits).filter(|d| !d.is_empty())?;
        // a minor version is one or two digits; eight are a date
        let minor = parts.next().map(digits).filter(|d| (1..=2).contains(&d.len()));
        let name = family[..1].to_uppercase() + &family[1..];
        Some((family.to_string(), format!("{name} {major}{}", minor.map_or(String::new(), |m| format!(".{m}")))))
    };
    Some(parse().unwrap_or_else(|| ("other".into(), id.into())))
}

/// Whether a reply ends with a question for you: its last paragraph ends in "?" (past any closing
/// quotes, brackets or bold). A guess: a reply that only quotes a question at the end reads as one.
pub fn ends_in_question(reply: &str) -> bool {
    let mut last = Vec::new();
    for line in reply.trim().lines() {
        if line.trim().is_empty() { last.clear() } else { last.push(line) }
    }
    let first = last.first().map_or("", |l| l.trim_start());
    if first.starts_with("```") || first.starts_with('|') {
        return false; // code or a table, not a question
    }
    last.last().is_some_and(|l| l.trim_end_matches(|c: char| c.is_whitespace() || "\"'”’)]*_`".contains(c)).ends_with('?'))
}

/// 950, 12k, 3.2M, 2B.
pub fn short_count(n: f64) -> String {
    let one = |v: f64, unit: &str| format!("{}{unit}", format!("{v:.1}").trim_end_matches(".0"));
    match n {
        _ if n >= 1e9 => one(n / 1e9, "B"),
        _ if n >= 1e6 => one(n / 1e6, "M"),
        _ if n >= 1e3 => format!("{}k", (n / 1e3).round()),
        _ => format!("{n}"),
    }
}

/// "4.0k tokens", "12k tokens", "1.6M tokens"
pub fn tokens(n: f64) -> String {
    match n {
        _ if n >= 1e7 => format!("{:.0}M tokens", n / 1e6),
        _ if n >= 1e6 => format!("{:.1}M tokens", n / 1e6),
        _ if n >= 1e4 => format!("{:.0}k tokens", n / 1e3),
        _ if n >= 1e3 => format!("{:.1}k tokens", n / 1e3),
        _ => format!("{n} tokens"),
    }
}

/// A folder and when it was last worked in (ms).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub path: String,
    pub at: f64,
}

/// Lists of folders as one: each folder once, at its latest time, newest first.
pub fn merge_recent(lists: &[&[Recent]]) -> Vec<Recent> {
    let same = |a: &str, b: &str| a.trim_end_matches(['/', '\\']) == b.trim_end_matches(['/', '\\']);
    let mut out: Vec<Recent> = Vec::new();
    for r in lists.iter().copied().flatten().filter(|r| !r.path.is_empty()) {
        match out.iter_mut().find(|o| same(&o.path, &r.path)) {
            Some(had) => had.at = had.at.max(r.at),
            None => out.push(r.clone()),
        }
    }
    out.sort_by(|a, b| b.at.total_cmp(&a.at));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_tool_becomes_a_few_words() {
        let is = |tool: &str, input: Value, want: &str| assert_eq!(doing_of(Some(tool), &input), want);
        is("Bash", json!({"command": "npm   test", "description": "Run the tests"}), "Run the tests");
        is("Bash", json!({"command": "npm\n  test"}), "$ npm test");
        is("Read", json!({"file_path": "/a/b/sessions.js"}), "reading sessions.js");
        is("Edit", json!({"file_path": "C:\\code\\ui\\style.css"}), "writing style.css");
        is("Grep", json!({"pattern": "renderList"}), "searching for renderList");
        is("mcp__garden__build", json!({}), "tending its garden");
        is("mcp__Roblox_Studio__execute_luau", json!({}), "using Roblox Studio");
        assert_eq!(doing_of(None, &Value::Null), "thinking…");
    }

    #[test]
    fn projects_are_named_after_their_folder() {
        for (path, want) in [("/Users/josh/code/skyline", "skyline"), ("/Users/josh/code/skyline/", "skyline"), ("/Users/josh", "~"), ("/Users/josh/", "~"), ("C:\\Users\\josh", "~"), ("", "~"), ("/opt", "opt")] {
            assert_eq!(project_name(path), want, "{path}");
        }
        assert_eq!(short_path("/Users/josh/code/skyline"), "~/code/skyline");
        for (path, want) in [("/Users/josh/code/skyline/", "~/code"), ("/Users/josh/skyline", "~"), ("C:\\Users\\josh\\code\\skyline", "~\\code"), ("/opt/games/skyline", "/opt/games"), ("/opt", "/")] {
            assert_eq!(parent_path(path), want, "{path}");
        }
    }

    #[test]
    fn a_project_keeps_the_colour_it_has_in_the_browser_version() {
        for (name, want) in [("skyline", "soda"), ("mochi-garden", "terracotta"), ("~", "vanilla"), ("build-and-crush", "vanilla")] {
            assert_eq!(project_flavour(name).name, want, "{name}");
        }
    }

    #[test]
    fn ages_and_counts_read_short() {
        for (ms, want) in [(5000.0, "now"), (240e3, "4m"), (7200e3 + 5.0, "2h"), (259200e3, "3d")] {
            assert_eq!(ago(ms), want);
        }
        for (n, want) in [(950.0, "950"), (12_400.0, "12k"), (3_200_000.0, "3.2M"), (2e9, "2B")] {
            assert_eq!(short_count(n), want);
        }
        assert_eq!((tokens(4e3), tokens(90e3), tokens(1.6e6)), ("4.0k tokens".into(), "90k tokens".into(), "1.6M tokens".into()));
    }

    #[test]
    fn a_model_id_becomes_a_short_label() {
        let is = |id: &str, f: &str, l: &str| assert_eq!(model_label(id), Some((f.into(), l.into())));
        is("claude-opus-5-5", "opus", "Opus 5.5");
        is("claude-fable-5-2[1m]", "fable", "Fable 5.2");
        is("claude-sonnet-4-20250514", "sonnet", "Sonnet 4");
        is("my-model", "other", "my-model");
        assert_eq!(model_label(""), None);
    }

    #[test]
    fn a_reply_ending_in_a_question_needs_you() {
        for (reply, want) in [("Done.\n\nWant me to add it to Things?", true), ("Built it.\n\n**Should I ship it?**  \n", true), ("Is it fixed? Yes.\n\nIt works now.", false), ("```js\nconst a = b ? c : d?\n```", false), ("", false)] {
            assert_eq!(ends_in_question(reply), want, "{reply}");
        }
    }

    #[test]
    fn recent_folders_merge_newest_first() {
        let r = |path: &str, at: f64| Recent { path: path.into(), at };
        let merged = merge_recent(&[&[r("/c/skyline", 300.0), r("/c/unboxing", 200.0)], &[r("/c/unboxing/", 900.0), r("/c/new-game", 100.0), r("", 5.0)]]);
        assert_eq!(merged, [r("/c/unboxing", 900.0), r("/c/skyline", 300.0), r("/c/new-game", 100.0)]);
    }
}
