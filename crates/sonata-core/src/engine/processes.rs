//! The programs that run in a copy of the code, and stopping the ones the bots started.
//!
//! Every bot terminal gets this app's `SBOT_SOCKET` (`Engine::start`), and the programs a bot starts inherit it, with
//! its pane's `HERDR_PANE_ID`. Before Sonata removes a copy, it stops the programs that work in the copy and carry its
//! socket: TERM, then KILL for those still running after `STOP_WAIT`. Before each signal it reads the process again,
//! and spares one whose folder, socket or start time changed: its PID may now be another program's. The other programs
//! in the copy are the user's, such as an editor's terminal or a server the PM started to look at the change: Sonata
//! leaves them running and names them. When a step ends, the programs its bot left running are only named.
//!
//! Herdr, the shell of a bot's pane and the bot's own CLI also carry the socket, and work in the bot's own folder.
//! They are never signalled, wherever they work.
//!
//! The table behind `ProcessTable` lists the processes that work in a folder with `lsof -d cwd` on macOS and
//! `/proc/<pid>/cwd` on Linux. It reads a process's command line and environment with `sysctl(KERN_PROCARGS2)` on
//! macOS and `/proc/<pid>/{cmdline,environ}` on Linux, which work for the user's own processes. Of the environment it
//! keeps only the two variables above; no other value leaves this module. Elsewhere it finds nothing, and says so
//! once in the log.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::envelope::inline_quoted;

/// The variable that names this app's bridge in every bot terminal.
pub const SOCKET_VAR: &str = "SBOT_SOCKET";
/// The variable that names the Herdr pane of a bot terminal.
pub const PANE_VAR: &str = "HERDR_PANE_ID";
/// How long a program may take to end after TERM before it gets KILL.
pub const STOP_WAIT: Duration = Duration::from_secs(5);
const STOP_POLL: Duration = Duration::from_millis(50);
/// How much of a program's command line a notice or a Code section shows.
pub const NAME_MAX: usize = 60;
/// How many programs a notice names; more end in "…".
pub const NAMES_SHOWN: usize = 5;
/// Herdr's executable.
const HERDR: &str = "herdr";
/// How far above a process Herdr may be for the process to be a pane's own: the pane's shell, then the bot's CLI the
/// shell started. A program the bot starts is further down.
const PANE_DEPTH: usize = 2;
/// How far up Sonata looks for the process that carries a socket.
const LINEAGE_MAX: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Term,
    Kill,
}

/// A process the table found working in a folder: its PID, the short command name the table lists, and its folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub pid: u32,
    pub command: String,
    pub folder: PathBuf,
}

/// What Sonata reads of a process: its command line, the file name of its executable, its parent, when it started,
/// and two variables of its environment. No other variable is kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    pub argv: Vec<String>,
    pub executable: String,
    pub parent: Option<u32>,
    /// When it started, as the system counts it: a PID that another program got starts at another time.
    pub started: Option<u64>,
    /// `SBOT_SOCKET`.
    pub socket: Option<String>,
    /// `HERDR_PANE_ID`.
    pub pane: Option<String>,
}

/// The processes of this machine, as Sonata may see and signal them.
pub trait ProcessTable: Send + Sync {
    /// The processes whose working folder is `folder` or inside it. `folder` is canonical.
    fn in_folder(&self, folder: &Path) -> Vec<Found>;
    /// The working folder of `pid` now; None when it is gone or can't be read.
    fn folder(&self, pid: u32) -> Option<PathBuf>;
    /// What Sonata reads of `pid` now; None when it is gone or can't be read, as another user's process.
    fn read(&self, pid: u32) -> Option<Info>;
    /// `pid` is still running: neither gone nor ended and waiting for its parent.
    fn alive(&self, pid: u32) -> bool;
    /// Sends `signal` to `pid` alone; false when it could not.
    fn signal(&self, pid: u32, signal: Signal) -> bool;
}

/// Who this app is to the processes: the socket its bots' terminals carry, its own process, and the folder of its
/// bots, canonical, where a pane's shell and a bot's CLI work.
pub struct Sonata<'a> {
    pub socket: &'a str,
    pub own: u32,
    pub bots_root: &'a Path,
}

/// What stopping the programs in a folder did: the names of those it stopped, and of those it left running.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Stopped {
    pub stopped: Vec<String>,
    pub left: Vec<String>,
}

impl Sonata<'_> {
    /// Sonata itself, or launchd: never signalled, never named.
    fn itself(&self, pid: u32) -> bool {
        pid <= 1 || pid == self.own
    }
}

/// The pane of the bot that started a process, when a bot of this app did: the process carries this app's socket, or
/// the nearest process above it that carries a socket at all carries this app's. macOS shows no other process the
/// environment of its own programs, such as `/bin/zsh` that a bot's CLI runs a command in, and a program may clear
/// its environment; what it starts is still the bot's. None when it carries another app's socket, when Sonata or
/// launchd is reached first, or when a process on the way can't be read.
fn started_by_bot(table: &dyn ProcessTable, info: &Info, sonata: &Sonata) -> Option<Option<String>> {
    let mut at = info.clone();
    for _ in 0..LINEAGE_MAX {
        match at.socket.as_deref() {
            Some(socket) if socket == sonata.socket => return Some(at.pane),
            Some(_) => return None,
            None => {}
        }
        let parent = at.parent.filter(|pid| !sonata.itself(*pid))?;
        at = table.read(parent)?;
    }
    None
}

/// Stops the programs a bot started that work in `folder`, as the module says, and names the others there.
pub fn stop_bot_programs(table: &dyn ProcessTable, folder: &Path, sonata: &Sonata, wait: Duration) -> Stopped {
    let mut done = Stopped::default();
    let mut termed: Vec<(u32, Info, String)> = Vec::new();
    for found in table.in_folder(folder) {
        if sonata.itself(found.pid) {
            continue;
        }
        let info = table.read(found.pid);
        let name = program_name(info.as_ref(), &found.command);
        let bots =
            |info: &Info| started_by_bot(table, info, sonata).is_some() && !pane_own(table, &found, info, sonata);
        let Some(info) = info.filter(bots) else {
            done.left.push(name);
            continue;
        };
        if !still_the_bots(table, found.pid, folder, &info, sonata) {
            tracing::info!(pid = found.pid, program = %name, "a bot's program changed before Sonata stopped it; it is spared");
            continue;
        }
        if table.signal(found.pid, Signal::Term) {
            termed.push((found.pid, info, name));
        } else {
            tracing::warn!(pid = found.pid, program = %name, "could not send TERM to a program a bot left running");
        }
    }
    let deadline = Instant::now() + wait;
    while termed.iter().any(|(pid, ..)| table.alive(*pid)) && Instant::now() < deadline {
        std::thread::sleep(STOP_POLL);
    }
    for (pid, info, name) in termed {
        if still_the_bots(table, pid, folder, &info, sonata) {
            if table.signal(pid, Signal::Kill) {
                tracing::info!(pid, program = %name, "a bot's program still ran after TERM; Sonata sent KILL");
                done.stopped.push(name);
            } else {
                tracing::warn!(pid, program = %name, "could not send KILL to a program a bot left running");
            }
        } else if table.alive(pid) {
            tracing::info!(pid, program = %name, "a program that got TERM changed before KILL; it is spared");
        } else {
            done.stopped.push(name);
        }
    }
    done
}

/// The programs a bot left running in `folder`, in its panes `panes`, by name; none is signalled.
pub fn bot_programs(table: &dyn ProcessTable, folder: &Path, sonata: &Sonata, panes: &[String]) -> Vec<String> {
    table
        .in_folder(folder)
        .into_iter()
        .filter(|found| !sonata.itself(found.pid))
        .filter_map(|found| {
            let info = table.read(found.pid)?;
            let pane = started_by_bot(table, &info, sonata)??;
            let bots = panes.contains(&pane) && !pane_own(table, &found, &info, sonata);
            bots.then(|| program_name(Some(&info), &found.command))
        })
        .collect()
}

/// `pid` still works in `folder` and is still the program found there: a bot's, with the same socket and pane,
/// started at the same time. Read again just before each signal, since a PID another program got would match by
/// number alone.
fn still_the_bots(table: &dyn ProcessTable, pid: u32, folder: &Path, before: &Info, sonata: &Sonata) -> bool {
    let same = |now: &Info| (&now.socket, &now.pane, now.started) == (&before.socket, &before.pane, before.started);
    table.folder(pid).is_some_and(|now| now.starts_with(folder))
        && table.read(pid).is_some_and(|now| same(&now) && started_by_bot(table, &now, sonata).is_some())
}

/// Herdr itself, a pane's shell or a bot's CLI, which work in the bot's own folder: Herdr, a process up to
/// `PANE_DEPTH` below it, or one working in the bots' folder. Never signalled, wherever it works.
fn pane_own(table: &dyn ProcessTable, found: &Found, info: &Info, sonata: &Sonata) -> bool {
    if is_herdr(info) || found.folder.starts_with(sonata.bots_root) {
        return true;
    }
    let mut parent = info.parent;
    for _ in 0..PANE_DEPTH {
        let Some(above) = parent.filter(|pid| *pid > 1).and_then(|pid| table.read(pid)) else { return false };
        if is_herdr(&above) {
            return true;
        }
        parent = above.parent;
    }
    false
}

fn is_herdr(info: &Info) -> bool {
    info.executable == HERDR || info.argv.first().is_some_and(|first| file_name(first) == HERDR)
}

/// The last part of a path, as a command line names its program.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// A program's name for a notice: its command line on one line, with its executable's file name and not its folder,
/// cut to `NAME_MAX` characters. The table's command name when its command line can't be read.
pub fn program_name(info: Option<&Info>, command: &str) -> String {
    let argv = info.map(|info| &info.argv).filter(|argv| argv.iter().any(|arg| !arg.trim().is_empty()));
    let words: Vec<&str> = match argv {
        // A program that rewrote its title has it, spaces and all, in place of the first argument.
        Some(argv) => argv
            .iter()
            .enumerate()
            .map(|(i, arg)| if i == 0 && !arg.contains(char::is_whitespace) { file_name(arg) } else { arg })
            .collect(),
        None => vec![command],
    };
    let line: String = words.iter().flat_map(|word| word.split_whitespace()).collect::<Vec<_>>().join(" ");
    let line: String = line.chars().filter(|c| !c.is_control()).collect();
    if line.chars().count() <= NAME_MAX {
        return line;
    }
    line.chars().take(NAME_MAX - 1).chain(['…']).collect()
}

/// The programs' names for a notice, each quoted as a bot's words (`inline_quoted`) and once, up to `NAMES_SHOWN`.
pub fn quoted_names(names: &[String]) -> String {
    let mut unique: Vec<&str> = Vec::new();
    for name in names {
        if !unique.contains(&name.as_str()) {
            unique.push(name);
        }
    }
    let mut shown: Vec<String> = unique.iter().take(NAMES_SHOWN).map(|name| inline_quoted(name)).collect();
    if unique.len() > NAMES_SHOWN {
        shown.push("…".into());
    }
    shown.join(", ")
}

/// The processes `lsof -F pcn` lists, each with its command name and the folder its `n` line names.
pub fn parse_lsof(output: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let (mut pid, mut command) = (None, String::new());
    for line in output.lines() {
        if let Some(number) = line.strip_prefix('p') {
            (pid, command) = (number.parse().ok(), String::new());
        } else if let Some(name) = line.strip_prefix('c') {
            command = name.to_string();
        } else if let (Some(folder), Some(pid)) = (line.strip_prefix('n'), pid) {
            found.push(Found { pid, command: command.clone(), folder: folder.into() });
        }
    }
    found
}

/// A process's command line and environment from what `sysctl(KERN_PROCARGS2)` gives: the argument count, the
/// executable's path, padding, the arguments, then the environment, each ending in a NUL. Empty entries after the
/// arguments are skipped: a program that wrote a shorter title over its arguments leaves NULs there.
pub fn parse_procargs(buffer: &[u8]) -> Option<(String, Vec<String>, Vec<String>)> {
    let count = usize::try_from(i32::from_ne_bytes(buffer.get(..4)?.try_into().ok()?)).ok()?;
    let rest = &buffer[4..];
    let end = rest.iter().position(|b| *b == 0)?;
    let executable = String::from_utf8_lossy(&rest[..end]).into_owned();
    let rest = &rest[end..];
    let rest = &rest[rest.iter().position(|b| *b != 0).unwrap_or(rest.len())..];
    let mut strings = rest.split(|b| *b == 0).map(|s| String::from_utf8_lossy(s).into_owned());
    let argv: Vec<String> = strings.by_ref().take(count).collect();
    let environment = strings.filter(|s| !s.is_empty()).collect();
    Some((executable, argv, environment))
}

/// The state, parent and start time in `/proc/<pid>/stat`. The command name between the brackets may hold anything,
/// so the fields are read after its last `)`.
pub fn parse_stat(text: &str) -> Option<(char, u32, u64)> {
    let (_, after) = text.rsplit_once(')')?;
    let fields: Vec<&str> = after.split_whitespace().collect();
    let state = fields.first()?.chars().next()?;
    let parent = fields.get(1)?.parse().ok()?;
    // Field 22 of the line, the 20th after the name.
    let started = fields.get(19)?.parse().ok()?;
    Some((state, parent, started))
}

/// The values of `SBOT_SOCKET` and `HERDR_PANE_ID` among `environment`'s `NAME=value` entries; nothing else is kept.
pub fn marks(environment: &[String]) -> (Option<String>, Option<String>) {
    let value = |name: &str| {
        environment.iter().find_map(|entry| entry.strip_prefix(name)?.strip_prefix('=').map(str::to_string))
    };
    (value(SOCKET_VAR), value(PANE_VAR))
}

/// The PID `kill(2)` gets for `pid`: never 0 or 1, and never one that reads as negative. Those would name a process
/// group, every process of the user, or launchd.
fn signal_target(pid: u32) -> Option<i32> {
    i32::try_from(pid).ok().filter(|pid| *pid > 1)
}

/// The machine's own process table.
#[derive(Debug, Default)]
pub struct SystemProcesses;

impl ProcessTable for SystemProcesses {
    fn in_folder(&self, folder: &Path) -> Vec<Found> {
        os::in_folder(folder)
    }

    fn folder(&self, pid: u32) -> Option<PathBuf> {
        os::folder(pid)
    }

    fn read(&self, pid: u32) -> Option<Info> {
        os::read(pid)
    }

    fn alive(&self, pid: u32) -> bool {
        os::alive(pid)
    }

    fn signal(&self, pid: u32, signal: Signal) -> bool {
        signal_target(pid).is_some_and(|pid| send(pid, signal))
    }
}

/// `kill(2)` to one process (`signal_target`).
#[cfg(unix)]
fn send(pid: i32, signal: Signal) -> bool {
    let number = match signal {
        Signal::Term => libc::SIGTERM,
        Signal::Kill => libc::SIGKILL,
    };
    // SAFETY: kill(2) takes two integers and touches no memory of ours.
    unsafe { libc::kill(pid, number) == 0 }
}

#[cfg(not(unix))]
fn send(_pid: i32, _signal: Signal) -> bool {
    false
}

#[cfg(target_os = "macos")]
mod os {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::sync::Once;

    use super::*;

    /// The system's own lsof, never one found on the PATH.
    const LSOF: &str = "/usr/sbin/lsof";
    const LSOF_TIMEOUT: Duration = Duration::from_secs(10);
    static LSOF_FAILED: Once = Once::new();

    pub fn in_folder(folder: &Path) -> Vec<Found> {
        let Some(output) = lsof(&["-n", "-P", "-w", "-d", "cwd", "-F", "pcn"]) else { return Vec::new() };
        parse_lsof(&output).into_iter().filter(|found| found.folder.starts_with(folder)).collect()
    }

    pub fn folder(pid: u32) -> Option<PathBuf> {
        let pid_text = pid.to_string();
        let output = lsof(&["-n", "-P", "-w", "-a", "-p", &pid_text, "-d", "cwd", "-F", "pcn"])?;
        parse_lsof(&output).into_iter().find(|found| found.pid == pid).map(|found| found.folder)
    }

    pub fn read(pid: u32) -> Option<Info> {
        let (executable, argv, environment) = parse_procargs(&procargs(pid)?)?;
        let (socket, pane) = marks(&environment);
        let bsd = bsd_info(pid);
        Some(Info {
            argv,
            executable: file_name(&executable).to_string(),
            parent: bsd.map(|info| info.pbi_ppid),
            started: bsd.map(|info| info.pbi_start_tvsec.saturating_mul(1_000_000) + info.pbi_start_tvusec),
            socket,
            pane,
        })
    }

    /// A process that ended and waits for its parent answers no query: only `kill(pid, 0)` still finds it.
    pub fn alive(pid: u32) -> bool {
        short_info(pid).is_some_and(|info| info.pbsi_status != libc::SZOMB)
    }

    /// The process's arguments and environment, as `ps -E` reads them: only the user's own processes can be read.
    fn procargs(pid: u32) -> Option<Vec<u8>> {
        let pid = libc::c_int::try_from(pid).ok()?;
        let mut max: libc::c_int = 0;
        let mut size = std::mem::size_of::<libc::c_int>();
        let mut name = [libc::CTL_KERN, libc::KERN_ARGMAX];
        // SAFETY: `max` is a c_int and `size` says so; nothing is written to the kernel.
        let read = unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                2,
                (&mut max as *mut libc::c_int).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        let max = usize::try_from(max).ok().filter(|max| read == 0 && *max > 0)?;
        let mut buffer = vec![0u8; max];
        let mut size = buffer.len();
        let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        // SAFETY: `buffer` holds `size` bytes; the kernel writes at most that many and sets `size` to how many.
        let read = unsafe {
            libc::sysctl(name.as_mut_ptr(), 3, buffer.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0)
        };
        if read != 0 || size > buffer.len() {
            return None;
        }
        buffer.truncate(size);
        Some(buffer)
    }

    fn bsd_info(pid: u32) -> Option<libc::proc_bsdinfo> {
        let pid = libc::c_int::try_from(pid).ok()?;
        let size = libc::c_int::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).ok()?;
        // SAFETY: proc_bsdinfo is plain data, for which all zeroes is a value.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is `size` bytes, as proc_pidinfo is told.
        let read = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size)
        };
        (read == size).then_some(info)
    }

    fn short_info(pid: u32) -> Option<libc::proc_bsdshortinfo> {
        let pid = libc::c_int::try_from(pid).ok()?;
        let size = libc::c_int::try_from(std::mem::size_of::<libc::proc_bsdshortinfo>()).ok()?;
        // SAFETY: proc_bsdshortinfo is plain data, for which all zeroes is a value.
        let mut info: libc::proc_bsdshortinfo = unsafe { std::mem::zeroed() };
        let buffer = (&mut info as *mut libc::proc_bsdshortinfo).cast();
        // SAFETY: `info` is `size` bytes, as proc_pidinfo is told.
        let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO, 0, buffer, size) };
        (read == size).then_some(info)
    }

    /// `lsof args`, with no shell, within `LSOF_TIMEOUT`: its output whatever its exit status, since it also exits
    /// with 1 when a process it was asked about is gone.
    fn lsof(args: &[&str]) -> Option<String> {
        let spawned =
            Command::new(LSOF).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                LSOF_FAILED.call_once(|| {
                    tracing::warn!(%error, "could not run lsof, so Sonata can't see the programs running in a copy of the code")
                });
                return None;
            }
        };
        let mut stdout = child.stdout.take()?;
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stdout.read_to_end(&mut bytes);
            bytes
        });
        let deadline = Instant::now() + LSOF_TIMEOUT;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    tracing::warn!(
                        seconds = LSOF_TIMEOUT.as_secs(),
                        "lsof took too long and was stopped; Sonata sees no program in the copy this time"
                    );
                    return None;
                }
            }
        }
        reader.join().ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::*;

    pub fn in_folder(folder: &Path) -> Vec<Found> {
        let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
        entries
            .flatten()
            .filter_map(|entry| {
                let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
                let works_in = self::folder(pid)?;
                works_in.starts_with(folder).then(|| Found { pid, command: command(pid), folder: works_in })
            })
            .collect()
    }

    pub fn folder(pid: u32) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
    }

    pub fn read(pid: u32) -> Option<Info> {
        let argv = nul_separated(&std::fs::read(format!("/proc/{pid}/cmdline")).ok()?);
        let environment = std::fs::read(format!("/proc/{pid}/environ")).map(|bytes| nul_separated(&bytes));
        let (socket, pane) = marks(&environment.unwrap_or_default());
        let (_, parent, started) = stat(pid)?;
        let executable = std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
            .unwrap_or_else(|| command(pid));
        Some(Info { argv, executable, parent: Some(parent), started: Some(started), socket, pane })
    }

    pub fn alive(pid: u32) -> bool {
        stat(pid).is_some_and(|(state, ..)| !matches!(state, 'Z' | 'X' | 'x'))
    }

    fn stat(pid: u32) -> Option<(char, u32, u64)> {
        parse_stat(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
    }

    fn command(pid: u32) -> String {
        std::fs::read_to_string(format!("/proc/{pid}/comm")).map(|name| name.trim_end().to_string()).unwrap_or_default()
    }

    fn nul_separated(bytes: &[u8]) -> Vec<String> {
        bytes.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect()
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod os {
    use super::*;

    static SAID: std::sync::Once = std::sync::Once::new();

    pub fn in_folder(_folder: &Path) -> Vec<Found> {
        SAID.call_once(|| {
            tracing::warn!(
                "Sonata can't see the programs running in a copy of the code on this system, so it stops none"
            )
        });
        Vec::new()
    }

    pub fn folder(_pid: u32) -> Option<PathBuf> {
        None
    }

    pub fn read(_pid: u32) -> Option<Info> {
        None
    }

    pub fn alive(_pid: u32) -> bool {
        false
    }
}

#[cfg(any(test, feature = "test-util"))]
pub use fake::{Confined, FakeProcess, FakeProcesses, Sent};

#[cfg(any(test, feature = "test-util"))]
mod fake {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::{Arc, Mutex};

    use super::*;

    /// A made-up process for `FakeProcesses`.
    #[derive(Debug, Clone, Default)]
    pub struct FakeProcess {
        pub folder: PathBuf,
        pub info: Info,
        /// It ends only on KILL.
        pub ignores_term: bool,
        /// What it is once Sonata has read it after listing it: a program that moved to another folder, or another
        /// program that got its PID.
        pub then: Option<(PathBuf, Info)>,
        /// What it is once it got TERM, when it ignores TERM.
        pub after_term: Option<(PathBuf, Info)>,
    }

    #[derive(Default)]
    struct State {
        processes: BTreeMap<u32, FakeProcess>,
        listed: BTreeSet<u32>,
        signals: Vec<(u32, Signal)>,
        scans: u32,
    }

    /// A process table for tests: its processes are made up, and a signal changes only the table.
    #[derive(Default)]
    pub struct FakeProcesses {
        state: Mutex<State>,
    }

    impl FakeProcesses {
        pub fn new() -> Arc<Self> {
            Arc::new(Self::default())
        }

        pub fn add(&self, pid: u32, process: FakeProcess) {
            self.state.lock().unwrap().processes.insert(pid, process);
        }

        /// Every signal sent, in order.
        pub fn signals(&self) -> Vec<(u32, Signal)> {
            self.state.lock().unwrap().signals.clone()
        }

        /// How many times a folder was looked in.
        pub fn scans(&self) -> u32 {
            self.state.lock().unwrap().scans
        }

        pub fn running(&self, pid: u32) -> bool {
            self.state.lock().unwrap().processes.contains_key(&pid)
        }
    }

    impl ProcessTable for FakeProcesses {
        fn in_folder(&self, folder: &Path) -> Vec<Found> {
            let mut state = self.state.lock().unwrap();
            state.scans += 1;
            let found: Vec<Found> = state
                .processes
                .iter()
                .filter(|(_, p)| p.folder.starts_with(folder))
                .map(|(pid, p)| Found { pid: *pid, command: p.info.executable.clone(), folder: p.folder.clone() })
                .collect();
            state.listed.extend(found.iter().map(|f| f.pid));
            found
        }

        fn folder(&self, pid: u32) -> Option<PathBuf> {
            self.state.lock().unwrap().processes.get(&pid).map(|p| p.folder.clone())
        }

        fn read(&self, pid: u32) -> Option<Info> {
            let mut state = self.state.lock().unwrap();
            let listed = state.listed.contains(&pid);
            let process = state.processes.get_mut(&pid)?;
            let info = process.info.clone();
            if let Some((folder, then)) = process.then.take().filter(|_| listed) {
                (process.folder, process.info) = (folder, then);
            }
            Some(info)
        }

        fn alive(&self, pid: u32) -> bool {
            self.running(pid)
        }

        fn signal(&self, pid: u32, signal: Signal) -> bool {
            let mut state = self.state.lock().unwrap();
            state.signals.push((pid, signal));
            let Some(process) = state.processes.get_mut(&pid) else { return false };
            match signal {
                Signal::Term if process.ignores_term => {
                    if let Some((folder, info)) = process.after_term.take() {
                        (process.folder, process.info) = (folder, info);
                    }
                }
                Signal::Term | Signal::Kill => {
                    state.processes.remove(&pid);
                }
            }
            true
        }
    }

    /// A signal `Confined` let through, and whether the path it watches was there when it was sent.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Sent {
        pub pid: u32,
        pub signal: Signal,
        pub watched_there: bool,
    }

    /// A process table that lets signals through only to the PIDs a test started, and keeps every signal asked for.
    pub struct Confined<T> {
        inner: T,
        allowed: Mutex<BTreeSet<u32>>,
        watched: Option<PathBuf>,
        sent: Mutex<Vec<Sent>>,
        refused: Mutex<Vec<(u32, Signal)>>,
    }

    impl<T: ProcessTable> Confined<T> {
        pub fn new(inner: T, watched: Option<PathBuf>) -> Arc<Self> {
            Arc::new(Self {
                inner,
                allowed: Mutex::new(BTreeSet::new()),
                watched,
                sent: Mutex::new(Vec::new()),
                refused: Mutex::new(Vec::new()),
            })
        }

        /// Lets signals through to `pid`, a process the test started.
        pub fn allow(&self, pid: u32) {
            self.allowed.lock().unwrap().insert(pid);
        }

        pub fn sent(&self) -> Vec<Sent> {
            self.sent.lock().unwrap().clone()
        }

        /// The signals asked for a PID the test did not start, which were not sent.
        pub fn refused(&self) -> Vec<(u32, Signal)> {
            self.refused.lock().unwrap().clone()
        }
    }

    impl<T: ProcessTable> ProcessTable for Confined<T> {
        fn in_folder(&self, folder: &Path) -> Vec<Found> {
            self.inner.in_folder(folder)
        }

        fn folder(&self, pid: u32) -> Option<PathBuf> {
            self.inner.folder(pid)
        }

        fn read(&self, pid: u32) -> Option<Info> {
            self.inner.read(pid)
        }

        fn alive(&self, pid: u32) -> bool {
            self.inner.alive(pid)
        }

        fn signal(&self, pid: u32, signal: Signal) -> bool {
            if !self.allowed.lock().unwrap().contains(&pid) {
                self.refused.lock().unwrap().push((pid, signal));
                return false;
            }
            let watched_there = self.watched.as_deref().is_some_and(Path::exists);
            self.sent.lock().unwrap().push(Sent { pid, signal, watched_there });
            self.inner.signal(pid, signal)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOCKET: &str = "/data dir/bridge.sock";
    const COPY: &str = "/data dir/deliveries/p/t";

    fn sonata() -> Sonata<'static> {
        Sonata { socket: SOCKET, own: 7, bots_root: Path::new("/bots") }
    }

    fn info(argv: &[&str], socket: Option<&str>, pane: Option<&str>) -> Info {
        let executable = argv.first().map(|a| a.rsplit('/').next().unwrap_or(a).to_string()).unwrap_or_default();
        Info {
            argv: argv.iter().map(|a| a.to_string()).collect(),
            executable,
            parent: Some(1),
            started: Some(1_000),
            socket: socket.map(str::to_string),
            pane: pane.map(str::to_string),
        }
    }

    fn running(folder: &str, info: Info) -> FakeProcess {
        FakeProcess { folder: folder.into(), info, ..FakeProcess::default() }
    }

    fn bots(argv: &[&str]) -> FakeProcess {
        running(&format!("{COPY}/code"), info(argv, Some(SOCKET), Some("w1:p2")))
    }

    fn stop(table: &FakeProcesses) -> Stopped {
        stop_bot_programs(table, Path::new(COPY), &sonata(), Duration::ZERO)
    }

    #[test]
    fn lsof_lines_give_each_process_its_command_and_working_folder() {
        let output = "p12\ncnode\nfcwd\nn/data dir/deliveries/p/t/code\np13\ncvim\nfcwd\nn/Users/me\np14\ncgone\n";
        assert_eq!(
            parse_lsof(output),
            vec![
                Found { pid: 12, command: "node".into(), folder: "/data dir/deliveries/p/t/code".into() },
                Found { pid: 13, command: "vim".into(), folder: "/Users/me".into() },
            ]
        );
    }

    #[test]
    fn procargs_give_the_command_line_and_the_environment_apart() {
        let mut buffer = 3i32.to_ne_bytes().to_vec();
        buffer.extend(b"/usr/local/bin/node\0\0\0\0");
        buffer.extend(b"node\0SBOT_SOCKET=/fake\0server.js\0");
        buffer.extend(b"PATH=/bin\0SBOT_SOCKET=/data dir/bridge.sock\0HERDR_PANE_ID=w1:p2\0\0executable_path=x\0");
        let (executable, argv, environment) = parse_procargs(&buffer).expect("a command line");
        assert_eq!(executable, "/usr/local/bin/node");
        assert_eq!(argv, ["node", "SBOT_SOCKET=/fake", "server.js"]);
        assert_eq!(marks(&environment), (Some(SOCKET.to_string()), Some("w1:p2".to_string())));
    }

    #[test]
    fn a_retitled_command_line_still_leaves_the_environment_readable() {
        // npm writes "npm start" over its arguments and blanks the rest of them.
        let mut buffer = 3i32.to_ne_bytes().to_vec();
        buffer.extend(b"/usr/local/bin/node\0\0\0");
        buffer.extend(b"npm start\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
        buffer.extend(b"SBOT_SOCKET=/data dir/bridge.sock\0");
        let (_, argv, environment) = parse_procargs(&buffer).expect("a command line");
        assert_eq!(argv.iter().filter(|a| !a.is_empty()).collect::<Vec<_>>(), ["npm start"]);
        assert_eq!(marks(&environment).0.as_deref(), Some(SOCKET));
    }

    #[test]
    fn a_short_or_broken_buffer_reads_as_nothing() {
        assert_eq!(parse_procargs(b"\x01\0"), None);
        assert_eq!(parse_procargs(&(-1i32).to_ne_bytes()), None);
    }

    #[test]
    fn only_the_two_variables_are_kept_and_a_longer_name_is_another_variable() {
        let environment =
            ["SBOT_SOCKET_OLD=/x", "TOKEN=secret", "HERDR_PANE_ID=w2:p1", "SBOT_SOCKET=/s"].map(String::from);
        assert_eq!(marks(&environment), (Some("/s".into()), Some("w2:p1".into())));
        assert_eq!(marks(&["TOKEN=secret".to_string()]), (None, None));
    }

    #[test]
    fn stat_gives_the_state_the_parent_and_the_start_time() {
        let stat = "4242 (node (a) b) S 77 4242 4242 0 -1 4194560 1 0 0 0 0 0 0 0 20 0 1 0 987654 1000 10 18446744073709551615";
        assert_eq!(parse_stat(stat), Some(('S', 77, 987654)));
        assert_eq!(parse_stat("4242 (zombie) Z 1"), None);
        assert_eq!(parse_stat("garbage"), None);
    }

    #[test]
    fn a_program_is_named_by_its_command_line_on_one_line_and_cut_short() {
        let server = info(&["/usr/local/bin/node", "server.js"], None, None);
        assert_eq!(program_name(Some(&server), "node"), "node server.js");
        let shell = info(&["sh", "-c", "PORT=4178 npm start\n echo  done"], None, None);
        assert_eq!(program_name(Some(&shell), "sh"), "sh -c PORT=4178 npm start echo done");
        let long = info(&["node", &"x".repeat(80)], None, None);
        let name = program_name(Some(&long), "node");
        assert_eq!(name.chars().count(), NAME_MAX);
        assert!(name.ends_with('…'), "{name}");
        let retitled = Info { argv: vec!["npm start".into(), String::new(), String::new()], ..Info::default() };
        assert_eq!(program_name(Some(&retitled), "node"), "npm start");
        assert_eq!(program_name(None, "vim"), "vim");
    }

    #[test]
    fn names_are_quoted_once_each_and_only_the_first_ones_shown() {
        let names = ["npm start", "node -e \"listen()\"", "npm start"].map(String::from);
        assert_eq!(quoted_names(&names), "“npm start”, “node -e listen()”");
        let many: Vec<String> = (1..=7).map(|n| format!("sleep {n}")).collect();
        assert_eq!(quoted_names(&many), "“sleep 1”, “sleep 2”, “sleep 3”, “sleep 4”, “sleep 5”, …");
    }

    #[test]
    fn a_bots_program_gets_term_and_the_others_in_the_folder_are_left_running() {
        let table = FakeProcesses::default();
        table.add(100, bots(&["node", "server.js"]));
        table.add(101, running(&format!("{COPY}/code/src"), info(&["vim", "page.js"], None, None)));
        table.add(102, running(&format!("{COPY}/code"), info(&["node", "other.js"], Some("/other/bridge.sock"), None)));
        table.add(103, running("/Users/me", info(&["node", "elsewhere.js"], Some(SOCKET), Some("w1:p2"))));

        let stopped = stop(&table);

        assert_eq!(table.signals(), [(100, Signal::Term)]);
        assert_eq!(stopped.stopped, ["node server.js"]);
        assert_eq!(stopped.left, ["vim page.js", "node other.js"]);
        assert!(table.running(101) && table.running(102) && table.running(103));
    }

    #[test]
    fn a_program_that_ignores_term_gets_kill_after_the_wait() {
        let table = FakeProcesses::default();
        table.add(100, FakeProcess { ignores_term: true, ..bots(&["node", "server.js"]) });

        let stopped = stop(&table);

        assert_eq!(table.signals(), [(100, Signal::Term), (100, Signal::Kill)]);
        assert_eq!(stopped.stopped, ["node server.js"]);
        assert!(!table.running(100));
    }

    #[test]
    fn the_wait_ends_as_soon_as_the_programs_are_gone() {
        let table = FakeProcesses::default();
        table.add(100, bots(&["node", "server.js"]));
        let begun = Instant::now();
        stop_bot_programs(&table, Path::new(COPY), &sonata(), STOP_WAIT);
        assert!(begun.elapsed() < Duration::from_secs(1), "{:?}", begun.elapsed());
    }

    #[test]
    fn a_program_that_moved_out_of_the_folder_after_the_scan_is_spared() {
        let table = FakeProcesses::default();
        let moved = info(&["node", "server.js"], Some(SOCKET), Some("w1:p2"));
        table.add(100, FakeProcess { then: Some(("/Users/me".into(), moved)), ..bots(&["node", "server.js"]) });

        let stopped = stop(&table);

        assert_eq!(table.signals(), []);
        assert_eq!(stopped, Stopped::default());
    }

    #[test]
    fn a_pid_another_program_got_after_the_scan_is_spared() {
        for other in [
            info(&["node", "server.js"], None, None),
            Info { started: Some(2_000), ..info(&["node", "server.js"], Some(SOCKET), Some("w1:p2")) },
        ] {
            let table = FakeProcesses::default();
            let folder = PathBuf::from(format!("{COPY}/code"));
            table.add(100, FakeProcess { then: Some((folder, other)), ..bots(&["node", "server.js"]) });

            stop(&table);

            assert_eq!(table.signals(), []);
            assert!(table.running(100));
        }
    }

    #[test]
    fn kill_goes_only_to_a_program_that_is_still_the_bots_right_before_it() {
        let table = FakeProcesses::default();
        let moved = info(&["node", "server.js"], Some(SOCKET), Some("w1:p2"));
        table.add(
            100,
            FakeProcess {
                ignores_term: true,
                after_term: Some(("/Users/me".into(), moved)),
                ..bots(&["node", "server.js"])
            },
        );

        let stopped = stop(&table);

        assert_eq!(table.signals(), [(100, Signal::Term)]);
        assert!(table.running(100));
        assert_eq!(stopped.stopped, Vec::<String>::new());
    }

    #[test]
    fn herdr_a_panes_shell_a_bots_cli_and_sonata_are_never_signalled() {
        let table = FakeProcesses::default();
        let ours =
            |argv: &[&str], parent: u32| Info { parent: Some(parent), ..info(argv, Some(SOCKET), Some("w1:p2")) };
        let in_copy = |info: Info| running(&format!("{COPY}/code"), info);
        table.add(200, in_copy(ours(&["/Applications/Sonata.app/runtime/herdr", "server"], 1)));
        table.add(201, in_copy(ours(&["-zsh"], 200)));
        table.add(202, in_copy(ours(&["claude", "--resume"], 201)));
        table.add(203, in_copy(ours(&["node", "server.js"], 202)));
        table.add(7, in_copy(ours(&["sonata"], 1)));
        table.add(1, in_copy(ours(&["launchd"], 0)));

        let stopped = stop(&table);

        assert_eq!(table.signals(), [(203, Signal::Term)]);
        assert_eq!(stopped.stopped, ["node server.js"]);
        assert_eq!(stopped.left, ["herdr server", "-zsh", "claude --resume"]);
    }

    #[test]
    fn a_process_in_the_bots_folder_is_never_signalled() {
        let table = FakeProcesses::default();
        table.add(100, running("/bots/dev-writer", info(&["claude"], Some(SOCKET), Some("w1:p2"))));
        let sonata = Sonata { bots_root: Path::new("/bots"), ..sonata() };

        stop_bot_programs(&table, Path::new("/bots"), &sonata, Duration::ZERO);

        assert_eq!(table.signals(), []);
    }

    #[test]
    fn a_program_whose_environment_cant_be_read_is_the_bots_whose_cli_started_it() {
        let table = FakeProcesses::default();
        // The bot's CLI works in its own folder; macOS hides the environment of /bin/zsh, which runs its command.
        let cli = Info { parent: Some(1), ..info(&["claude"], Some(SOCKET), Some("w1:p2")) };
        table.add(300, running("/bots/dev-writer", cli));
        let wrapper = Info { parent: Some(300), ..info(&["/bin/zsh", "-c", "npm start"], None, None) };
        table.add(301, running(&format!("{COPY}/code"), wrapper));
        let other = Info { parent: Some(1), ..info(&["other-app"], Some("/other/bridge.sock"), Some("w9:p1")) };
        table.add(400, running("/Users/me", other));
        let theirs = Info { parent: Some(400), ..info(&["/bin/zsh", "-c", "make serve"], None, None) };
        table.add(401, running(&format!("{COPY}/code"), theirs));
        let orphan = Info { parent: Some(1), ..info(&["/bin/zsh", "-c", "tail -f log"], None, None) };
        table.add(402, running(&format!("{COPY}/code"), orphan));

        let named = bot_programs(&table, Path::new(COPY), &sonata(), &["w1:p2".to_string()]);
        let stopped = stop(&table);

        assert_eq!(named, ["zsh -c npm start"]);
        assert_eq!(table.signals(), [(301, Signal::Term)]);
        assert_eq!(stopped.stopped, ["zsh -c npm start"]);
        assert_eq!(stopped.left, ["zsh -c make serve", "zsh -c tail -f log"]);
    }

    #[test]
    fn a_program_whose_bot_cli_is_gone_by_the_signal_is_spared() {
        let table = FakeProcesses::default();
        table.add(300, running("/bots/dev-writer", info(&["claude"], Some(SOCKET), Some("w1:p2"))));
        let wrapper = Info { parent: Some(300), ..info(&["/bin/zsh", "-c", "npm start"], None, None) };
        let orphaned = Info { parent: Some(1), ..wrapper.clone() };
        let folder = PathBuf::from(format!("{COPY}/code"));
        table.add(301, FakeProcess { then: Some((folder, orphaned)), ..running(&format!("{COPY}/code"), wrapper) });

        stop(&table);

        assert_eq!(table.signals(), []);
    }

    #[test]
    fn at_a_steps_end_only_its_bots_programs_are_named_and_none_is_signalled() {
        let table = FakeProcesses::default();
        table.add(100, bots(&["node", "server.js"]));
        table.add(101, running(&format!("{COPY}/code"), info(&["node", "other.js"], Some(SOCKET), Some("w1:p3"))));
        table.add(102, running(&format!("{COPY}/code"), info(&["vim"], None, Some("w1:p2"))));
        table.add(103, running(&format!("{COPY}/code"), info(&["node", "x.js"], Some("/other.sock"), Some("w1:p2"))));

        let named = bot_programs(&table, Path::new(COPY), &sonata(), &["w1:p2".to_string(), "w1:p9".to_string()]);

        assert_eq!(named, ["node server.js"]);
        assert_eq!(table.signals(), []);
    }

    /// A process a test started, killed and waited for when the test ends, however it ends.
    struct Child(std::process::Child);

    impl Drop for Child {
        fn drop(&mut self) {
            // Once waited for, std signals nothing: the PID may be another program's by then.
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// The test that this test binary runs as a program of the other tests: macOS shows no other process the
    /// environment of its own programs, such as `/bin/sleep`, so the tests start themselves.
    const SLEEPER: &str = "engine::processes::tests::sleeper";

    #[test]
    #[ignore = "a program the other tests start; it waits only when they start it"]
    fn sleeper() {
        if std::env::var_os("SONATA_TEST_SLEEPER").is_some() {
            std::thread::sleep(Duration::from_secs(1919));
        }
    }

    /// This test binary waiting in `sleeper`, in `folder`, with only the variables given.
    fn sleeping(folder: &Path, socket: Option<&str>) -> Child {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", SLEEPER, "--ignored", "--test-threads=1", "--quiet"]);
        command.current_dir(folder).env_clear().env("SONATA_TEST_SLEEPER", "1").env(PANE_VAR, "w1:p2");
        if let Some(socket) = socket {
            command.env(SOCKET_VAR, socket);
        }
        let quiet = || std::process::Stdio::null();
        let child = Child(command.stdin(quiet()).stdout(quiet()).stderr(quiet()).spawn().unwrap());
        // Linux may return from `spawn` just before the program's command line can be read.
        let begun = Instant::now();
        while SystemProcesses.read(child.0.id()).is_none_or(|info| info.argv.is_empty()) {
            assert!(begun.elapsed() < Duration::from_secs(5), "the program's command line can be read");
            std::thread::sleep(Duration::from_millis(5));
        }
        child
    }

    /// Waits up to two seconds for the table to list `pid` in `folder`.
    fn listed(table: &dyn ProcessTable, folder: &Path, pid: u32) -> Option<Found> {
        let begun = Instant::now();
        loop {
            if let Some(found) = table.in_folder(folder).into_iter().find(|f| f.pid == pid) {
                return Some(found);
            }
            if begun.elapsed() > Duration::from_secs(2) {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn the_systems_table_reads_a_tests_sleep_and_stops_it_with_term() {
        let place = tempfile::tempdir().unwrap();
        let copy = place.path().canonicalize().unwrap().join("copy");
        std::fs::create_dir_all(copy.join("src")).unwrap();
        let socket = place.path().join("bridge.sock").display().to_string();
        let mut child = sleeping(&copy.join("src"), Some(&socket));
        let pid = child.0.id();
        let table = Confined::new(SystemProcesses, None);
        table.allow(pid);

        let found = listed(&*table, &copy, pid).expect("the sleep works in the copy");
        assert_eq!(found.folder, copy.join("src"));
        let read = table.read(pid).expect("the test's own process can be read");
        let exe = std::env::current_exe().unwrap().display().to_string();
        assert_eq!(read.argv, [exe.as_str(), "--exact", SLEEPER, "--ignored", "--test-threads=1", "--quiet"]);
        assert_eq!((read.socket.as_deref(), read.pane.as_deref()), (Some(socket.as_str()), Some("w1:p2")));
        assert_eq!(read.parent, Some(std::process::id()));
        assert!(read.started.is_some() && table.alive(pid));

        let bots = place.path().join("bots");
        let sonata = Sonata { socket: &socket, own: std::process::id(), bots_root: &bots };
        let begun = Instant::now();
        let stopped = stop_bot_programs(&*table, &copy, &sonata, STOP_WAIT);

        assert_eq!(stopped, Stopped { stopped: vec![program_name(Some(&read), "")], left: vec![] });
        assert!(stopped.stopped[0].contains("--exact engine::processes::tes"), "{:?}", stopped.stopped);
        assert!(begun.elapsed() < Duration::from_secs(3), "a program ended by TERM is not waited for");
        assert_eq!(table.refused(), []);
        assert_eq!(table.sent().iter().map(|s| (s.pid, s.signal)).collect::<Vec<_>>(), [(pid, Signal::Term)]);
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(child.0.wait().unwrap().signal(), Some(libc::SIGTERM));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn the_systems_table_leaves_a_program_without_the_socket_running() {
        let place = tempfile::tempdir().unwrap();
        let copy = place.path().canonicalize().unwrap().join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        let socket = place.path().join("bridge.sock").display().to_string();
        let mut child = sleeping(&copy, None);
        let pid = child.0.id();
        let table = Confined::new(SystemProcesses, None);
        table.allow(pid);
        listed(&*table, &copy, pid).expect("the sleep works in the copy");
        let name = program_name(table.read(pid).as_ref(), "");

        let bots = place.path().join("bots");
        let sonata = Sonata { socket: &socket, own: std::process::id(), bots_root: &bots };
        let stopped = stop_bot_programs(&*table, &copy, &sonata, STOP_WAIT);
        let named = bot_programs(&*table, &copy, &sonata, &["w1:p2".to_string()]);

        assert_eq!(stopped, Stopped { stopped: vec![], left: vec![name] });
        assert_eq!(named, Vec::<String>::new());
        assert_eq!((table.sent(), table.refused()), (vec![], vec![]));
        assert!(child.0.try_wait().unwrap().is_none(), "still running");
    }

    #[test]
    fn no_signal_goes_to_a_group_every_process_or_launchd() {
        assert_eq!(signal_target(42), Some(42));
        for pid in [0, 1, u32::MAX, i32::MAX as u32 + 1] {
            assert_eq!(signal_target(pid), None, "{pid}");
        }
    }
}
