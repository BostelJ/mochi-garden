//! The [+] menu's folders: the ones worked in lately.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use crate::message::Recent;

/// One line of Claude Code's prompt history (~/.claude/history.jsonl); only what's needed of it.
#[derive(Deserialize)]
struct Prompt {
    project: Option<String>,
    timestamp: Option<f64>,
}

/// The most folders handed to the menu (it shows fewer).
const MOST: usize = 30;

/// The folders prompts were sent from, newest first: every Claude Code session on this machine
/// writes its prompts to the history with the folder it runs in, whichever app or terminal it is
/// in. `keep` says which folders are worth offering.
fn recent_from(history: &str, keep: impl Fn(&Path) -> bool) -> Vec<Recent> {
    let mut last: HashMap<String, u64> = HashMap::new();
    for line in history.lines() {
        let Ok(p) = serde_json::from_str::<Prompt>(line) else { continue };
        let (Some(project), Some(at)) = (p.project, p.timestamp) else { continue };
        let at = at.max(0.0) as u64;
        let had = last.entry(project).or_insert(at);
        *had = (*had).max(at);
    }
    let mut out: Vec<Recent> = last.into_iter().filter(|(path, _)| keep(Path::new(path))).map(|(path, at)| Recent { path, at }).collect();
    out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.path.cmp(&b.path)));
    out.truncate(MOST);
    out
}

/// A folder to offer: one that is still there, and not the home folder (the menu's plain "new
/// session") or a temporary one (scratch folders of tests and tools).
fn worth_offering(path: &Path, home: &Path) -> bool {
    if path == home || !path.is_dir() {
        return false;
    }
    let temp = std::env::temp_dir();
    let temps = [temp.as_path(), Path::new("/tmp"), Path::new("/private/tmp"), Path::new("/var/folders"), Path::new("/private/var/folders")];
    !temps.iter().any(|t| path.starts_with(t))
}

pub fn recent_projects(home: &Path) -> Vec<Recent> {
    let history = std::fs::read(home.join(".claude").join("history.jsonl")).unwrap_or_default();
    recent_from(&String::from_utf8_lossy(&history), |p| worth_offering(p, home))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_come_newest_first_each_once() {
        let history = concat!(
            "{\"display\":\"a\",\"timestamp\":1000,\"project\":\"/code/skyline\",\"sessionId\":\"x\"}\n",
            "{\"display\":\"b\",\"timestamp\":3000,\"project\":\"/code/unboxing\"}\n",
            "not json at all\n",
            "{\"display\":\"no folder\",\"timestamp\":9000}\n",
            "{\"display\":\"c\",\"timestamp\":5000.5,\"project\":\"/code/skyline\"}\n",
            "{\"display\":\"d\",\"timestamp\":2000,\"project\":\"/code/skyline\"}\n",
            "{\"display\":\"e\",\"timestamp\":8000,\"project\":\"/tmp/scratch\"}\n",
        );
        let got = recent_from(history, |p| !p.starts_with("/tmp"));
        assert_eq!(got, vec![Recent { path: "/code/skyline".into(), at: 5000 }, Recent { path: "/code/unboxing".into(), at: 3000 }]);
    }

    #[test]
    fn home_gone_and_temporary_folders_are_left_out() {
        let root = std::env::temp_dir().join(format!("mochi-recent-{}", std::process::id()));
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        assert!(!worth_offering(&home, &home));
        assert!(!worth_offering(&root, &home), "a temporary folder");
        assert!(!worth_offering(&home.join("no-such-folder-mochi-garden"), &home));
        // a real folder outside both: this crate's own
        assert!(worth_offering(Path::new(env!("CARGO_MANIFEST_DIR")), &home));
        let _ = std::fs::remove_dir_all(&root);
    }
}
