//! The engine's own Git commands: synchronous, bounded by a timeout, and never running the repository's hooks, but
//! for the push that publishes a delivery (`push`).
use std::ffi::OsStr;
use std::io::Read;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long a Git command may take, unless its caller allows longer.
pub const TIMEOUT: Duration = Duration::from_secs(30);
/// How long `git worktree add` may take: it checks out the whole tree.
pub const CHECKOUT_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a command that reaches the remote may take: `ls-remote`.
pub const NETWORK_TIMEOUT: Duration = Duration::from_secs(60);
/// How long the push that publishes a delivery may take: it sends the commits, and the repository's `pre-push` hook
/// may run the tests first.
pub const PUSH_TIMEOUT: Duration = Duration::from_secs(600);
const POLL: Duration = Duration::from_millis(10);
/// How long the output may still take once Git has exited: a process Git left behind may hold it open.
const READ_GRACE: Duration = Duration::from_secs(1);
/// No file-system monitor and no hooks: the engine never runs the repository's scripts.
const SAFE: [&str; 4] = ["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null"];
/// The push keeps the file-system monitor off but runs the repository's hooks, as the user's own push would run its
/// `pre-push` hook (compounding.md §8, Q9).
const PUSH: [&str; 2] = ["-c", "core.fsmonitor=false"];

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("Sonata can't find Git. Install Git, or add it to your shell's PATH.")]
    Missing,
    #[error("git {command} took longer than {seconds} s and was stopped")]
    TimedOut { command: String, seconds: f64 },
    /// Git ran and failed; `message` is its own words.
    #[error("git {command} failed: {message}")]
    Failed { command: String, code: Option<i32>, message: String },
    #[error("could not run git {command}: {error}")]
    Io { command: String, error: std::io::Error },
}

/// `git args`, in `dir` when given, with `search_path` as its PATH when given. It asks nothing on the terminal,
/// speaks English, and runs no hooks or file-system monitor. `-C` names the folder, so a missing folder is
/// Git's error, not a missing Git.
pub fn command(search_path: Option<&OsStr>, dir: Option<&Path>, args: &[&str]) -> Command {
    command_with(search_path, dir, args, &[])
}

/// `command`, with the variables `env` too: a scratch index, or an identity of the engine's own. The helper's own
/// variables are set after them, so `env` can't change those.
pub fn command_with(search_path: Option<&OsStr>, dir: Option<&Path>, args: &[&str], env: &[(&str, &str)]) -> Command {
    git(&SAFE, search_path, dir, args, env)
}

/// `git push args` in `dir`, as `command` but with the repository's hooks on, so that its `pre-push` hook checks the
/// push as it checks the user's own. `config` are settings for this push alone, each given as `-c <key>=<value>`.
/// Run it with `run_push`.
pub fn push(search_path: Option<&OsStr>, dir: &Path, config: &[(&str, &str)], args: &[&str]) -> Command {
    let settings: Vec<String> = config.iter().map(|(key, value)| format!("{key}={value}")).collect();
    let mut all: Vec<&str> = settings.iter().flat_map(|setting| ["-c", setting.as_str()]).collect();
    all.push("push");
    all.extend_from_slice(args);
    git(&PUSH, search_path, Some(dir), &all, &[])
}

fn git(own: &[&str], search_path: Option<&OsStr>, dir: Option<&Path>, args: &[&str], env: &[(&str, &str)]) -> Command {
    let mut command = Command::new("git");
    command.args(own);
    if let Some(dir) = dir {
        command.arg("-C").arg(dir);
    }
    command.args(args).envs(env.iter().copied()).env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
    if let Some(path) = search_path {
        command.env("PATH", path);
    }
    command
}

/// Runs a `command` within `timeout` and returns its output. On timeout Git is killed.
pub fn run(command: Command, timeout: Duration) -> Result<String, GitError> {
    let label = label(&command);
    let ran = bounded(command, timeout, false).map_err(|stop| stop.into_git(&label, timeout))?;
    if ran.status.success() {
        return Ok(ran.stdout);
    }
    Err(GitError::Failed { command: label, code: ran.status.code(), message: ran.stderr.trim().to_string() })
}

/// Runs a `push` within `timeout`. On timeout Git, its hook and whatever they started are killed. When it fails, the
/// message is Git's and the hook's words, without Git's hints, and the lines of `--porcelain` that name a ref the
/// remote rejected.
pub fn run_push(command: Command, timeout: Duration) -> Result<String, GitError> {
    let label = label(&command);
    let ran = bounded(command, timeout, true).map_err(|stop| stop.into_git(&label, timeout))?;
    if ran.status.success() {
        return Ok(ran.stdout);
    }
    let said = ran.stderr.lines().filter(|line| !line.starts_with("hint:"));
    let rejected = ran.stdout.lines().filter(|line| line.starts_with('!'));
    let message = said.chain(rejected).map(str::trim_end).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    Err(GitError::Failed { command: label, code: ran.status.code(), message })
}

/// What a program that ran to its end printed, and how it ended.
pub(crate) struct Ran {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

/// Why a program did not run to its end.
pub(crate) enum Stopped {
    /// There is no such program.
    Missing,
    TimedOut,
    Io(std::io::Error),
}

impl Stopped {
    fn into_git(self, label: &str, timeout: Duration) -> GitError {
        match self {
            Stopped::Missing => GitError::Missing,
            Stopped::TimedOut => GitError::TimedOut { command: label.to_string(), seconds: timeout.as_secs_f64() },
            Stopped::Io(error) => GitError::Io { command: label.to_string(), error },
        }
    }
}

/// Runs `command` with nothing on its input, within `timeout`, and gives what it printed. On timeout it is killed,
/// and with `group` so is every process it started that kept its process group: a hook, `ssh`, a test run.
pub(crate) fn bounded(mut command: Command, timeout: Duration, group: bool) -> Result<Ran, Stopped> {
    if group {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(
        |error| match error.kind() {
            std::io::ErrorKind::NotFound => Stopped::Missing,
            _ => Stopped::Io(error),
        },
    )?;
    let (stdout, stderr) = (read_all(child.stdout.take()), read_all(child.stderr.take()));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            Ok(None) => {
                if group {
                    if let Ok(leader) = libc::pid_t::try_from(child.id()) {
                        // SAFETY: killpg only sends a signal; the group is the one this child leads.
                        unsafe { libc::killpg(leader, libc::SIGKILL) };
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(Stopped::TimedOut);
            }
            Err(error) => return Err(Stopped::Io(error)),
        }
    };
    let stdout = stdout.recv_timeout(READ_GRACE).map_err(|_| Stopped::TimedOut)?;
    let stderr = stderr.recv_timeout(READ_GRACE).map_err(|_| Stopped::TimedOut)?;
    Ok(Ran {
        status,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

/// The arguments a caller gave `command`, without the engine's own: the leading `-c` settings, the engine's and a
/// push's alike (a proxy's address among them), and the folder.
fn label(command: &Command) -> String {
    let mut args = command.get_args().peekable();
    while args.peek().is_some_and(|arg| *arg == "-c" || *arg == "-C") {
        args.nth(1);
    }
    args.map(OsStr::to_string_lossy).collect::<Vec<_>>().join(" ")
}

/// Reads a pipe to its end on its own thread, so a full pipe never stalls Git.
fn read_all(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = sender.send(bytes);
    });
    receiver
}
