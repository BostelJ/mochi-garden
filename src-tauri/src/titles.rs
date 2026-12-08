// Short session names for the sidebar. Claude Code's own AI titles run long and often repeat the
// project ("Steal a City gift scaling" under skyline), so a quick headless Haiku boils each one
// down to a few words once (ui/titles.js asks again only when the AI title changes).

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Duration;

const SYSTEM: &str = "You name coding sessions for a narrow sidebar. Reply with ONLY the name: 1 to 3 plain words, \
at most 22 characters, in sentence case (capitalise only the first word and proper nouns), no punctuation or quotes. Say what the work is, not where: never repeat the project or \
game name, and drop filler like session, check, analysis, help, task, work.";

/// A short name for a session, or None if claude can't give one in time.
#[tauri::command]
pub async fn short_title(project: String, title: String, prompt: Option<String>) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || ask(&project, &title, prompt.as_deref())).await.ok().flatten()
}

fn ask(project: &str, title: &str, prompt: Option<&str>) -> Option<String> {
    let mut input = format!("Project: {project}\nSession title: {title}");
    if let Some(p) = prompt.map(str::trim).filter(|p| !p.is_empty()) {
        let p: String = p.chars().take(300).collect();
        input.push_str(&format!("\nFirst request: {p}"));
    }
    // print mode with no settings (so no hooks or plugins), no MCP servers, no tools and no
    // transcript, from the temp folder so no project's CLAUDE.md comes along
    let mut cmd = Command::new(crate::pty::claude_path());
    cmd.args([
        "-p",
        "--model",
        "haiku",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--setting-sources",
        "",
        "--tools",
        "",
        "--system-prompt",
        SYSTEM,
        &input,
    ])
    .current_dir(std::env::temp_dir())
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        let _ = tx.send(s);
    });
    let got = rx.recv_timeout(Duration::from_secs(45)).ok();
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
    }
    let _ = child.wait();
    clean(&got?)
}

/// The name from claude's answer: its first line, without quotes or trailing punctuation, at
/// most four words and 28 characters, capitalised.
fn clean(answer: &str) -> Option<String> {
    let line = answer.lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = line.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '*' | '.' | ':' | '!' | '?') || c.is_whitespace());
    let mut out = String::new();
    for w in line.split_whitespace().take(4) {
        if out.is_empty() {
            out = w.chars().take(28).collect();
            continue;
        }
        if out.chars().count() + w.chars().count() + 1 > 28 {
            break;
        }
        out.push(' ');
        out.push_str(w);
    }
    let mut chars = out.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn cleans_an_answer_into_a_short_name() {
        assert_eq!(clean("gift scaling\n").as_deref(), Some("Gift scaling"));
        assert_eq!(clean("  \"Deploy permissions.\"  ").as_deref(), Some("Deploy permissions"));
        assert_eq!(clean("one two three four five six").as_deref(), Some("One two three four"));
        assert_eq!(clean("averyveryverylongwordthatgoeson and more").as_deref(), Some("Averyveryverylongwordthatgoe"));
        assert_eq!(clean("\n\n").as_deref(), None);
    }
}
