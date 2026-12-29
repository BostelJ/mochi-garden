//! Mochi Garden's other half: everything that isn't a window. Each session runs claude with a
//! per-tab settings file whose HTTP hooks post every event back here (hooks.rs); what they say,
//! what the transcripts hold and what the account has left goes to the window as `Message`s.

mod claude;
mod hooks;
mod mcp;
mod message;
mod recent;
mod titles;
mod update;
mod usage;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::time::Duration;

pub use message::*;

/// Where the backend finds things. Tests point all of it at a scratch folder.
#[derive(Clone, Debug)]
pub struct Places {
    /// What the garden itself keeps: garden.json, app.json, the sessions' settings, the logs.
    pub data: PathBuf,
    /// The home folder, for Claude Code's own files (~/.claude, ~/.claude.json).
    pub home: PathBuf,
    /// The login shell to borrow PATH from; None to use the app's own.
    pub shell: Option<PathBuf>,
    /// The claude to run; None to look for it.
    pub claude: Option<PathBuf>,
}

impl Places {
    /// The user's own home, shell and claude.
    pub fn real(data: PathBuf) -> Places {
        // only an app on a Mac starts without the user's PATH (claude::login_env)
        let shell = cfg!(target_os = "macos").then(|| std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into()).into());
        Places { data, home: dirs::home_dir().unwrap_or_default(), shell, claude: None }
    }
}

type Tell = Box<dyn Fn(Message) + Send + Sync>;

/// What the server and the threads work on.
struct Shared {
    places: Places,
    port: u16,
    env: OnceLock<Vec<(String, String)>>,
    /// Gone once the backend is dropped, so nothing is told after that.
    tell: RwLock<Option<Tell>>,
    stopped: Mutex<bool>,
    stopping: Condvar,
    scans: Mutex<HashMap<String, hooks::Scan>>,
    /// Live tab -> its session transcript, learned from hook events; polled for tokens.
    transcripts: Mutex<HashMap<String, String>>,
    /// Tab -> sessions it set aside when /resume attached it to a background job. Their hooks and
    /// status line still point at the tab, but the tab isn't showing them, so they're ignored.
    parked: Mutex<HashMap<String, HashSet<String>>>,
    /// "<tab>/<session>" pairs already checked against the registry for parking (hooks::check_parked).
    checked: Mutex<HashSet<String>>,
    /// Free time (hooks::free_time): the window's switch, and each tab's state.
    free_time: AtomicBool,
    free: Mutex<HashMap<String, hooks::Free>>,
    calls: mcp::Calls,
    /// The last live answer, for a window that asks and for the tabs' status line text.
    live: Mutex<Option<Live>>,
    hours: Mutex<Option<Hours>>,
    update: update::Update,
}

impl Shared {
    fn tell(&self, m: Message) {
        if let Some(tell) = &*self.tell.read().unwrap() {
            tell(m);
        }
    }

    fn running(&self) -> bool {
        !*self.stopped.lock().unwrap()
    }

    /// Sleep on a background thread. False, at once, when the backend is dropped.
    fn rest(&self, time: Duration) -> bool {
        let stopped = self.stopping.wait_timeout_while(self.stopped.lock().unwrap(), time, |s| !*s).unwrap().0;
        !*stopped
    }
}

/// The running backend. Methods may be called from any thread; the ones that can take a while say
/// so, and belong on another thread than the window's (share it with an `Arc`).
/// Dropping it stops its server and threads, and `tell` isn't called again.
pub struct Backend {
    shared: Arc<Shared>,
    server: Option<tokio::runtime::Runtime>,
}

impl Backend {
    /// Start on the user's own home folder. `tell` is called from background threads: it must not
    /// block, and must not drop the backend.
    pub fn start(data_dir: PathBuf, tell: impl Fn(Message) + Send + Sync + 'static) -> Result<Backend, String> {
        Backend::start_in(Places::real(data_dir), tell)
    }

    /// The same, saying where everything is.
    pub fn start_in(places: Places, tell: impl Fn(Message) + Send + Sync + 'static) -> Result<Backend, String> {
        std::fs::create_dir_all(places.data.join("hooks")).map_err(|e| format!("{}: {e}", places.data.display()))?;
        update::clear_staged(&places.data);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let server = tokio::runtime::Builder::new_multi_thread().worker_threads(4).thread_name("mochi-hooks").enable_all().build().map_err(|e| e.to_string())?;
        let shared = Arc::new(Shared {
            places,
            port,
            env: OnceLock::new(),
            tell: RwLock::new(Some(Box::new(tell))),
            stopped: Mutex::new(false),
            stopping: Condvar::new(),
            scans: Mutex::default(),
            transcripts: Mutex::default(),
            parked: Mutex::default(),
            checked: Mutex::default(),
            free_time: AtomicBool::new(true),
            free: Mutex::default(),
            calls: mcp::Calls::default(),
            live: Mutex::default(),
            hours: Mutex::default(),
            update: update::Update::default(),
        });
        {
            let _inside = server.enter();
            let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
            hooks::serve(shared.clone(), listener);
        }
        update::write_info(&shared.places.data, port, &shared.update.token);
        // the login shell can take a second, so it's asked before the first session needs it
        let s = shared.clone();
        std::thread::spawn(move || {
            s.env();
        });
        hooks::poll_transcripts(shared.clone());
        usage::start(shared.clone());
        Ok(Backend { shared, server: Some(server) })
    }

    /// Work out how to start (or resume) a Claude Code session in a tab, with its settings files
    /// written; without `cwd` it starts in the home folder. Slow: it searches every project folder
    /// for the transcript, and the first call may wait for the login shell.
    pub fn start_session(&self, tab: &str, resume: Option<&str>, cwd: Option<&Path>) -> Result<Launch, String> {
        claude::launch(&self.shared, tab, resume, cwd)
    }

    /// Follow a session the tab is showing but whose hooks we can't hear: read its transcript for
    /// tokens. False if there is none. Slow: it may search every project folder.
    pub fn watch_session(&self, tab: &str, session_id: &str, transcript: Option<&str>) -> bool {
        let known = transcript.map(PathBuf::from).filter(|t| t.is_file());
        let Some(path) = known.or_else(|| hooks::find_transcript(&self.shared.places.home, session_id)) else { return false };
        self.shared.transcripts.lock().unwrap().insert(tab.into(), path.to_string_lossy().into_owned());
        true
    }

    /// A tab has closed: stop reading its transcript. (Its program is the terminal's to end.)
    pub fn end_session(&self, tab: &str) {
        self.shared.transcripts.lock().unwrap().remove(tab);
    }

    /// garden.json as it was last saved, or "{}".
    pub fn load_garden(&self) -> String {
        std::fs::read_to_string(self.shared.places.data.join("garden.json")).unwrap_or_else(|_| "{}".into())
    }

    /// Write garden.json, whole or not at all. One save at a time.
    pub fn save_garden(&self, json: &str) -> Result<(), String> {
        let data = &self.shared.places.data;
        let tmp = data.join("garden.json.tmp");
        std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, data.join("garden.json")).map_err(|e| e.to_string())
    }

    /// The window's free time switch (hooks::free_time). It starts on.
    pub fn set_free_time(&self, on: bool) {
        self.shared.free_time.store(on, Ordering::Relaxed);
    }

    /// A subagent's conversation from byte `from` on, or None if it hasn't been written down yet.
    /// Slow: it searches every project folder and reads the rest of the transcript.
    pub fn agent_log(&self, session_id: &str, agent_id: &str, from: u64) -> Option<AgentLog> {
        hooks::agent_log(&self.shared.places.home, session_id, agent_id, from)
    }

    /// The answer to a `GardenCall`: what the session reads, and whether it's an error.
    pub fn garden_reply(&self, id: u64, text: String, error: bool) {
        self.shared.calls.answer(id, text, error);
    }

    /// The last `UsageLive`.
    pub fn usage_live(&self) -> Option<Live> {
        self.shared.live.lock().unwrap().clone()
    }

    /// The last `Days`.
    pub fn usage_days(&self) -> Option<Hours> {
        self.shared.hours.lock().unwrap().clone()
    }

    /// A short name for a session, or None if claude can't give one in time. Slow: it runs claude,
    /// for up to 45 seconds.
    pub fn short_title(&self, project: &str, title: &str, prompt: Option<&str>) -> Option<String> {
        titles::ask(&self.shared, project, title, prompt)
    }

    /// The folders worked in lately, newest first. Slow: it reads Claude Code's whole prompt history.
    pub fn recent_projects(&self) -> Vec<Recent> {
        recent::recent_projects(&self.shared.places.home)
    }

    /// Install the build that is waiting: a helper process swaps it in once this app has quit and
    /// starts it again (straight to the tray if `hidden`). Save the garden first; after Ok, quit.
    pub fn apply_update(&self, hidden: bool) -> Result<(), String> {
        update::apply(&self.shared, hidden)
    }

    /// After a public release has replaced this app's bundle: sign it with this Mac's own
    /// certificate, so macOS keeps the app's permissions. Slow: it runs codesign, which may wait up
    /// to a minute for an answer to its keychain dialog.
    pub fn keep_identity(&self) {
        update::keep_identity(&self.shared.places.data);
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        *self.shared.stopped.lock().unwrap() = true;
        self.shared.stopping.notify_all();
        *self.shared.tell.write().unwrap() = None;
        // without waiting for calls still being answered
        if let Some(server) = self.server.take() {
            server.shutdown_background();
        }
    }
}

/// The data folder: MOCHI_DATA_DIR points test runs at a scratch garden, never the real one; a
/// build with another identifier (a test install of the release flow) keeps its own folder too.
pub fn data_dir(identifier: &str) -> PathBuf {
    let folder = if identifier == "com.mochigarden.app" { "MochiGarden" } else { identifier };
    std::env::var_os("MOCHI_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| dirs::data_dir().unwrap_or_default().join(folder))
}

/// Open a web link in the default browser (only http/https).
pub fn open_url(url: &str) -> Result<(), String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("not a web link".into());
    }
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        std::process::Command::new("open")
    };
    cmd.arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// The git branch a folder is on (terminal only's sidebar), read straight from .git: the nearest
/// .git up from the folder, following a worktree's "gitdir:" file. A detached HEAD is its short hash.
pub fn branch_of(start: &Path) -> Option<String> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        let dot = d.join(".git");
        let git = if dot.is_dir() {
            dot
        } else if dot.is_file() {
            let text = std::fs::read_to_string(&dot).ok()?;
            // (joining an absolute path gives that path)
            d.join(text.trim().strip_prefix("gitdir:")?.trim())
        } else {
            dir = d.parent();
            continue;
        };
        let head = std::fs::read_to_string(git.join("HEAD")).ok()?;
        let head = head.trim();
        return Some(match head.strip_prefix("ref: ") {
            Some(r) => r.strip_prefix("refs/heads/").unwrap_or(r).to_string(),
            None => head.chars().take(7).collect(),
        });
    }
    None
}

/// Dev switches for automated runs: MOCHI_AUTOSTART=1 opens a session on launch and
/// MOCHI_TEST_PROMPT types a prompt into it.
pub fn dev_env() -> DevEnv {
    let var = |name: &str| std::env::var(name).ok();
    DevEnv {
        autostart: var("MOCHI_AUTOSTART").is_some(),
        prompt: var("MOCHI_TEST_PROMPT"),
        cwd: var("MOCHI_TEST_CWD"),
        demo: var("MOCHI_DEMO").is_some(),
        demo_only: var("MOCHI_DEMO_ONLY"),
        whatsnew: var("MOCHI_WHATSNEW"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_branch_is_read_from_the_nearest_git_folder() {
        let root = std::env::temp_dir().join(format!("mochi-branch-{}", std::process::id()));
        let sub = root.join("src").join("deep");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/steal-a-house\n").unwrap();
        assert_eq!(super::branch_of(&sub).as_deref(), Some("steal-a-house"));
        // a worktree: .git is a file pointing at its own git folder
        let wt = root.join("wt");
        let wt_git = root.join(".git/worktrees/wt");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(&wt_git).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", wt_git.display())).unwrap();
        std::fs::write(wt_git.join("HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(super::branch_of(&wt).as_deref(), Some("0123456"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_web_links_are_opened() {
        for url in ["file:///etc/passwd", "javascript:alert(1)", "/bin/sh", ""] {
            assert_eq!(super::open_url(url).unwrap_err(), "not a web link");
        }
    }
}
