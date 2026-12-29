//! Finding claude, and working out how to start a session.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::message::Launch;
use crate::{Shared, hooks, mcp};

impl Shared {
    /// claude from PATH, then the native installer's ~/.local/bin, else plain "claude".
    pub fn claude(&self) -> PathBuf {
        if let Some(p) = &self.places.claude {
            return p.clone();
        }
        let path = self.env().iter().find(|(k, _)| k == "PATH").map(|(_, v)| v.into()).or_else(|| std::env::var_os("PATH"));
        find_claude(path.as_deref(), &self.places.home)
    }

    /// What a program we start needs that the app's own environment may lack. Asked for once; the
    /// first call waits for the login shell.
    pub fn env(&self) -> &[(String, String)] {
        self.env.get_or_init(|| self.places.shell.as_deref().map(login_env).unwrap_or_default())
    }

    /// A claude with no window and no terminal, for a question of our own.
    pub fn headless(&self, args: &[&str], cwd: &Path) -> Command {
        let mut cmd = Command::new(self.claude());
        cmd.args(args).envs(self.env().iter().map(|(k, v)| (k, v))).current_dir(cwd).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        cmd
    }
}

fn find_claude(path: Option<&std::ffi::OsStr>, home: &Path) -> PathBuf {
    let mut dirs: Vec<PathBuf> = path.map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
    dirs.extend([home.join(".local/bin"), home.join(".claude/local"), "/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    for dir in dirs {
        for name in ["claude.exe", "claude.cmd", "claude"] {
            let p = dir.join(name);
            if p.is_file() {
                return p;
            }
        }
    }
    PathBuf::from("claude")
}

/// An app opened from Finder or the Dock gets launchd's bare environment (PATH is just
/// /usr/bin:/bin:/usr/sbin:/sbin, no LANG), so claude and the tools it runs (git, node, gh...)
/// wouldn't be found. Borrow the PATH the user's login shell sets up.
fn login_env(shell: &Path) -> Vec<(String, String)> {
    let mut env = Vec::new();
    let out = Command::new(shell).args(["-ilc", "printf '\\n__PATH__%s' \"$PATH\""]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    if let Ok(out) = out {
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some((_, path)) = text.rsplit_once("__PATH__")
            && !path.trim().is_empty()
        {
            env.push(("PATH".into(), path.trim().into()));
        }
    }
    if std::env::var_os("LANG").is_none() {
        env.push(("LANG".into(), "en_US.UTF-8".into()));
    }
    env
}

pub fn launch(app: &Shared, tab: &str, resume: Option<&str>, cwd: Option<&Path>) -> Result<Launch, String> {
    let data = &app.places.data;
    let settings = hooks::write_settings(data, tab, app.port)?;
    let mcp = mcp::write_config(data, tab, app.port)?;
    // A session that never got a message has no transcript, and `--resume` on it just errors
    // ("No conversation found"), e.g. a tab nobody typed in, or a job parked by /resume
    // (hooks::follow_attach). Start that tab fresh instead.
    let (flag, session_id) = match resume.filter(|id| hooks::find_transcript(&app.places.home, id).is_some()) {
        Some(id) => ("--resume", id.to_string()),
        None => ("--session-id", uuid::Uuid::new_v4().to_string()),
    };
    let args = vec![
        flag.into(),
        session_id.clone(),
        "--settings".into(),
        settings.to_string_lossy().into_owned(),
        // the garden's own tools (mcp.rs)
        "--mcp-config".into(),
        mcp.to_string_lossy().into_owned(),
    ];
    let mut env = app.env().to_vec();
    env.extend([("TERM".into(), "xterm-256color".into()), ("COLORTERM".into(), "truecolor".into())]);
    Ok(Launch {
        program: app.claude(),
        args,
        cwd: cwd.unwrap_or(&app.places.home).to_path_buf(),
        env,
        env_remove: not_for_sessions(std::env::vars_os().map(|(k, _)| k.to_string_lossy().into_owned())),
        session_id,
    })
}

/// The variables a session must not inherit from the app.
fn not_for_sessions(all: impl Iterator<Item = String>) -> Vec<String> {
    // The terminal shows colour, so a NO_COLOR inherited by the app (from whatever started it,
    // e.g. an agent's shell) must not turn it off for every session.
    let mut out = vec!["NO_COLOR".to_string()];
    // When the app itself was started from inside a Claude Code session, don't let its session
    // identity leak in: the child would think it is a sub-session and stop saving its transcript
    // (which is where token counts and titles come from).
    out.extend(all.filter(|k| {
        matches!(k.as_str(), "CLAUDECODE" | "CLAUDE_PID" | "CLAUDE_EFFORT") || (k.starts_with("CLAUDE_CODE_") && k != "CLAUDE_CODE_PLUGIN_DIRS")
    }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_does_not_inherit_who_started_the_app() {
        let all = ["PATH", "CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_PLUGIN_DIRS", "CLAUDE_CONFIG_DIR", "CLAUDE_PID"];
        assert_eq!(not_for_sessions(all.into_iter().map(String::from)), ["NO_COLOR", "CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CLAUDE_PID"]);
    }

    #[test]
    #[cfg(unix)]
    fn claude_is_found_on_the_login_shells_path() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("mochi-shell-{}", std::process::id()));
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("claude"), "").unwrap();
        // a chatty login shell: only what follows the marker is the PATH
        let shell = root.join("shell");
        std::fs::write(&shell, format!("#!/bin/sh\necho 'Welcome back'\nPATH={}\neval \"$2\"\n", bin.display())).unwrap();
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        let env = login_env(&shell);
        assert_eq!(env[0], ("PATH".to_string(), bin.to_string_lossy().into_owned()));
        assert_eq!(find_claude(Some(env[0].1.as_ref()), &root), bin.join("claude"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
