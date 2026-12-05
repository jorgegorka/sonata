//! The engine's own Git commands: synchronous, bounded by a timeout, and never running the repository's hooks.
use std::ffi::OsStr;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long a Git command may take, unless its caller allows longer.
pub const TIMEOUT: Duration = Duration::from_secs(30);
/// How long `git worktree add` may take: it checks out the whole tree.
pub const CHECKOUT_TIMEOUT: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(10);
/// How long the output may still take once Git has exited: a process Git left behind may hold it open.
const READ_GRACE: Duration = Duration::from_secs(1);
/// No file-system monitor and no hooks: the engine never runs the repository's scripts.
const SAFE: [&str; 4] = ["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null"];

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
    let mut command = Command::new("git");
    command.args(SAFE);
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
pub fn run(mut command: Command, timeout: Duration) -> Result<String, GitError> {
    let label = label(&command);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| spawn_error(&label, error))?;
    let (stdout, stderr) = (read_all(child.stdout.take()), read_all(child.stderr.take()));
    let deadline = Instant::now() + timeout;
    let timed_out = || GitError::TimedOut { command: label.clone(), seconds: timeout.as_secs_f64() };
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(timed_out());
            }
            Err(error) => return Err(GitError::Io { command: label, error }),
        }
    };
    let stdout = stdout.recv_timeout(READ_GRACE).map_err(|_| timed_out())?;
    let stderr = stderr.recv_timeout(READ_GRACE).map_err(|_| timed_out())?;
    if status.success() {
        return Ok(String::from_utf8_lossy(&stdout).into_owned());
    }
    let message = String::from_utf8_lossy(&stderr).trim().to_string();
    Err(GitError::Failed { command: label, code: status.code(), message })
}

/// The arguments a caller gave `command`, without the engine's own.
fn label(command: &Command) -> String {
    let mut args = command.get_args().skip(SAFE.len()).peekable();
    if args.peek().is_some_and(|arg| *arg == "-C") {
        args.nth(1);
    }
    args.map(OsStr::to_string_lossy).collect::<Vec<_>>().join(" ")
}

fn spawn_error(label: &str, error: std::io::Error) -> GitError {
    match error.kind() {
        std::io::ErrorKind::NotFound => GitError::Missing,
        _ => GitError::Io { command: label.to_string(), error },
    }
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
