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

/// `git args` in `dir`, as `command`, with `config`, settings for this command alone, each given as
/// `-c <key>=<value>`.
pub fn configured(search_path: Option<&OsStr>, dir: &Path, config: &[(&str, &str)], args: &[&str]) -> Command {
    with_settings(&SAFE, search_path, dir, config, args)
}

/// `git push args` in `dir`, as `command` but with the repository's hooks on, so that its `pre-push` hook checks the
/// push as it checks the user's own. `config` are settings for this push alone, each given as `-c <key>=<value>`.
/// Run it with `run_push`.
pub fn push(search_path: Option<&OsStr>, dir: &Path, config: &[(&str, &str)], args: &[&str]) -> Command {
    let mut all = vec!["push"];
    all.extend_from_slice(args);
    with_settings(&PUSH, search_path, dir, config, &all)
}

/// `git args` with `config` before them, each as `-c <key>=<value>`. An empty value stays: `-c http.proxy=` sets the
/// setting to nothing, which Git doesn't read as unset.
fn with_settings(
    own: &[&str],
    search_path: Option<&OsStr>,
    dir: &Path,
    config: &[(&str, &str)],
    args: &[&str],
) -> Command {
    let settings: Vec<String> = config.iter().map(|(key, value)| format!("{key}={value}")).collect();
    let mut all: Vec<&str> = settings.iter().flat_map(|setting| ["-c", setting.as_str()]).collect();
    all.extend_from_slice(args);
    git(own, search_path, Some(dir), &all, &[])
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

/// Whether `ancestor` is an ancestor of `commit`, or the same commit, in the repository at `dir`, with the variables
/// `env` too: `git merge-base --is-ancestor`, which answers with its exit code, 0 for yes and 1 for no. Any other end
/// is an error, a commit the repository doesn't have among them.
pub fn is_ancestor(
    search_path: Option<&OsStr>,
    dir: &Path,
    env: &[(&str, &str)],
    ancestor: &str,
    commit: &str,
) -> Result<bool, GitError> {
    let asked = command_with(search_path, Some(dir), &["merge-base", "--is-ancestor", ancestor, commit], env);
    match run(asked, TIMEOUT) {
        Ok(_) => Ok(true),
        Err(GitError::Failed { code: Some(1), .. }) => Ok(false),
        Err(error) => Err(error),
    }
}

/// The files the commits `from` and `to` differ in, in the repository at `dir` with the variables `env` too, by their
/// place in it, `/`-separated and sorted: `git diff --name-only`, without rename detection, so a moved file counts at
/// both places, and with `-z`, so no name is quoted.
pub fn changed_files(
    search_path: Option<&OsStr>,
    dir: &Path,
    env: &[(&str, &str)],
    from: &str,
    to: &str,
) -> Result<Vec<String>, GitError> {
    let args = ["diff", "--name-only", "--no-renames", "--no-ext-diff", "-z", from, to, "--"];
    let listed = run(command_with(search_path, Some(dir), &args, env), TIMEOUT)?;
    let mut files: Vec<String> = listed.split('\0').filter(|name| !name.is_empty()).map(str::to_string).collect();
    files.sort();
    Ok(files)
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

/// The arguments a caller gave `command`, without the engine's own: the leading `-c` settings, the engine's and those
/// a caller gave for the one command alike (a proxy's address among them, which may carry a password), and the folder.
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

#[cfg(test)]
mod tests {
    use super::*;

    /// No configuration of the user's or the system's, for the test's own Git and the engine's alike.
    const ISOLATED: [(&str, &str); 2] = [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1")];

    fn git(dir: &Path, args: &[&str]) -> String {
        let identity = [("GIT_AUTHOR_NAME", "Proof test"), ("GIT_AUTHOR_EMAIL", "proof@example.test")];
        let committer = [("GIT_COMMITTER_NAME", "Proof test"), ("GIT_COMMITTER_EMAIL", "proof@example.test")];
        let mut command = Command::new("git");
        command.arg("-C").arg(dir).args(args).envs(ISOLATED).envs(identity).envs(committer);
        let output = command.output().unwrap();
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    /// Writes `files` and commits them; returns the commit.
    fn commit(dir: &Path, files: &[(&str, &str)], message: &str) -> String {
        for (name, text) in files {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
            git(dir, &["add", name]);
        }
        git(dir, &["commit", "-q", "-m", message]);
        git(dir, &["rev-parse", "HEAD"])
    }

    /// A repository whose `main` has the base, the test's commit and the fix's, and a branch `other` from the base.
    fn history() -> (tempfile::TempDir, [String; 4]) {
        let repo = tempfile::tempdir().unwrap();
        git(repo.path(), &["init", "-q"]);
        git(repo.path(), &["symbolic-ref", "HEAD", "refs/heads/main"]);
        let base = commit(repo.path(), &[("src/price.js", "1\n"), ("README.md", "# Shop\n")], "Base");
        let tested = commit(repo.path(), &[("test/price test.js", "fails\n")], "Test");
        let fixed = commit(repo.path(), &[("src/price.js", "2\n"), ("test/price test.js", "passes\n")], "Fix");
        git(repo.path(), &["checkout", "-q", "-b", "other", &base]);
        let other = commit(repo.path(), &[("src/other.js", "3\n")], "Other");
        (repo, [base, tested, fixed, other])
    }

    #[test]
    fn a_commands_label_leaves_out_the_settings_given_for_it_alone() {
        let proxy = format!("http://{}@proxy.test:3128", "proxy-user:pw-proxy-51a0");
        let config = [("http.proxy", proxy.as_str()), ("http.proxyAuthMethod", "basic")];
        let dir = Path::new("/repository");
        let check = configured(None, dir, &config, &["ls-remote", "--heads", "--", "https://forge.test/a.git"]);
        let given: Vec<_> = check.get_args().map(OsStr::to_string_lossy).collect();
        let setting = format!("http.proxy={proxy}");
        assert!(given.windows(2).any(|pair| pair == ["-c", setting.as_str()]), "{given:?}");
        assert_eq!(label(&check), "ls-remote --heads -- https://forge.test/a.git");
        let push = push(None, dir, &config, &["--porcelain", "--", "https://forge.test/a.git", "HEAD:refs/heads/x"]);
        assert_eq!(label(&push), "push --porcelain -- https://forge.test/a.git HEAD:refs/heads/x");
        let empty = configured(None, dir, &[("http.proxy", "")], &["ls-remote"]);
        let given: Vec<_> = empty.get_args().map(OsStr::to_string_lossy).collect();
        assert!(given.windows(3).any(|three| three == ["-c", "http.proxy=", "ls-remote"]), "kept, empty: {given:?}");
    }

    #[test]
    fn a_commit_is_an_ancestor_of_the_commits_it_leads_to_and_of_none_beside_it() {
        let (repo, [base, tested, fixed, other]) = history();
        let ancestor = |a: &str, b: &str| is_ancestor(None, repo.path(), &ISOLATED, a, b);
        assert!(ancestor(&tested, &fixed).unwrap());
        assert!(ancestor(&base, &fixed).unwrap());
        assert!(ancestor(&fixed, &fixed).unwrap(), "a commit leads to itself");
        assert!(!ancestor(&fixed, &tested).unwrap(), "not the other way");
        assert!(!ancestor(&tested, &other).unwrap(), "a branch beside it");
        let gone = "d".repeat(40);
        let error = ancestor(&gone, &fixed).unwrap_err();
        assert!(matches!(&error, GitError::Failed { code, .. } if *code != Some(1)), "an error, not a no: {error}");
    }

    #[test]
    fn the_files_two_commits_differ_in_are_named_by_their_place_whatever_their_name() {
        let (repo, [base, tested, fixed, _]) = history();
        let changed = |a: &str, b: &str| changed_files(None, repo.path(), &ISOLATED, a, b).unwrap();
        assert_eq!(changed(&base, &tested), ["test/price test.js"]);
        assert_eq!(changed(&tested, &fixed), ["src/price.js", "test/price test.js"]);
        git(repo.path(), &["checkout", "-q", "main"]);
        git(repo.path(), &["mv", "test/price test.js", "test/prices.test.js"]);
        git(repo.path(), &["commit", "-q", "-m", "Move"]);
        let moved = git(repo.path(), &["rev-parse", "HEAD"]);
        assert_eq!(changed(&fixed, &moved), ["test/price test.js", "test/prices.test.js"], "a move counts at both");
    }
}
