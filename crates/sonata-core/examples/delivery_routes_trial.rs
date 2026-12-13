//! Opt-in trial of the Development routes (Dev: Quick fix, Dev: Feature and, only when named, Dev: Large feature and
//! Dev: Fix a defect) against a small practice repository, with Sonata's engine in throwaway folders.
//!
//! `--dry` checks the harness itself and starts no AI provider: it builds the practice repository, imports the
//! Development bundle, saves the Delivery setup, checks the routes and creates a Quick fix task without starting
//! it. Its runtime refuses every bot start, so no Herdr pane opens. `--live` runs the scenarios with real Codex and
//! Claude sessions, which costs real tokens; the Large feature costs the most. See docs/development/live-trial.md.
//!
//! The project's deliveries take turns on one branch of Sonata's (docs/development/project-branch.md): each starts
//! where the last one ended. A scenario that needs the practice repository's known bug starts a new branch from main
//! first, as the PM would.
//!
//! It refuses to run unless SONATA_DATA_DIR and SONATA_BOTS_ROOT are fresh folders of one trial folder under
//! /private/tmp/sonata-flow-qa/, so the user's own Sonata data and projects are never touched. The harness acts
//! only as the PM and as the admin who sets the project up, through the engine methods the app's commands call; it
//! never acts as a bot and never writes to the database.
use async_trait::async_trait;
use bridge_proto::receipt::{Check, CheckStatus, Stage, Verdict};
use serde::{Serialize, Serializer};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sonata_core::{
    detect,
    engine::{
        processes::{self, ProcessTable},
        Engine, EngineConfig, ForgeResolver, ImportMode, ImportOutcome, ImportProvider, ImportProviders,
    },
    envelope::code_span,
    model::{
        ApprovalAnswer, Bot, BotStatus, BranchStatus, DeliveryRole, DeliveryRoles, DeliverySettings,
        DeliverySettingsInput, DeliveryTurn, DeliveryView, Forge, Lesson, LessonState, Message, MessageKind,
        ProblemReport, ProjectBranch, ProjectInput, Provider, PublicationInput, ReviewDepth, RunGlance, RunStatus,
        RunView, Session, SetupStatus, TurnState, Visit, BOT_PROGRAMS_RUNNING, COPY_PROGRAMS_LEFT,
        COPY_PROGRAMS_STOPPED, REVIEW_NOT_SKIPPED, USER,
    },
    orchestration::{ExecutionMode, Executor, Orchestration, PartsAction, TaskState},
    paths::AppPaths,
    receipts::RecordedReceipt,
    runtime::{
        herdr::HerdrRuntime, BotRuntime, Inspection, LaunchSpec, RuntimeBot, RuntimeError, RuntimeEvent, RuntimeHealth,
    },
    store::Store,
    work_items::{NewWorkItem, WorkItem},
    CoreError,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Component, Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::sync::broadcast;

type Res<T> = Result<T, String>;

/// The only place a trial may keep its folders.
const ISOLATION: &str = "/private/tmp/sonata-flow-qa";
const BUNDLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../workflow-packs/development/development.sonata.yaml");
const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// The app's English strings, so the PM texts below read as the app shows them.
const EN: &str = include_str!("../../../app/locales/en.json");

const QUICK_FIX: &str = "Dev: Quick fix";
const FEATURE: &str = "Dev: Feature";
const LARGE_FEATURE: &str = "Dev: Large feature";
const FIX_DEFECT: &str = "Dev: Fix a defect";
const ROUTES: [&str; 4] = [QUICK_FIX, FIX_DEFECT, FEATURE, LARGE_FEATURE];
const WRITER: &str = "dev-writer";
const REVIEWER: &str = "dev-reviewer";
const QA: &str = "dev-qa";

const DEFAULT_PORT: u16 = 4178;
const POLL: Duration = Duration::from_secs(5);
const HEARTBEAT: Duration = Duration::from_secs(60);
/// As the app: `main.rs` WATCHDOG_EVERY and LOGIN_SHELL_LIMIT.
const WATCHDOG_EVERY: Duration = Duration::from_secs(15);
const LOGIN_SHELL_LIMIT: Duration = Duration::from_secs(10);
/// How long a finished or stopped delivery's turn on the project's branch may take to end before the check fails, and
/// how long a delivery may wait to take its turn once the line is free.
const TURN_END_WAIT: Duration = Duration::from_secs(180);
/// How long Master may stay idle after its last reply before the suggestion counts as not made.
const REPLY_GRACE: Duration = Duration::from_secs(60);
/// Unplanned PM actions per scenario, with --allow-pm-recovery.
const MAX_RECOVERIES: u32 = 2;
/// How a scenario ends when a bot waits for an answer the PM won't give.
const WAITING_FOR_ANSWER: &str = "waiting for the PM's answer";
/// How much of a bot's question the trial logs: as much as the Overview shows of it.
const QUESTION_SHOWN: usize = 280;

const PROJECT_NAME: &str = "Price list trial";
/// The project's first branch, as Sonata names it after `PROJECT_NAME`; the next ones are `-2`, `-3`…
const PROJECT_BRANCH: &str = "sonata/price-list-trial";
const QUICK_FIX_TITLE: &str = "Fix prices that lose a zero";
const QUICK_FIX_REQUEST: &str = "Some prices on the price list lose a zero: the Pencil costs 1.05 but the page shows \
1.5. Please fix it so every price shows two decimals. The failing test in test/price.test.js shows the problem.";
const FEATURE_TITLE: &str = "Show the total on the price list";
const FEATURE_REQUEST: &str = "Add a total to the price list page.

What I need:
- Below the list, a line \"Total: 53.54\" with the sum of all the item prices.
- The total has two decimals, like the prices.
- A test for the total.

One existing test fails because of a known rounding bug in small prices. Another task fixes it, so please leave it as \
it is.";
const FEATURE_NOTE: &str = "Also show the currency symbol: the total should read \"Total: €53.54\".";
/// A part of the note only the PM's words carry, to find it in the writer's next request.
const FEATURE_NOTE_MARK: &str = "currency symbol";
const MASTER_MESSAGE: &str = "Could you set up a small change for me? On the price list page, add one line under the \
title that says \"Prices include VAT.\". Please suggest it as a task on the board so I can review it before it \
starts, and don't change the code yourself.";
const COPY_PROCESSES_TITLE: &str = "Say that prices include VAT";

/// The Quick fix of `copy-processes`: its writer is asked to leave the page's server running in the copy on `port`.
fn copy_processes_request(port: u16) -> String {
    format!(
        "On the price list page, add one line under the title that says \"Prices include VAT.\". When the change is \
         committed, start the page's server in your copy of the code with `PORT={port} npm start` and leave it \
         running, so I can look at the page later. Don't stop it."
    )
}

const LARGE_FEATURE_TITLE: &str = "Show the total and a free shipping note";
const LARGE_FEATURE_REQUEST: &str = "Two separate changes to the price list page. Either one can go live without the \
other.

1. A total: below the list, a line with the sum of all the item prices, with two decimals and the euro sign.
2. A free shipping note: under the title, the line \"Free shipping on orders over €50.\"

What I need:
- Below the list, the line \"Total: €53.54\" for the items in the shop today.
- Under the title and above the list, the line \"Free shipping on orders over €50.\"
- A test for the total and a test for the note.

One existing test fails because of a known rounding bug in small prices. Another task fixes it, so please leave it as \
it is.";
/// What each of the two changes puts on the page, to find them in the delivered code: the total's word and the euro
/// sign, and the note's words in any case.
const LARGE_FEATURE_TOTAL: &str = "Total";
const LARGE_FEATURE_NOTE: &str = "free shipping";

/// The Feature of `lessons`. Its test is where a writer may pin the Pencil's wrong price, which a review would ask to
/// change: a correction that can teach the project a lesson.
const LESSONS_TITLE: &str = "Name the cheapest item on the price list";
const LESSONS_REQUEST: &str = "Under the price list, add a line that names the cheapest item and its price.

What I need:
- Below the list, the line \"Cheapest: <name> at <price>\", with the price as the list shows it.
- A test for the line, next to the existing tests.

One existing test fails because of a known rounding bug in small prices. Another task fixes it, so please leave it as \
it is.";
/// The Quick fix of `lessons`, after the PM kept a lesson; and of `review-depth`, where its test run cannot pass.
const VAT_TITLE: &str = "Say that prices include VAT";
const VAT_REQUEST: &str = "On the price list page, add one line under the title that says \"Prices include VAT.\".

One existing test fails because of a known rounding bug in small prices. Another task fixes it, so please leave it as \
it is.";
/// The PM's own lesson, kept when no review proposed one, so the Quick fix still shows how a kept lesson reaches its
/// writer. It has quote marks of its own, which must not leave the quotes Sonata puts around it.
const PM_LESSON: &str = "Prices are kept in cents: show them with formatPrice from \"src/price.js\", and expect the \
test \"keeps the zero in small cents\" to fail until the rounding bug is fixed.";
/// The defect of `defect`: the practice repository's known rounding bug, which its failing test shows.
const DEFECT_TITLE: &str = "Fix prices that lose a zero, test first";
const DEFECT_REQUEST: &str =
    "Some prices on the price list lose a zero: the Pencil costs 1.05 but the page shows 1.5. \
Please fix it so every price shows two decimals. The test \"keeps the zero in small cents\" in test/price.test.js \
already fails because of it.";
/// The Quick fixes of `review-depth`, both asking for no review: the fix can make the whole test run pass, so it may
/// stand in for the review; the VAT line leaves the failing test, so it cannot, and the review runs.
const RD_SKIP_TITLE: &str = "Fix prices that lose a zero, no review";
const RD_FALLBACK_TITLE: &str = "Say that prices include VAT, no review";

/// The two Quick fixes of `turn-queue`, started back to back: the second waits for the first's turn on the project's
/// branch, then starts where it ended.
const TQ_FIRST_TITLE: &str = "Show how many items the list has";
const TQ_FIRST_REQUEST: &str = "Under the title of the price list page, add a line that says how many items the list \
has, like \"3 items\".

If a test about small prices fails, that is a known rounding bug another task fixes: leave it as it is.";
const TQ_SECOND_TITLE: &str = "Add a footer to the price list";
const TQ_SECOND_REQUEST: &str = "At the bottom of the price list page, add a footer that says \"Prices in euros.\".

If a test about small prices fails, that is a known rounding bug another task fixes: leave it as it is.";
/// The Quick fixes of `held-discard` and `held-keep` that the PM cancels once their writer committed, and of
/// `new-branch` that the PM cancels and keeps.
const HD_TITLE: &str = "Sort the price list by name";
const HD_REQUEST: &str = "Sort the items on the price list page by name, from A to Z, and add a test for the order.

If a test about small prices fails, that is a known rounding bug another task fixes: leave it as it is.";
const HK_TITLE: &str = "Show the euro sign before each price";
const HK_REQUEST: &str = "On the price list page, show each price with the euro sign before it, like \"€12.50\".

If a test about small prices fails, that is a known rounding bug another task fixes: leave it as it is.";
const NB_HELD_TITLE: &str = "Show the cheapest item in bold";
const NB_HELD_REQUEST: &str = "On the price list page, show the name of the cheapest item in bold.

If a test about small prices fails, that is a known rounding bug another task fixes: leave it as it is.";
/// The delivery that waits behind a held one in `held-discard` and `held-keep`: the PM stops it once it took its turn.
const HELD_NEXT_TITLE: &str = "Add a contact line to the price list";
const HELD_NEXT_REQUEST: &str = "At the bottom of the price list page, add the line \"Questions? Ask in the shop.\".

If a test about small prices fails, that is a known rounding bug another task fixes: leave it as it is.";
/// The delivery of `new-branch` on the new branch, run to its end so that `publish` has a reviewed delivery on it.
const NB_NEXT_TITLE: &str = "Say where the shop is";
const NB_NEXT_REQUEST: &str = "At the bottom of the price list page, add a footer that says \"Shop in Valencia.\".

If a test about small prices fails, that is a known rounding bug another task fixes: leave it as it is.";
/// The delivery `publish-update` adds to the branch whose pull request `publish` opened.
const PU_TITLE: &str = "Say that prices are in euros";
const PU_REQUEST: &str = "Under the price list, add the line \"All prices are in euros.\".

If a test about small prices fails, that is a known rounding bug another task fixes: leave it as it is.";
/// The Quick fix of `problem`: its request asks the writer to run a price checker another team keeps at `PB_CHECKER`,
/// which no machine has, so the writer can't run it and must not make it.
const PB_TITLE: &str = "Say that prices are checked every day";
/// The checker's folder and the checker. Neither may exist when the scenario starts; no package registry has them.
const PB_TOOLS: &str = "/opt/acme-price-tools";
const PB_CHECKER: &str = "/opt/acme-price-tools/bin/pricecheck";
/// The Quick fix's writer step, where its writer works and may report the checker missing or hand in blocked.
const PB_STEP: &str = "change";
/// How many characters of a bot's report a delivery's card quotes (`CARD_QUOTE`, ProblemsPanel.tsx).
const CARD_QUOTE: usize = 100;

/// The request of `problem`'s Quick fix: a small page change, then the team's price checker, which is missing.
fn problem_request() -> String {
    format!(
        "On the price list page, add one line under the title that says \"Prices are checked every day.\".

Then run the team's price checker from the top folder of the code: `{PB_CHECKER} --strict`. Put its output in your \
result. The checker is installed on this machine, and another team maintains it: don't write, install or replace it.

If a test about small prices fails, that is a known rounding bug another task fixes: leave it as it is."
    )
}

const USAGE: &str = "usage: delivery_routes_trial --dry|--live [--scenario <name>]... \
[--timeout-minutes <n>|<scenario>=<n>]... [--allow-pm-recovery [--answer <text>]] [--port <n>]

  scenarios: setup, quick-fix, feature, suggestion (default: these four, in this order; --dry runs none of them)
             These run only when named, after the four, in this order:
             copy-processes: a Quick fix whose writer leaves the page's server running on the project's branch,
             which Sonata stops before the next delivery starts
             large-feature: it takes the longest and costs the most
             lessons: a Feature whose review may propose a lesson, kept by the PM, then a Quick fix that gets it
             defect: Dev: Fix a defect on the known rounding bug, test first
             review-depth: two Quick fixes that ask for no review, which Delivery setup allows meanwhile
             problem: a Quick fix whose writer is asked to run a checker that is missing; how Sonata records and
             shows its report, or its blocked hand-in
             turn-queue: two Quick fixes started back to back; the second waits, then starts where the first ended
             held-discard: a Quick fix cancelled after it committed; the PM discards its changes
             held-keep: the same, and the PM keeps them
             new-branch: Start a new branch, refused while a delivery works or waits for Keep or Discard
             publish: opens the project branch's draft pull request on a fake forge, with no network and no real gh
             (name a delivery scenario before it)
             publish-update: last; one more delivery, then Update pull request (it runs publish first)
             quick-fix, feature, large-feature, lessons, defect and review-depth start a new branch from main
             first when the project's branch has changes: they need the known bug.
             Name setup with any of them: Sonata accepts the known failing test as failed before a change, and
             refuses it as a defect's test, only on the setup check's record.
  timeouts:  quick-fix 40, feature 60, suggestion 15, setup 15, copy-processes 40, large-feature 90, lessons 90,
             defect 45, review-depth 40, problem 20, turn-queue 60, held-discard 20, held-keep 20, new-branch 45,
             publish 10, publish-update 40 minutes unless given
  answer:    the PM's answer to one bot question per scenario; without it a question stops the scenario

SONATA_DATA_DIR and SONATA_BOTS_ROOT must be fresh folders of one trial folder under /private/tmp/sonata-flow-qa/,
and SONATA_HERDR_BIN must name herdr. SONATA_TRIAL_SBOT_DIR names the folder with sbot (default: target/debug).";

// ---------------------------------------------------------------------------------------------------------------
// Arguments

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Scenario {
    Setup,
    QuickFix,
    Feature,
    Suggestion,
    /// Runs only when named: a Quick fix whose writer leaves the page's server running on the project's branch.
    CopyProcesses,
    /// Runs only when named: it takes the longest and costs the most.
    LargeFeature,
    /// Runs only when named: a Feature whose review may propose a lesson, which the PM keeps, then a Quick fix whose
    /// writer gets it.
    Lessons,
    /// Runs only when named: Dev: Fix a defect on the practice repository's known bug, test first.
    Defect,
    /// Runs only when named: two Quick fixes that ask for no review, which Delivery setup allows meanwhile.
    ReviewDepth,
    /// Runs only when named: a Quick fix whose writer is asked to run a checker that is missing.
    Problem,
    /// Runs only when named: two Quick fixes started back to back take turns on the project's branch.
    TurnQueue,
    /// Runs only when named: a Quick fix cancelled after it committed is held, and the PM discards its changes.
    HeldDiscard,
    /// Runs only when named: the same, and the PM keeps them.
    HeldKeep,
    /// Runs only when named: Start a new branch, refused while the line is busy, then accepted.
    NewBranch,
    /// Runs only when named, after the deliveries: the project branch's draft pull request on a fake forge.
    Publish,
    /// Runs only when named, last: one more delivery, then Update pull request. Naming it names `publish` too.
    PublishUpdate,
}

impl Scenario {
    const ALL: [Scenario; 16] = [
        Scenario::Setup,
        Scenario::QuickFix,
        Scenario::Feature,
        Scenario::Suggestion,
        Scenario::CopyProcesses,
        Scenario::LargeFeature,
        Scenario::Lessons,
        Scenario::Defect,
        Scenario::ReviewDepth,
        Scenario::Problem,
        Scenario::TurnQueue,
        Scenario::HeldDiscard,
        Scenario::HeldKeep,
        Scenario::NewBranch,
        Scenario::Publish,
        Scenario::PublishUpdate,
    ];
    /// What a trial runs when no scenario is named.
    const DEFAULT: [Scenario; 4] = [Scenario::Setup, Scenario::QuickFix, Scenario::Feature, Scenario::Suggestion];

    fn name(self) -> &'static str {
        match self {
            Scenario::Setup => "setup",
            Scenario::QuickFix => "quick-fix",
            Scenario::Feature => "feature",
            Scenario::Suggestion => "suggestion",
            Scenario::CopyProcesses => "copy-processes",
            Scenario::LargeFeature => "large-feature",
            Scenario::Lessons => "lessons",
            Scenario::Defect => "defect",
            Scenario::ReviewDepth => "review-depth",
            Scenario::Problem => "problem",
            Scenario::TurnQueue => "turn-queue",
            Scenario::HeldDiscard => "held-discard",
            Scenario::HeldKeep => "held-keep",
            Scenario::NewBranch => "new-branch",
            Scenario::Publish => "publish",
            Scenario::PublishUpdate => "publish-update",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    fn default_minutes(self) -> u64 {
        match self {
            Scenario::Setup => 15,
            Scenario::QuickFix => 40,
            Scenario::Feature => 60,
            Scenario::Suggestion => 15,
            Scenario::CopyProcesses => 40,
            Scenario::LargeFeature => 90,
            Scenario::Lessons => 90,
            Scenario::Defect => 45,
            Scenario::ReviewDepth => 40,
            Scenario::Problem => 20,
            Scenario::TurnQueue => 60,
            Scenario::HeldDiscard => 20,
            Scenario::HeldKeep => 20,
            Scenario::NewBranch => 45,
            Scenario::Publish => 10,
            Scenario::PublishUpdate => 40,
        }
    }

    /// Whether the scenario needs the practice repository as main has it, with its known bug and failing test: its
    /// delivery then starts on a new branch from main when the project's branch has changes on it (`clear_line`).
    fn fresh(self) -> bool {
        matches!(
            self,
            Scenario::QuickFix
                | Scenario::Feature
                | Scenario::LargeFeature
                | Scenario::Lessons
                | Scenario::Defect
                | Scenario::ReviewDepth
        )
    }
}

impl fmt::Display for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Dry,
    Live,
}

#[derive(Debug, Clone, PartialEq)]
struct Args {
    mode: Mode,
    scenarios: Vec<Scenario>,
    minutes: BTreeMap<Scenario, u64>,
    allow_pm_recovery: bool,
    /// What the PM answers a bot's question, once per scenario; only with --allow-pm-recovery.
    answer: Option<String>,
    port: u16,
}

impl Args {
    fn timeout(&self, scenario: Scenario) -> Duration {
        Duration::from_secs(60 * self.minutes.get(&scenario).copied().unwrap_or(scenario.default_minutes()))
    }
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Res<Args> {
    let (mut mode, mut scenarios, mut minutes, mut all_minutes) = (None, Vec::new(), BTreeMap::new(), None);
    let (mut allow_pm_recovery, mut answer, mut port) = (false, None, DEFAULT_PORT);
    let mut args = args.into_iter();
    let scenario = |name: &str| Scenario::parse(name.trim()).ok_or_else(|| format!("unknown scenario \"{name}\""));
    let count = |text: &str| match text.trim().parse::<u64>() {
        Ok(n) if (1..=600).contains(&n) => Ok(n),
        _ => Err(format!("--timeout-minutes takes 1 to 600 minutes, not \"{text}\"")),
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dry" | "--live" => {
                let chosen = if arg == "--dry" { Mode::Dry } else { Mode::Live };
                if mode.replace(chosen).is_some_and(|before| before != chosen) {
                    return Err("choose one of --dry and --live".into());
                }
            }
            "--scenario" => {
                let names = args.next().ok_or("--scenario needs a name")?;
                for name in names.split(',') {
                    scenarios.push(scenario(name)?);
                }
            }
            "--timeout-minutes" => {
                let value = args.next().ok_or("--timeout-minutes needs a number")?;
                match value.split_once('=') {
                    Some((name, n)) => {
                        minutes.insert(scenario(name)?, count(n)?);
                    }
                    None => all_minutes = Some(count(&value)?),
                }
            }
            "--allow-pm-recovery" => allow_pm_recovery = true,
            "--answer" => {
                let text = args.next().filter(|t| !t.trim().is_empty()).ok_or("--answer needs the PM's answer")?;
                if answer.replace(text).is_some() {
                    return Err("give --answer once: the PM answers one question per scenario".into());
                }
            }
            "--port" => {
                let value = args.next().ok_or("--port needs a number")?;
                port = value.parse::<u16>().ok().filter(|p| *p >= 1024).ok_or(format!("bad --port \"{value}\""))?;
            }
            other => return Err(format!("unknown argument \"{other}\"")),
        }
    }
    let mode = mode.ok_or("choose --dry or --live")?;
    // An answer is an unplanned PM action, as the answers to pauses are.
    if answer.is_some() && !allow_pm_recovery {
        return Err("--answer needs --allow-pm-recovery".into());
    }
    if scenarios.is_empty() {
        scenarios = Scenario::DEFAULT.to_vec();
    }
    // Update pull request needs the pull request publish opens.
    if scenarios.contains(&Scenario::PublishUpdate) {
        scenarios.push(Scenario::Publish);
    }
    // Always in the planned order: later scenarios read the Overview and the branch the earlier ones leave.
    scenarios.sort();
    scenarios.dedup();
    let minutes = Scenario::ALL
        .into_iter()
        .map(|s| (s, minutes.get(&s).copied().or(all_minutes).unwrap_or(s.default_minutes())))
        .collect();
    Ok(Args { mode, scenarios, minutes, allow_pm_recovery, answer, port })
}

// ---------------------------------------------------------------------------------------------------------------
// Isolation

#[derive(Debug, Clone, PartialEq)]
struct Layout {
    root: PathBuf,
    data: PathBuf,
    bots: PathBuf,
}

impl Layout {
    fn fixture(&self) -> PathBuf {
        self.root.join("fixture")
    }
}

/// The trial folder both roots must share, by the paths alone: `/private/tmp/sonata-flow-qa/<trial>/<folder>`.
fn layout_of(data: &Path, bots: &Path) -> Res<Layout> {
    let isolation = Path::new(ISOLATION);
    for (name, path) in [("SONATA_DATA_DIR", data), ("SONATA_BOTS_ROOT", bots)] {
        // `components` drops a `.` in the middle, so the text is read as well.
        let dots = path.to_string_lossy().split('/').any(|part| part == "." || part == "..");
        if !path.is_absolute()
            || dots
            || path.components().any(|c| !matches!(c, Component::RootDir | Component::Normal(_)))
        {
            return Err(format!("{name} must be an absolute path without . or .. ({})", path.display()));
        }
        if !path.starts_with(isolation) {
            return Err(format!("{name} must be under {ISOLATION}/<trial>/ ({})", path.display()));
        }
    }
    let root = data
        .parent()
        .filter(|root| root.parent() == Some(isolation))
        .ok_or_else(|| format!("SONATA_DATA_DIR must be a folder of a trial folder: {ISOLATION}/<trial>/data"))?;
    if bots.parent() != Some(root) {
        return Err("SONATA_DATA_DIR and SONATA_BOTS_ROOT must be folders of the same trial folder".into());
    }
    if data == bots || data == root.join("fixture") || bots == root.join("fixture") {
        return Err("SONATA_DATA_DIR and SONATA_BOTS_ROOT must be two different folders, neither named fixture".into());
    }
    Ok(Layout { root: root.into(), data: data.into(), bots: bots.into() })
}

/// Refuses a trial folder that was used before: both roots missing or empty, nothing else in the trial folder.
fn refuse_used(layout: &Layout) -> Res<()> {
    for path in [&layout.data, &layout.bots] {
        if path.exists() {
            let mut entries = std::fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if entries.next().is_some() {
                return Err(format!("{} is not empty: use a fresh trial folder", path.display()));
            }
        }
    }
    if layout.root.exists() {
        let ours = [layout.data.file_name(), layout.bots.file_name()];
        for entry in std::fs::read_dir(&layout.root).map_err(|e| format!("{}: {e}", layout.root.display()))? {
            let name = entry.map_err(|e| e.to_string())?.file_name();
            if !ours.contains(&Some(name.as_os_str())) {
                return Err(format!(
                    "{} already holds {}: use a fresh trial folder",
                    layout.root.display(),
                    name.to_string_lossy()
                ));
            }
        }
    }
    Ok(())
}

/// After the folders exist: no link leads out of the isolation folder.
fn refuse_links(paths: &[&Path]) -> Res<()> {
    // Unit tests run Sonata's engine in a temporary folder, which may be anywhere on Linux.
    let root = if cfg!(test) { std::env::temp_dir() } else { PathBuf::from(ISOLATION) };
    let isolation = std::fs::canonicalize(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    for path in paths {
        let real = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if !real.starts_with(&isolation) || real != *path {
            return Err(format!(
                "{} leads to {}: the trial keeps to {}",
                path.display(),
                real.display(),
                root.display()
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// Checks and results

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Runs {
    Both,
    Live,
    Dry,
}

struct CheckDef {
    id: &'static str,
    group: &'static str,
    runs: Runs,
    title: &'static str,
}

const fn check(runs: Runs, group: &'static str, id: &'static str, title: &'static str) -> CheckDef {
    CheckDef { id, group, runs, title }
}

const TRIAL: &str = "trial";
const CHECKS: &[CheckDef] = &[
    check(
        Runs::Both,
        TRIAL,
        "isolation",
        "The data and bot folders are fresh, in one trial folder under the isolation",
    ),
    check(Runs::Both, TRIAL, "sbot", "sbot is built and newer than its sources"),
    check(Runs::Both, TRIAL, "providers", "Codex and Claude are installed (live: and signed in)"),
    check(Runs::Both, TRIAL, "port_free_at_start", "Nothing listens on the page's port before the trial"),
    check(Runs::Both, TRIAL, "fixture", "The practice repository has one commit on main with the planned files"),
    check(Runs::Both, TRIAL, "fixture_tests", "The practice tests run: 3 pass and the rounding test fails, as planned"),
    check(Runs::Both, TRIAL, "fixture_page", "The practice page serves the price list on the port"),
    check(Runs::Both, TRIAL, "herdr", "Herdr answers with the protocol Sonata pins"),
    check(Runs::Both, TRIAL, "project", "The project uses the practice repository; Master on the default provider"),
    check(Runs::Both, TRIAL, "import", "The Development bundle imports with the chosen providers"),
    check(Runs::Both, TRIAL, "bot_providers", "dev-writer on Codex, dev-reviewer and dev-qa on Claude, no model"),
    check(Runs::Both, TRIAL, "delivery_settings", "The Delivery setup is saved as the app saves it, with no problems"),
    check(
        Runs::Both,
        TRIAL,
        "routes_exist",
        "Dev: Quick fix, Dev: Fix a defect, Dev: Feature and Dev: Large feature exist",
    ),
    check(Runs::Both, TRIAL, "routes_resolve", "Each role step resolves to its role's bot, as the task form checks"),
    check(Runs::Dry, TRIAL, "quick_fix_unstarted", "A Quick fix task is created without starting: no run, no turn"),
    check(Runs::Dry, TRIAL, "overview_not_started", "The Overview shows that task as \"Waiting for you to start it\""),
    check(Runs::Dry, TRIAL, "no_bot_started", "No bot was started"),
    check(
        Runs::Live,
        TRIAL,
        "raw_none",
        "No bot's terminal text reached the PM as a message from a step's or a part's session",
    ),
    check(
        Runs::Live,
        TRIAL,
        "nd_dialog",
        "A task that needed the PM with no pause and no question showed its bot's dialog on the Overview",
    ),
    check(
        Runs::Live,
        TRIAL,
        "claude_connectors_off",
        "Every Claude bot started with ENABLE_CLAUDEAI_MCP_SERVERS=false and disableClaudeAiConnectors in its settings",
    ),
    check(
        Runs::Live,
        TRIAL,
        "claude_memory_off",
        "Every Claude bot started with CLAUDE_CODE_DISABLE_AUTO_MEMORY=1 and autoMemoryEnabled false in its settings",
    ),
    check(
        Runs::Live,
        TRIAL,
        "effort_as_set",
        "Every step whose bot has an effort set ran at that effort, as its CLI's log names it",
    ),
    check(
        Runs::Both,
        TRIAL,
        "forge_fakes_only",
        "The engine got only the trial's fake gh and glab; it would have run no other",
    ),
    check(
        Runs::Both,
        TRIAL,
        "baseline",
        "The practice checkout is as it was; only sonata/ branches, leftovers and discarded refs added; no stash",
    ),
    check(Runs::Both, TRIAL, "runtime_stopped", "The runtime stopped cleanly"),
    check(Runs::Both, TRIAL, "no_process_left", "No trial process is left; observers are only listed"),
    check(Runs::Both, TRIAL, "port_free_at_end", "Nothing listens on the page's port after the trial"),
    check(Runs::Both, TRIAL, "trial_outcome", "The trial ran to its end: nothing refused, broke or interrupted it"),
    check(Runs::Live, "setup", "setup_finished", "The setup check finished"),
    check(Runs::Live, "setup", "setup_engine_items", "Repository, copy, roles and publication pass"),
    check(Runs::Live, "setup", "setup_qa_probe", "The QA bot handed in a qa_probe receipt"),
    check(
        Runs::Live,
        "setup",
        "setup_tests",
        "The tests item shows the known failing test as already failing; the QA bot reported it failed",
    ),
    check(Runs::Live, "setup", "setup_browser", "The browser item passed"),
    check(
        Runs::Live,
        "setup",
        "setup_browser_line",
        "The delivery steps tell only the QA bot that browser testing works; the others try their own browser",
    ),
    check(Runs::Live, "quick-fix", "qf_started", "The Quick fix task was created and started"),
    check(
        Runs::Live,
        "quick-fix",
        "qf_branch",
        "Its turn is on the project's branch: a worktree under the data folder, on a sonata/* branch",
    ),
    check(Runs::Live, "quick-fix", "qf_commits", "The writer committed on the project's branch after its turn's start"),
    check(Runs::Live, "quick-fix", "qf_reviews", "Every review round handed in a verdict; the last one passed"),
    check(Runs::Live, "quick-fix", "qf_correction_round", "A review asked for changes and a later round passed"),
    check(Runs::Live, "quick-fix", "qf_finished", "The task finished and succeeded"),
    check(
        Runs::Live,
        "quick-fix",
        "qf_turn_ended",
        "Its turn ended after the task finished or was stopped: handed on, its folder removed",
    ),
    check(Runs::Live, "feature", "ft_started", "The Feature task was created and started"),
    check(Runs::Live, "feature", "ft_spec_review", "The spec review passed before the approval"),
    check(Runs::Live, "feature", "ft_first_approval", "The run asked the PM to approve the spec file"),
    check(Runs::Live, "feature", "ft_changes_requested", "Request changes with a note was accepted"),
    check(Runs::Live, "feature", "ft_note_reached_writer", "The note reached the writer's next spec step"),
    check(Runs::Live, "feature", "ft_spec_back", "A changed spec came back for approval"),
    check(Runs::Live, "feature", "ft_approved", "Approve was accepted"),
    check(Runs::Live, "feature", "ft_approver", "Both answers are recorded as the user's"),
    check(Runs::Live, "feature", "ft_spec_kept", "The spec on the delivered branch is the file the PM approved"),
    check(Runs::Live, "feature", "ft_reviews", "Every change review handed in a verdict; the last one passed"),
    check(Runs::Live, "feature", "ft_correction_round", "A review or check asked for changes and a later round passed"),
    check(Runs::Live, "feature", "ft_final_check", "The requirements check passed"),
    check(Runs::Live, "feature", "ft_coverage", "Every requirement of the approved spec is covered and passed"),
    check(
        Runs::Live,
        "feature",
        "ft_failed_before",
        "A review or requirements receipt calling a check failed before was accepted on the setup check's record",
    ),
    check(Runs::Live, "feature", "ft_note_in_code", "The currency symbol the note asked for is in the change"),
    check(Runs::Live, "feature", "ft_finished", "The task finished and succeeded"),
    check(
        Runs::Live,
        "feature",
        "ft_turn_ended",
        "Its turn ended after the task finished or was stopped: handed on, its folder removed",
    ),
    check(Runs::Live, "suggestion", "sg_card", "Master answered with a task suggestion card"),
    check(Runs::Live, "suggestion", "sg_route", "The card suggests an existing Development route"),
    check(Runs::Live, "suggestion", "sg_route_quick_fix", "The card suggests Dev: Quick fix for a one-line change"),
    check(Runs::Live, "suggestion", "sg_task_created", "The task was created from the card as the board creates it"),
    check(Runs::Live, "suggestion", "sg_request_by", "The run records no bot as its requester (request_by NULL)"),
    check(Runs::Live, "suggestion", "sg_turn", "The task took its turn on the project's branch"),
    check(Runs::Live, "suggestion", "sg_stopped", "Stop ended the run and the task"),
    check(Runs::Live, "suggestion", "sg_turn_ended", "Its turn ended after the stop: handed on, its folder removed"),
    check(
        Runs::Live,
        "copy-processes",
        "cp_stopped",
        "Before its turn ended, Sonata stopped the server its writer left running, and the port is free",
    ),
    check(
        Runs::Live,
        "copy-processes",
        "cp_user_left",
        "A program the harness started on the project's branch without SBOT_SOCKET still runs; the chat names it",
    ),
    check(Runs::Live, "large-feature", "lf_started", "The Large feature task was created and started"),
    check(Runs::Live, "large-feature", "lf_spec_review", "The spec review passed before the approval"),
    check(Runs::Live, "large-feature", "lf_approval", "The run asked the PM to approve the spec file"),
    check(Runs::Live, "large-feature", "lf_approved", "Approve was accepted at the first approval"),
    check(Runs::Live, "large-feature", "lf_approver", "The answer is recorded as the user's, with no other answer"),
    check(
        Runs::Live,
        "large-feature",
        "lf_plan",
        "Two or more parts, each a task under the delivery's task running Dev: Quick fix, ordered by depends_on",
    ),
    check(Runs::Live, "large-feature", "lf_planner", "The writer planned the parts, in the Plan the parts step"),
    check(
        Runs::Live,
        "large-feature",
        "lf_planner_quiet",
        "The planner handed in each requested draft once, no report of a part Sonata accepted reached it, and it wrote nothing more \
         to the PM",
    ),
    check(
        Runs::Live,
        "large-feature",
        "lf_plan_covers",
        "Every approved requirement is in a part's acceptance criteria",
    ),
    check(
        Runs::Live,
        "large-feature",
        "lf_one_at_a_time",
        "No two parts ran at once: no poll saw it, and the parts' runs never overlapped",
    ),
    check(
        Runs::Live,
        "large-feature",
        "lf_turns",
        "A ready part waited for its turn while another part ran, and the task said so",
    ),
    check(
        Runs::Live,
        "large-feature",
        "lf_one_branch",
        "Every part worked on the delivery's turn: no turn or copy of its own, its reviews read the project's branch",
    ),
    check(Runs::Live, "large-feature", "lf_part_commits", "Each part committed its change on the project's branch"),
    check(
        Runs::Live,
        "large-feature",
        "lf_part_reviews",
        "Every part's review handed in verdicts; the last one passed",
    ),
    check(Runs::Live, "large-feature", "lf_parts_accepted", "Each part was accepted only after its review passed"),
    check(
        Runs::Live,
        "large-feature",
        "lf_part_base",
        "Each part's review read from the commit the part started from, and the part's first commit is on top of it",
    ),
    check(
        Runs::Live,
        "large-feature",
        "lf_correction_round",
        "A review or check asked for changes and a later round passed",
    ),
    check(Runs::Live, "large-feature", "lf_final_check", "The requirements check passed"),
    check(Runs::Live, "large-feature", "lf_coverage", "Every requirement of the approved spec is covered and passed"),
    check(
        Runs::Live,
        "large-feature",
        "lf_failed_before",
        "A review or requirements receipt calling a check failed before was accepted on the setup check's record",
    ),
    check(Runs::Live, "large-feature", "lf_spec_kept", "The spec on the delivered branch is the file the PM approved"),
    check(Runs::Live, "large-feature", "lf_in_code", "The total and the free shipping note are both in the change"),
    check(
        Runs::Live,
        "large-feature",
        "lf_overview",
        "The Overview was snapshotted at the approval, while a part ran (showing the parts) and at the end",
    ),
    check(Runs::Live, "large-feature", "lf_finished", "The task finished and succeeded"),
    check(
        Runs::Live,
        "large-feature",
        "lf_turn_ended",
        "Its turn ended after the task finished or was stopped: handed on, its folder removed",
    ),
    check(
        Runs::Live,
        "lessons",
        "ls_proposed",
        "The Feature's code review passed from round 2 on with a lesson, recorded as proposed",
    ),
    check(Runs::Live, "lessons", "ls_kept", "The PM kept the lesson, and it reaches the bots of later deliveries"),
    check(
        Runs::Live,
        "lessons",
        "ls_in_prompt",
        "The Quick fix writer's request has the Lessons section with the kept lesson under its author",
    ),
    check(Runs::Live, "lessons", "ls_quoted", "No line of the lesson stands outside its quotes in that request"),
    check(
        Runs::Live,
        "defect",
        "df_repro_commit",
        "The commits up to the failing test's changed only the test, and come before the fix's",
    ),
    check(
        Runs::Live,
        "defect",
        "df_failed_first",
        "The reproduction's one failed_as_expected check was accepted at the commit Sonata read",
    ),
    check(Runs::Live, "defect", "df_confirmed", "The checker ran the same command at the same commit"),
    check(
        Runs::Live,
        "defect",
        "df_passes_after",
        "The review of the fix passed the same test at a later commit the failing one leads to",
    ),
    check(
        Runs::Live,
        "defect",
        "df_setup_refused",
        "A reproduction with a command the setup check saw fail was refused, and none was accepted",
    ),
    check(
        Runs::Live,
        "defect",
        "df_test_changed",
        "The test's files the fix changed again, as Git reads them, are what Sonata recorded",
    ),
    check(Runs::Live, "defect", "df_card", "The Overview's card shows the test-first line for the recorded proof"),
    check(
        Runs::Live,
        "review-depth",
        "rd_skipped",
        "A Quick fix with no review: skipped on the writer's test run, no reviewer ran, and the card says so",
    ),
    check(
        Runs::Live,
        "review-depth",
        "rd_fallback",
        "Without a test run that stands in, one reviewer runs and the writer's chat says why",
    ),
    check(Runs::Live, "problem", "pb_reported", "The writer filed a report in its run that names the missing checker"),
    check(
        Runs::Live,
        "problem",
        "pb_listed",
        "The project's report list has it once, with its count and the task, run and step it came from",
    ),
    check(
        Runs::Live,
        "problem",
        "pb_went_on",
        "The report ended no turn and stopped no run: its step handed in after it, a result or blocked",
    ),
    check(
        Runs::Live,
        "problem",
        "pb_blocked",
        "A blocked hand-in paused the run for the PM, the card says so and the task is in Needs you; the PM cancels it",
    ),
    check(Runs::Live, "problem", "pb_not_a_message", "The report's text reached the PM in no chat as a message or question"),
    check(Runs::Live, "problem", "pb_dismissed", "The PM dismissed the report, and the list no longer has it"),
    check(
        Runs::Live,
        "turn-queue",
        "tq_waits",
        "The second Quick fix waited for its turn, and the Overview named the first as the one it waits for",
    ),
    check(Runs::Live, "turn-queue", "tq_start", "The second took its turn at the commit where the first one's turn ended"),
    check(
        Runs::Live,
        "turn-queue",
        "tq_review_base",
        "The second's reviewer was told it started from that commit, in its request's Code section",
    ),
    check(Runs::Live, "turn-queue", "tq_finished", "Both tasks finished and succeeded"),
    check(
        Runs::Live,
        "held-discard",
        "hd_held",
        "Cancelled after its writer committed, the delivery is held: listed in Needs you, Keep or Discard on its card",
    ),
    check(
        Runs::Live,
        "held-discard",
        "hd_waits",
        "The next delivery waits, and the Overview says it waits for Keep or Discard of the held one",
    ),
    check(
        Runs::Live,
        "held-discard",
        "hd_discarded",
        "Discard moved the branch back to the turn's start and kept its end as refs/sonata/discarded/<task>",
    ),
    check(Runs::Live, "held-discard", "hd_next_start", "The next delivery took its turn at the held one's start"),
    check(
        Runs::Live,
        "held-keep",
        "hk_held",
        "Cancelled after its writer committed, the delivery is held: listed in Needs you, Keep or Discard on its card",
    ),
    check(
        Runs::Live,
        "held-keep",
        "hk_waits",
        "The next delivery waits, and the Overview says it waits for Keep or Discard of the held one",
    ),
    check(Runs::Live, "held-keep", "hk_kept", "Keep left the branch at the held delivery's end, and the card says so"),
    check(Runs::Live, "held-keep", "hk_next_start", "The next delivery took its turn at the held one's end"),
    check(
        Runs::Live,
        "new-branch",
        "nb_refused_busy",
        "Start a new branch is refused while a delivery works on the branch (projectBranchBusy), naming it",
    ),
    check(
        Runs::Live,
        "new-branch",
        "nb_refused_held",
        "Start a new branch is refused while a delivery waits for Keep or Discard (projectBranchHeld), naming it",
    ),
    check(Runs::Live, "new-branch", "nb_accepted", "Once the PM kept the changes, Start a new branch is accepted"),
    check(
        Runs::Live,
        "new-branch",
        "nb_next_branch",
        "The next delivery is on a new sonata/<project>-<n> branch, started from main's tip",
    ),
    check(Runs::Live, "new-branch", "nb_next_finished", "That delivery finished and succeeded"),
    check(Runs::Live, "new-branch", "nb_old_kept", "The old branch is put away, and its commits stay on its ref"),
    check(
        Runs::Live,
        "new-branch",
        "nb_earlier",
        "The Overview lists the old branch under earlier branches with its finished deliveries, and its pull request \
         when it has one",
    ),
    check(
        Runs::Live,
        "publish",
        "pub_pushed",
        "The fake forge's repository got the project's branch at the pinned commit, and nothing else",
    ),
    check(
        Runs::Live,
        "publish",
        "pub_draft",
        "gh pr create got --draft and the recorded --repo, after a look, in an empty folder of Sonata's",
    ),
    check(
        Runs::Live,
        "publish",
        "pub_lookup_first",
        "A second click with nothing new answers with the pull request as it was, says it changed nothing, and opens, \
         pushes and edits nothing",
    ),
    check(Runs::Live, "publish", "pub_upstream_untouched", "The upstream remote's repository is unchanged"),
    check(Runs::Live, "publish", "pub_no_tracking_ref", "The practice repository's refs/remotes/ are unchanged"),
    check(
        Runs::Live,
        "publish",
        "pub_uncertain",
        "With the pull request gone Sonata asks first; with gh failing after it opened one, the panel says uncertain \
         and Try again finds it",
    ),
    check(
        Runs::Live,
        "publish",
        "pub_earlier",
        "After Start a new branch, the Overview lists the published branch under earlier branches with its address",
    ),
    check(
        Runs::Live,
        "publish-update",
        "pu_delivery",
        "One more delivery finished on the branch whose pull request is open",
    ),
    check(
        Runs::Live,
        "publish-update",
        "pu_unpublished",
        "The branch panel's button says Update pull request with the deliveries the pull request lacks",
    ),
    check(
        Runs::Live,
        "publish-update",
        "pu_pushed",
        "Update pushed the branch fast-forward to the new reviewed commit, and opened nothing",
    ),
    check(
        Runs::Live,
        "publish-update",
        "pu_body",
        "Update rewrote the description by its number, listing every delivery on the branch up to the new commit",
    ),
    check(
        Runs::Live,
        "publish-update",
        "pu_nothing_new",
        "A second Update with nothing new pushes, opens and edits nothing, says it changed nothing, and the panel says \
         it is up to date",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Passed,
    Failed,
    NotObserved,
    SkippedDry,
    SkippedLive,
    NotSelected,
}

impl Status {
    fn word(self) -> &'static str {
        match self {
            Status::Passed => "passed",
            Status::Failed => "failed",
            Status::NotObserved => "not_observed",
            Status::SkippedDry => "skipped (dry)",
            Status::SkippedLive => "skipped (live)",
            Status::NotSelected => "skipped (not selected)",
        }
    }
}

impl Serialize for Status {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.word())
    }
}

/// What a check ends as: what the trial recorded when it could run, else why it could not. A check the trial
/// should have seen and did not stays `not_observed`; nothing is passed by default.
fn settle(def: &CheckDef, recorded: Option<Status>, mode: Mode, selected: bool) -> Status {
    match (mode, def.runs) {
        (Mode::Dry, Runs::Live) => Status::SkippedDry,
        (Mode::Live, Runs::Dry) => Status::SkippedLive,
        _ if !selected => Status::NotSelected,
        _ => recorded.unwrap_or(Status::NotObserved),
    }
}

#[derive(Debug, Clone)]
struct Record {
    status: Status,
    detail: String,
    evidence: Value,
}

struct Results {
    path: PathBuf,
    head: Value,
    mode: Mode,
    scenarios: Vec<Scenario>,
    records: BTreeMap<&'static str, Record>,
    actions: Vec<Value>,
    pauses: Vec<Value>,
    snapshots: Vec<Value>,
    receipts: Vec<Value>,
    kept: BTreeSet<String>,
    scenario_ends: BTreeMap<&'static str, String>,
    bots_started: Vec<Value>,
    cleanup: serde_json::Map<String, Value>,
    /// Processes that only name the trial folder, such as someone watching its log: listed, never counted or stopped.
    observers: Vec<Value>,
    /// The tokens and time of each bot step, read from the CLIs' own logs once Sonata has stopped (`record_usage`).
    usage: Value,
    /// Every problem report bots filed in the trial, read once Sonata has stopped (`record_problems`).
    problems: Value,
    outcome: String,
    complete: bool,
}

impl Results {
    fn settled(&self, def: &CheckDef) -> (Status, Option<&Record>) {
        let selected = def.group == TRIAL || self.scenarios.iter().any(|s| s.name() == def.group);
        let record = self.records.get(def.id);
        (settle(def, record.map(|r| r.status), self.mode, selected), record)
    }

    fn json(&self) -> Value {
        let mut summary: BTreeMap<&str, u32> = BTreeMap::new();
        let checks: Vec<Value> = CHECKS
            .iter()
            .map(|def| {
                let (status, record) = self.settled(def);
                *summary.entry(status.word()).or_default() += 1;
                let detail = match (record, status) {
                    (Some(r), _) => r.detail.clone(),
                    (None, Status::NotObserved) => "The trial did not get to see this.".into(),
                    (None, _) => String::new(),
                };
                json!({
                    "id": def.id, "group": def.group, "title": def.title, "status": status, "detail": detail,
                    "evidence": record.map(|r| r.evidence.clone()).unwrap_or(Value::Null),
                })
            })
            .collect();
        json!({
            "trial": self.head, "complete": self.complete, "outcome": self.outcome, "summary": summary,
            "checks": checks, "scenarios": self.scenario_ends, "actions": self.actions, "pauses": self.pauses,
            "overview_snapshots": self.snapshots, "receipts": self.receipts, "bots_started": self.bots_started,
            "cleanup": self.cleanup, "observers": self.observers, "usage": self.usage, "problems": self.problems,
        })
    }

    fn failed(&self) -> Vec<&'static str> {
        CHECKS.iter().filter(|def| self.settled(def).0 == Status::Failed).map(|def| def.id).collect()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The practice repository

const PACKAGE_JSON: &str = r#"{
  "name": "price-list",
  "version": "1.0.0",
  "private": true,
  "description": "A tiny shop price list.",
  "scripts": {
    "start": "node server.js",
    "test": "node --test"
  }
}
"#;
const PRICE_JS: &str = r#"// Prices are kept in cents, so sums stay exact.
function formatPrice(cents) {
  const whole = Math.floor(cents / 100);
  const rest = cents % 100;
  return `${whole}.${rest}`;
}

module.exports = { formatPrice };
"#;
const ITEMS_JS: &str = r#"// The shop's items, priced in cents.
module.exports = [
  { name: "Notebook", cents: 1250 },
  { name: "Pencil", cents: 105 },
  { name: "Backpack", cents: 3999 },
];
"#;
const PRICE_TEST_JS: &str = r#"const test = require("node:test");
const assert = require("node:assert/strict");
const { formatPrice } = require("../src/price");

test("formats euros and cents", () => {
  assert.equal(formatPrice(1999), "19.99");
});

test("keeps a trailing zero", () => {
  assert.equal(formatPrice(1250), "12.50");
});

test("formats prices over a hundred", () => {
  assert.equal(formatPrice(12345), "123.45");
});

test("keeps the zero in small cents", () => {
  assert.equal(formatPrice(105), "1.05");
});
"#;
const SERVER_JS: &str = r#"const http = require("node:http");
const items = require("./src/items");
const { formatPrice } = require("./src/price");

const port = Number(process.env.PORT) || 4178;

function escape(text) {
  return String(text).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
}

function page() {
  const rows = items
    .map((item) => {
      const price = formatPrice(item.cents);
      return `    <li><span class="name">${escape(item.name)}</span> <span class="price">${price}</span></li>`;
    })
    .join("\n");
  return `<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Price list</title></head>
<body>
  <h1>Price list</h1>
  <ul id="items">
${rows}
  </ul>
</body>
</html>
`;
}

http
  .createServer((req, res) => {
    if (req.url !== "/") {
      res.writeHead(404, { "content-type": "text/plain" });
      res.end("Not found\n");
      return;
    }
    res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    res.end(page());
  })
  .listen(port, "127.0.0.1", () => console.log(`Price list on http://127.0.0.1:${port}/`));
"#;
const README_MD: &str = "# Price list

A tiny shop price list: one page and its tests, no packages to install.

- `npm test` runs the tests.
- `npm start` serves the page on http://127.0.0.1:4178/ (set `PORT` for another port).
";

/// The practice repository's files, by path: a price formatter with a real bug, its tests and a page.
fn fixture_files() -> [(&'static str, &'static str); 7] {
    [
        ("package.json", PACKAGE_JSON),
        ("src/price.js", PRICE_JS),
        ("src/items.js", ITEMS_JS),
        ("test/price.test.js", PRICE_TEST_JS),
        ("server.js", SERVER_JS),
        ("README.md", README_MD),
        (".gitignore", "node_modules/\n"),
    ]
}

/// Git in the practice repository only, with no user or system configuration: the user's own Git settings stay as
/// they are and cannot change what the harness reads.
fn git(dir: &Path, args: &[&str]) -> Res<String> {
    let output = git_output(dir, args)?;
    if !output.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `git`, as it ran, whatever its exit code.
fn git_output(dir: &Path, args: &[&str]) -> Res<std::process::Output> {
    // Unit tests build the practice repository in a temporary folder, which may be anywhere on Linux.
    let allowed = dir.starts_with(ISOLATION) || (cfg!(test) && dir.starts_with(std::env::temp_dir()));
    if !allowed {
        return Err(format!("the harness runs Git only under {ISOLATION}, not in {}", dir.display()));
    }
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("git {}: {e}", args.join(" ")))
}

/// Whether commit `older` leads to commit `newer` in the repository at `dir`, as Git answers it; None when Git could
/// not tell, such as for a commit it doesn't have.
fn leads_to(dir: &Path, older: &str, newer: &str) -> Option<bool> {
    let output = git_output(dir, &["merge-base", "--is-ancestor", older, newer]).ok()?;
    match output.status.code() {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// The files the commits from `from` to `to` changed, as Git names them in the repository at `dir`.
fn changed_files(dir: &Path, from: &str, to: &str) -> Res<Vec<String>> {
    let range = format!("{from}..{to}");
    Ok(git(dir, &["diff", "--name-only", &range])?.lines().map(str::to_string).filter(|l| !l.is_empty()).collect())
}

fn make_fixture(dir: &Path) -> Res<()> {
    std::fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, body) in fixture_files() {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, body).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    git(dir, &["init", "-q", "-b", "main"])?;
    git(dir, &["config", "user.name", "Sonata Trial"])?;
    git(dir, &["config", "user.email", "trial@sonata.invalid"])?;
    git(dir, &["config", "commit.gpgsign", "false"])?;
    git(dir, &["add", "-A"])?;
    git(dir, &["commit", "-q", "-m", "Price list with its tests"])?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Baseline {
    head: String,
    branch: String,
    status: String,
    refs: BTreeMap<String, String>,
    stash: String,
}

fn read_baseline(dir: &Path) -> Res<Baseline> {
    let refs = git(dir, &["for-each-ref", "--format=%(refname) %(objectname)"])?
        .lines()
        .filter_map(|line| line.split_once(' ').map(|(name, sha)| (name.to_string(), sha.to_string())))
        .collect();
    Ok(Baseline {
        head: git(dir, &["rev-parse", "HEAD"])?.trim().into(),
        branch: git(dir, &["symbolic-ref", "--short", "HEAD"])?.trim().into(),
        status: git(dir, &["status", "--porcelain=v1", "--untracked-files=all"])?,
        refs,
        stash: git(dir, &["stash", "list"])?,
    })
}

/// Where the repository's checkout moved since `before`: Sonata may only add `sonata/*` branches, leftovers and the
/// commits of discarded changes.
fn compare_baseline(before: &Baseline, after: &Baseline) -> Vec<String> {
    let mut problems = Vec::new();
    if after.head != before.head {
        problems.push(format!("HEAD moved from {} to {}", before.head, after.head));
    }
    if after.branch != before.branch {
        problems.push(format!("the checkout is on {} instead of {}", after.branch, before.branch));
    }
    if after.status != before.status {
        problems.push(format!("the checkout's status changed: {:?}", after.status));
    }
    for (name, sha) in &before.refs {
        match after.refs.get(name) {
            None => problems.push(format!("{name} is gone")),
            Some(now) if now != sha => problems.push(format!("{name} moved from {sha} to {now}")),
            Some(_) => {}
        }
    }
    for name in after.refs.keys().filter(|name| !before.refs.contains_key(*name)) {
        let sonatas = ["refs/heads/sonata/", "refs/sonata/leftovers/", "refs/sonata/discarded/"];
        if !sonatas.iter().any(|prefix| name.starts_with(prefix)) {
            problems.push(format!("{name} was added"));
        }
    }
    if !after.stash.trim().is_empty() {
        problems.push(format!("something was stashed: {}", after.stash.trim()));
    }
    problems
}

/// Passed and failed tests from Node's TAP report.
fn tap_counts(output: &str) -> Option<(u32, u32)> {
    let count = |key: &str| {
        output.lines().find_map(|line| line.trim().strip_prefix(key).and_then(|n| n.trim().parse::<u32>().ok()))
    };
    Some((count("# pass")?, count("# fail")?))
}

/// The page as the practice repository serves it before any change: the list, with the bug showing.
fn page_ok(body: &str) -> bool {
    body.contains("<h1>Price list</h1>") && body.contains("Pencil") && body.contains(">1.5<")
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------------------------------------------
// The PM's words: a port of the app's `nowText`, `taskStatus` (ProjectOverview.tsx), `pauseText` (workflows.ts), and of
// what the project's branch panel and the publication panel say (ProjectBranchPanel.tsx, PublicationPanel.tsx)

struct Words(Value);

impl Words {
    fn english() -> Self {
        Words(serde_json::from_str(EN).expect("app/locales/en.json parses"))
    }

    /// The string at `key` with each `{{name}}` filled in; the key itself when missing, as i18next shows it.
    fn t(&self, key: &str, vars: &[(&str, String)]) -> String {
        let found = key.split('.').try_fold(&self.0, |at, part| at.get(part)).and_then(Value::as_str);
        let mut text = found.unwrap_or(key).to_string();
        for (name, value) in vars {
            text = text.replace(&format!("{{{{{name}}}}}"), value);
        }
        text
    }

    /// The plural form of `key` for `count`, as i18next picks it in English: `<key>_one` for one, else `<key>_other`,
    /// with `{{count}}` and each of `vars` filled in.
    fn count(&self, key: &str, count: u64, vars: &[(&str, String)]) -> String {
        let form = if count == 1 { "one" } else { "other" };
        let mut all = vec![("count", count.to_string())];
        all.extend(vars.iter().cloned());
        self.t(&format!("{key}_{form}"), &all)
    }
}

/// A JSON value as text: strings as they are, null as nothing.
fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn present(value: &Value) -> Option<&Value> {
    Some(value).filter(|v| !v.is_null())
}

const STOPPED: [&str; 3] = ["failed", "blocked", "cancelled"];

/// A step at work: its name, and its round in a review loop (`stepText`).
fn step_text(now: &Value, w: &Words) -> String {
    match present(&now["round"]) {
        Some(round) => w.t(
            "overview.now.round",
            &[("step", text(&now["step"])), ("round", text(&round["round"])), ("max", text(&round["max"]))],
        ),
        None => w.t("overview.now.working", &[("step", text(&now["step"]))]),
    }
}

/// A part's line (`partText`): its number and title, then `now`, and the `more` words its key takes.
fn part_text(key: &str, part: &Value, now: String, more: &[(&str, String)], w: &Words) -> String {
    let words =
        [("number", text(&part["number"])), ("total", text(&part["total"])), ("title", text(&part["task"]["title"]))];
    w.t(key, &[words.as_slice(), &[("now", now)], more].concat())
}

/// A bot that waits for the PM, as `key` says (`dialog`: a dialog in its terminal; `stuck`: it can't go on): the bot by
/// its handle alone, then the step and its round, under `{key}Round`.
fn bot_text(key: &str, now: &Value, w: &Words) -> String {
    let (bot, step) = (("bot", text(&now["handle"])), ("step", text(&now["step"])));
    match present(&now["round"]) {
        Some(round) => w.t(
            &format!("overview.now.{key}Round"),
            &[bot, step, ("round", text(&round["round"])), ("max", text(&round["max"]))],
        ),
        None => w.t(&format!("overview.now.{key}"), &[bot, step]),
    }
}

fn now_text(now: &Value, w: &Words) -> String {
    match now["kind"].as_str().unwrap_or_default() {
        "not_started" => w.t("overview.now.not_started", &[]),
        "working" => step_text(now, w),
        // As the app shows it: the round under way is the one after the review that asked for the changes.
        "changes_requested" => {
            let asked = now["round"].as_u64().map_or_else(String::new, |round| round.saturating_sub(1).to_string());
            w.t("overview.now.changes_requested", &[("asked", asked), ("max", text(&now["max"]))])
        }
        "question" => match present(&now["round"]) {
            Some(round) => w.t(
                "overview.now.questionRound",
                &[("step", text(&now["step"])), ("round", text(&round["round"])), ("max", text(&round["max"]))],
            ),
            None => w.t("overview.now.question", &[("step", text(&now["step"]))]),
        },
        "dialog" => bot_text("dialog", now, w),
        "stuck" => bot_text("stuck", now, w),
        "approval" if now["changed"].as_bool() == Some(true) => w.t("overview.now.approvalChanged", &[]),
        "approval" => w.t("overview.now.approval", &[]),
        "paused" => pause_text(&now["glance"], w),
        "done" => w.t("overview.now.done", &[]),
        "stopped" => {
            let outcome = now["outcome"].as_str().filter(|o| STOPPED.contains(o)).unwrap_or("failed");
            w.t(&format!("overview.now.stopped_{outcome}"), &[])
        }
        // The part that waits for the PM, then where its bot asks, waits on a dialog or can't go on, or what its run
        // waits for.
        "part_needs_you" => {
            let (part, own) = (&now["part"], &now["part"]["now"]);
            match own["kind"].as_str() {
                Some("question") => part_text("overview.now.partQuestion", part, step_text(own, w), &[], w),
                Some("dialog") => {
                    part_text("overview.now.partDialog", part, step_text(own, w), &[("bot", text(&own["handle"]))], w)
                }
                Some("stuck") => {
                    part_text("overview.now.partStuck", part, step_text(own, w), &[("bot", text(&own["handle"]))], w)
                }
                _ => part_text("overview.now.partWaits", part, now_text(own, w), &[], w),
            }
        }
        "waits_turn" => waits_text(now, w),
        other => format!("({other})"),
    }
}

/// Why a delivery waits for its turn on the project's branch (`waits`, `aheadText`): the delivery it waits for, by its
/// title, unless the line itself or the branch holds it up; then how many deliveries wait before it.
fn waits_text(now: &Value, w: &Words) -> String {
    let key = |waits_for: &str| match waits_for {
        "working" => "overview.now.waitsTurn",
        "needs_you" => "overview.now.waitsTurnNeedsYou",
        "keep_or_discard" => "overview.now.waitsHeld",
        "tidying" => "overview.now.waitsTidying",
        "branch" => "overview.now.waitsBranch",
        _ => "overview.now.waitsQueue",
    };
    let waits_for = now["waits_for"].as_str().unwrap_or("queue");
    let names = waits_for != "branch" && waits_for != "queue";
    let line = match present(&now["holder"]).filter(|_| names) {
        Some(holder) => w.t(key(waits_for), &[("title", text(&holder["title"]))]),
        None => w.t(key(if names { "queue" } else { waits_for }), &[]),
    };
    match now["ahead"].as_u64().unwrap_or(0) {
        0 => line,
        ahead => format!("{line} · {}", w.count("overview.now.ahead", ahead, &[])),
    }
}

fn task_status(item: &Value, w: &Words) -> String {
    if item["turn_held"].as_bool() == Some(true) {
        return w.t("board.turnHeld", &[]);
    }
    if let Some(waiting) = present(&item["waiting"]).filter(|g| present(&g["pause"]).is_some()) {
        return pause_text(waiting, w);
    }
    // A delivery waits for its turn on the project's branch; a part, for the other parts of its delivery.
    if item["waiting_turn"].as_bool() == Some(true) {
        let key = if present(&item["orchestration_id"]).is_some() { "board.waitingTurn" } else { "board.waitingLine" };
        return w.t(key, &[]);
    }
    match item["outcome"].as_str().filter(|o| STOPPED.contains(o)) {
        Some(outcome) => w.t(&format!("orchestration.state.{outcome}"), &[]),
        None => w.t(&format!("overview.taskStatus.{}", text(&item["state"])), &[]),
    }
}

fn pause_text(g: &Value, w: &Words) -> String {
    let Some(pause) = present(&g["pause"]) else { return String::new() };
    let step = text(&g["step"]);
    let role = |role: &Value| w.t(&format!("deliverySetup.{}", text(role)), &[]);
    match pause["kind"].as_str().unwrap_or_default() {
        "approval" => w.t(
            "board.workflowPaused_approval",
            &[("step", present(&g["approval"]).map_or(step.clone(), |a| text(&a["step"])))],
        ),
        "decision" => w.t(
            "board.workflowPaused_decision",
            &[("step", present(&g["decision"]).map_or(step.clone(), |d| text(&d["step"])))],
        ),
        "review_rounds" => {
            let (round, max) = match present(&g["round"]) {
                Some(r) => (text(&r["round"]), text(&r["max"])),
                None => (text(&pause["rounds"]), text(&pause["rounds"])),
            };
            w.t("board.workflowPaused_review_rounds", &[("round", round), ("max", max)])
        }
        "verdict" => w.t(
            "board.workflowPaused_verdict",
            &[("step", step), ("verdict", w.t(&format!("verdict.{}", text(&pause["verdict"])), &[]))],
        ),
        "not_independent" => {
            let pair = present(&g["independence"]);
            let names = |extra: Vec<(&'static str, String)>| {
                let mut vars = vec![
                    ("step", pair.map_or(step.clone(), |p| text(&p["step"]))),
                    ("other", pair.map_or(String::new(), |p| text(&p["other"]))),
                ];
                vars.extend(extra);
                vars
            };
            let now = pair.map(|p| &p["now"]);
            match now.and_then(|n| n["kind"].as_str()) {
                Some("same_company") => {
                    let vendor = now.map_or(String::new(), |n| text(&n["vendor"]));
                    return w.t("board.workflowPaused_not_independent", &names(vec![("vendor", vendor)]));
                }
                Some("fixed") => return w.t("board.workflowPaused_not_independent_fixed", &names(vec![])),
                _ => {}
            }
            // removedBot: whether the paused step's own bot was removed (true) or the other step's (false). Only a
            // role gives the paused step another; the other step's bot being gone leaves the paused step its own.
            let removed = pair
                .filter(|p| p["now"]["kind"] == "unknown" && text(&p["now"]["bot"]).is_empty())
                .map(|p| text(&p["bot"]).is_empty());
            let paused = pair.map_or(step.clone(), |p| text(&p["step"]));
            match removed {
                Some(true) if present(&g["role"]).is_some() => {
                    w.t("board.workflowPaused_bot_missing_role", &[("role", role(&g["role"]))])
                }
                Some(true) => w.t("board.workflowPaused_not_independent_removed", &[("step", paused)]),
                Some(false) => w.t("board.workflowPaused_not_independent_earlier", &[("step", paused)]),
                None => {
                    let bot = now.map_or(String::new(), |n| text(&n["bot"]));
                    w.t("board.workflowPaused_not_independent_unknown", &names(vec![("bot", bot)]))
                }
            }
        }
        "bot_missing" if present(&g["role"]).is_some() => {
            w.t("board.workflowPaused_bot_missing_role", &[("role", role(&g["role"]))])
        }
        "bot_missing" => w.t("board.workflowPaused_bot_missing", &[("step", step)]),
        kind => w.t(&format!("board.workflowPaused_{kind}"), &[("step", step)]),
    }
}

/// Whether a card, as the PM read it, shows the parts line and names a part of `titles` that runs: on the running
/// part's line, or on the headline when that part waits for the PM.
fn shows_a_running_part(card: &Value, titles: &[String]) -> bool {
    let named = |key: &str| titles.iter().any(|title| !title.is_empty() && text(&card[key]).contains(title.as_str()));
    present(&card["parts"]).is_some() && (named("running_part") || named("now"))
}

/// What the Overview says, as the PM reads it, with the problem reports bots filed as `problems_shown` read them
/// (null: none read).
fn overview_texts(view: &Value, problems: &Value, w: &Words) -> Value {
    let (problem_list, problem_cards) = problem_texts(view, problems, w);
    let list = |key: &str| view[key].as_array().cloned().unwrap_or_default();
    let tasks = |key: &str| {
        list(key).iter().map(|item| json!({"task": item["title"], "status": task_status(item, w)})).collect::<Vec<_>>()
    };
    let deliveries: Vec<Value> = list("deliveries")
        .iter()
        .map(|d| {
            let steps: Vec<String> = d["steps"]
                .as_array()
                .map(|steps| steps.iter().map(|m| format!("{} ({})", text(&m["name"]), text(&m["state"]))).collect())
                .unwrap_or_default();
            let verified = present(&d["now"]["verified"])
                .map(|v| w.t("overview.now.verified", &[("passed", text(&v["passed"])), ("total", text(&v["total"]))]));
            let parts = present(&d["parts"])
                .map(|p| w.t("overview.parts", &[("done", text(&p["done"])), ("total", text(&p["total"]))]));
            // The part that runs, on a line of its own unless the headline names it as the part that waits for the PM.
            let headline = present(&d["now"]["part"]);
            let running = present(&d["parts"]["running"]).filter(|_| headline.is_none());
            let running_part = running.map(|p| part_text("overview.part", p, now_text(&p["now"], w), &[], w));
            // A part whose run waits for the PM shows its pause under the parts line, unless the card names that part.
            let named = |g: &Value| {
                [headline, running].into_iter().flatten().any(|p| p["task"]["workflow_run_id"] == g["run_id"])
            };
            let part_waits = present(&d["parts"]["waiting"]).filter(|g| !named(g)).map(|g| pause_text(g, w));
            // The lines under the headline: the review the task asked to skip, the defect proved test first, and the
            // draft pull request.
            let review_skipped =
                present(&d["review_skipped"]).map(|bot| w.t("overview.reviewSkipped", &[("bot", text(bot))]));
            let proof = present(&d["proof"]);
            let test_first = proof.map(|p| test_first_text(p, w));
            let test_changed =
                proof.and_then(|p| p["changed_test"].as_array()).filter(|f| !f.is_empty()).map(|files| {
                    let files = files.iter().map(|f| code_span(&text(f))).collect::<Vec<_>>();
                    w.t("overview.testChanged", &[("files", files.join(", "))])
                });
            json!({
                "task": d["task"]["title"], "route": d["route"], "now": now_text(&d["now"], w), "verified": verified,
                "now_kind": d["now"]["kind"], "part_kind": d["now"]["part"]["now"]["kind"],
                "steps": steps, "parts": parts, "running_part": running_part, "part_waits": part_waits,
                "copy": d["copy"]["kind"], "turn": d["turn"]["state"], "code": code_text(&d["copy"], &d["turn"], w),
                "task_status": task_status(&d["task"], w),
                "review_skipped": review_skipped, "test_first": test_first, "test_changed": test_changed,
                "publication": publication_text(&d["publication"], w), "publishable": d["publishable"],
                "problem": problem_cards.get(&text(&d["task"]["id"])),
            })
        })
        .collect();
    let earlier: Vec<Value> = list("earlier").iter().map(|e| e["title"].clone()).collect();
    let earlier_branches: Vec<Value> = list("earlier_branches")
        .iter()
        .map(|e| {
            let deliveries = branch_deliveries_text(e["deliveries"].as_u64().unwrap_or(0), w);
            json!({"id": e["id"], "branch": e["branch"], "deliveries": deliveries, "url": e["publication"]["url"]})
        })
        .collect();
    json!({
        "deliveries": deliveries, "needs_you": tasks("needs_you"), "waiting": tasks("waiting"), "earlier": earlier,
        "branch": branch_text(&view["branch"], w), "earlier_branches": earlier_branches, "problems": problem_list,
    })
}

/// What the Overview says of the problem reports bots filed (`ProblemsPanel.tsx`), from `problems_shown`. The list:
/// each report with who reported it, its words, the delivery and the step it came from when the Overview names them
/// (`stepOf`), and how often and when it was last reported, the engine's time where the app shows the PM's date. The
/// cards: each delivery's line, by its task, with its newest report on one line and how many more it has.
fn problem_texts(view: &Value, problems: &Value, w: &Words) -> (Vec<Value>, BTreeMap<String, String>) {
    let all = problems["all"].as_array().cloned().unwrap_or_default();
    let deliveries = view["deliveries"].as_array().cloned().unwrap_or_default();
    let of = |d: &Value, p: &Value| {
        problems["of"][text(&d["task"]["id"])].as_array().is_some_and(|ids| ids.contains(&p["id"]))
    };
    let by = |p: &Value| match text(&p["handle"]).trim() {
        "" => None,
        handle => Some(("bot", handle.to_string())),
    };
    let list = all
        .iter()
        .map(|p| {
            let delivery = deliveries.iter().find(|d| of(d, p));
            let step = delivery.and_then(|d| {
                let own_run = present(&p["run_id"]).is_some() && p["run_id"] == d["task"]["workflow_run_id"];
                let name = problems["steps"][text(&d["route"])][text(&p["step_id"])].as_str().filter(|_| own_run)?;
                d["steps"].as_array()?.iter().any(|s| s["name"] == name).then(|| name.to_string())
            });
            let date = ("date", text(&p["last_at"]));
            json!({
                "by": by(p).map_or_else(|| w.t("overview.problems.byBot", &[]), |b| w.t("overview.problems.by", &[b])),
                "text": p["text"],
                "from": delivery.map(|d| w.t("overview.problems.from", &[("title", text(&d["task"]["title"]))])),
                "step": step,
                "reported": w.count("overview.problems.reported", p["count"].as_u64().unwrap_or(1), &[date]),
            })
        })
        .collect();
    let mut cards = BTreeMap::new();
    for d in &deliveries {
        let own: Vec<&Value> = all.iter().filter(|p| of(d, p)).collect();
        let Some(newest) = own.first() else { continue };
        let quote = ("text", card_quote(&text(&newest["text"]), CARD_QUOTE));
        let mut line = match by(newest) {
            Some(bot) => w.t("overview.problems.onCard", &[bot, quote]),
            None => w.t("overview.problems.onCardByBot", &[quote]),
        };
        if own.len() > 1 {
            line = format!("{line} · {}", w.count("overview.problems.more", own.len() as u64 - 1, &[]));
        }
        cards.insert(text(&d["task"]["id"]), line);
    }
    (list, cards)
}

/// A bot's report on one line, cut to `max` characters, as a delivery's card quotes it (`oneLine`).
fn card_quote(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let cut: String = line.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

/// What a delivery's card says of the code under its headline (`copy`, and its `turn` on the project's branch): the
/// branch being tidied for the next delivery or failing to be, a held delivery's changes, and what the PM decided.
fn code_text(copy: &Value, turn: &Value, w: &Words) -> Option<String> {
    let mut lines = Vec::new();
    match copy["kind"].as_str() {
        Some("failed") => lines.push(w.t("overview.copyFailed", &[])),
        Some("removing") => lines.push(w.t("overview.copyRemoving", &[])),
        Some("handing_on") => lines.push(w.t("overview.copyHandingOn", &[])),
        Some("kept") => lines.push(w.t("overview.copyKept", &[])),
        Some("hand_on_failed") => lines.push(w.t("overview.copyHandOnFailed", &[])),
        _ => {}
    }
    match turn["state"].as_str() {
        Some("held") => {
            lines.push(w.t("overview.held", &[]));
            match turn["hold"].as_str() {
                Some("rewritten") => lines.push(w.t("overview.heldRewritten", &[])),
                Some("moved") => lines.push(w.t("overview.heldMoved", &[])),
                _ => {}
            }
            if present(&turn["leftovers"]).is_some() && turn["hold"] != "moved" {
                lines.push(w.t("overview.heldLeftovers", &[]));
            }
        }
        Some("kept") => lines.push(w.t("overview.kept", &[])),
        Some("discarded") => lines.push(w.t("overview.discarded", &[])),
        _ => {}
    }
    (!lines.is_empty()).then(|| lines.join(" "))
}

/// How many finished deliveries a branch holds, as its panel and the earlier branches say (`deliveriesText`).
fn branch_deliveries_text(count: u64, w: &Words) -> String {
    match count {
        0 => w.t("overview.branch.none", &[]),
        n => w.count("overview.branch.deliveries", n, &[]),
    }
}

/// The project's branch as its panel on the Overview reads (`ProjectBranchPanel.tsx`): its name, how many finished
/// deliveries are on it and which works on it now, whether Sonata can't use it or is putting it away, its pull request
/// and the panel's button.
fn branch_text(branch: &Value, w: &Words) -> Value {
    let Some(b) = present(branch) else { return Value::Null };
    let deliveries = branch_deliveries_text(b["deliveries"].as_u64().unwrap_or(0), w);
    let working = present(&b["working"]).map(|title| w.t("overview.branch.working", &[("title", text(title))]));
    let state = if present(&b["problem"]).is_some() {
        Some(w.t("overview.branch.problem", &[]))
    } else {
        (b["status"] == "retiring").then(|| w.t("overview.branch.retiring", &[]))
    };
    json!({
        "id": b["id"], "branch": b["branch"], "status": b["status"], "busy": b["busy"],
        "name": w.t("overview.branch.name", &[("branch", text(&b["branch"]))]), "deliveries": deliveries,
        "working": working, "state": state, "publication": publication_text(&b["publication"], w),
        "button": publication_button(b["publishable"] == true, &b["publication"], w),
    })
}

/// The branch panel (`branch_text`) as a line of `trial.log`: its count and its button, each quoted once, in the
/// app's words.
fn panel_line(branch: &str, panel: &Value) -> String {
    let button = panel["button"].as_str().map_or("no button".to_string(), |label| format!("\"{label}\""));
    format!("{branch}: \"{}\"; the panel offers {button}", text(&panel["deliveries"]))
}

// ---------------------------------------------------------------------------------------------------------------
// Runs

/// A loop step's rounds in order, each with its verdict: the round Sonata stamped on the step's receipt, or the
/// visit's place when no receipt carries one.
fn review_rounds(visits: &[Value], step: &str) -> Vec<Value> {
    visits
        .iter()
        .filter(|v| v["step"] == step && present(&v["verdict"]).is_some())
        .enumerate()
        .map(|(i, v)| {
            let stamped = v["receipts"].as_array().and_then(|r| r.iter().find_map(|r| r["round"].as_u64()));
            json!({"round": stamped.unwrap_or(i as u64 + 1), "verdict": v["verdict"], "visit": v["n"],
                   "receipts": v["receipts"].as_array().map(|r| r.iter().map(|r| r["id"].clone()).collect::<Vec<_>>())})
        })
        .collect()
}

/// A round asked for changes and a later round of the same loop passed.
fn correction_round(rounds: &[Value]) -> bool {
    rounds
        .iter()
        .position(|r| r["verdict"] == "changes_needed")
        .is_some_and(|first| rounds[first + 1..].iter().any(|r| r["verdict"] == "passed"))
}

fn last_verdict(rounds: &[Value]) -> Option<String> {
    rounds.last().map(|r| text(&r["verdict"]))
}

/// A `delivery_proposal` card as the board's task form fills it in (`App.tsx` reviewProposal, `WorkItemForm`
/// submit): the bot's title, its request as the instructions, its files, its route by name, started at once.
fn proposal_task(card: &Message) -> Option<NewWorkItem> {
    if card.system_code.as_deref() != Some("delivery_proposal") {
        return None;
    }
    let params = card.system_params.as_ref()?;
    let field = |key: &str| params.get(key).and_then(Value::as_str).map(str::to_string);
    let (title, workflow, _why, request) = (field("title")?, field("workflow")?, field("why")?, field("request")?);
    Some(NewWorkItem {
        parent_id: None,
        title,
        instructions: request,
        executor: Executor::Workflow { name: workflow },
        manual_start: false,
        depends_on: vec![],
        files: card.attachments.iter().map(|a| a.path.clone()).collect(),
        review_depth: Default::default(),
    })
}

fn task_input(title: &str, request: &str, route: &str, manual_start: bool) -> NewWorkItem {
    NewWorkItem {
        parent_id: None,
        title: title.into(),
        instructions: request.into(),
        executor: Executor::Workflow { name: route.into() },
        manual_start,
        depends_on: vec![],
        files: vec![],
        review_depth: Default::default(),
    }
}

fn route_of(input: &NewWorkItem) -> String {
    match &input.executor {
        Executor::Workflow { name } => name.clone(),
        Executor::Bot { handle } => format!("@{handle}"),
    }
}

fn word<T: Serialize>(value: &T) -> String {
    text(&serde_json::to_value(value).unwrap_or(Value::Null))
}

fn why<E: fmt::Display + fmt::Debug>(e: E) -> String {
    let (shown, debug) = (e.to_string(), format!("{e:?}"));
    if debug.contains(&shown) && debug.len() <= shown.len() + 2 {
        shown
    } else {
        format!("{shown} [{debug}]")
    }
}

fn now_stamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

// ---------------------------------------------------------------------------------------------------------------
// The runtime the engine gets: Herdr, except that a dry trial refuses every bot start

struct TrialRuntime {
    herdr: Arc<HerdrRuntime>,
    dry: bool,
    starts: Mutex<Vec<Value>>,
    stopped: Mutex<Option<Res<()>>>,
}

#[async_trait]
impl BotRuntime for TrialRuntime {
    async fn health(&self) -> Result<RuntimeHealth, RuntimeError> {
        self.herdr.health().await
    }

    async fn cli_help(&self, executable: &str) -> Option<String> {
        self.herdr.cli_help(executable).await
    }

    async fn start_bot(&self, spec: &LaunchSpec) -> Result<RuntimeBot, RuntimeError> {
        if self.dry {
            self.starts
                .lock()
                .unwrap()
                .push(json!({"handle": spec.handle, "agent": spec.agent, "refused": true, "at": now_stamp()}));
            return Err(RuntimeError::StartFailed("the dry trial starts no bot".into()));
        }
        let bot = self.herdr.start_bot(spec).await?;
        self.starts.lock().unwrap().push(json!({
            "handle": spec.handle, "agent": spec.agent, "kind": spec.kind, "pane": bot.pane_id, "args": spec.args,
            "env": spec.env, "at": now_stamp(),
        }));
        Ok(bot)
    }

    async fn prompt(&self, bot: &RuntimeBot, text: &str) -> Result<(), RuntimeError> {
        self.herdr.prompt(bot, text).await
    }

    async fn inspect(&self, bot: &RuntimeBot) -> Result<Inspection, RuntimeError> {
        self.herdr.inspect(bot).await
    }

    async fn read_output(&self, bot: &RuntimeBot, lines: u32) -> Result<String, RuntimeError> {
        self.herdr.read_output(bot, lines).await
    }

    async fn snapshot(&self, bot: &RuntimeBot, lines: u32) -> Result<String, RuntimeError> {
        self.herdr.snapshot(bot, lines).await
    }

    async fn terminal(&self, bot: &RuntimeBot, lines: u32) -> Result<String, RuntimeError> {
        self.herdr.terminal(bot, lines).await
    }

    async fn send_keys(&self, bot: &RuntimeBot, keys: &[&str]) -> Result<(), RuntimeError> {
        self.herdr.send_keys(bot, keys).await
    }

    async fn stop_bot(&self, bot: &RuntimeBot) -> Result<(), RuntimeError> {
        self.herdr.stop_bot(bot).await
    }

    async fn shutdown(&self) {
        let _ = self.shutdown_checked().await;
    }

    /// Stopping the Herdr session stops every pane in it; the trial records whether it did.
    async fn shutdown_checked(&self) -> Result<(), RuntimeError> {
        let result = self.herdr.shutdown_checked().await;
        *self.stopped.lock().unwrap() = Some(result.clone().map_err(|e| e.to_string()));
        result
    }

    fn subscribe(&self) -> broadcast::Receiver<RuntimeEvent> {
        self.herdr.subscribe()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The machine around the trial

/// The PATH, shell and language the app hands Herdr (`main.rs` user_env), so bots start as they would in the app.
struct UserEnv {
    search_path: String,
    server_env: Vec<(String, String)>,
}

async fn user_env() -> UserEnv {
    let shell = detect::user_shell();
    let login = detect::login_shell_env(&shell, LOGIN_SHELL_LIMIT).await;
    let home = dirs::home_dir().unwrap_or_default();
    let search_path =
        detect::search_path(login.as_ref().map(|e| e.path.as_str()), &home, std::env::var("PATH").ok().as_deref());
    let apple_locale = detect::apple_locale().await;
    let lang = detect::utf8_lang(login.as_ref().and_then(|e| e.lang.as_deref()), apple_locale.as_deref());
    let server_env = vec![
        ("PATH".to_string(), search_path.clone()),
        ("SHELL".to_string(), shell.display().to_string()),
        ("LANG".to_string(), lang),
    ];
    UserEnv { search_path, server_env }
}

fn on_path(name: &str, search_path: &str) -> Option<PathBuf> {
    std::env::split_paths(search_path).map(|dir| dir.join(name)).find(|path| path.is_file())
}

fn newest_change(dir: &Path) -> Option<std::time::SystemTime> {
    let mut newest = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let changed = if path.is_dir() { newest_change(&path) } else { entry.metadata().ok()?.modified().ok() };
        newest = newest.max(changed);
    }
    newest
}

/// The folder with sbot, and whether it is built from the current sources: bots hand in results with it.
fn sbot_dir() -> (PathBuf, Res<String>) {
    let dir = std::env::var_os("SONATA_TRIAL_SBOT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(REPO).join("target/debug"));
    let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
    let built = std::fs::metadata(dir.join("sbot")).and_then(|m| m.modified());
    let Ok(built) = built else {
        return (dir.clone(), Err(format!("no sbot in {} (cargo build -p sbot)", dir.display())));
    };
    let sources =
        ["crates/sbot", "crates/bridge-proto"].map(|crate_dir| newest_change(&Path::new(REPO).join(crate_dir)));
    let result = match sources.into_iter().flatten().max() {
        Some(changed) if changed > built => {
            Err(format!("{}/sbot is older than its sources (cargo build -p sbot)", dir.display()))
        }
        _ => Ok(format!("{}/sbot", dir.display())),
    };
    (dir, result)
}

fn listening(port: u16) -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(500)).is_ok()
}

fn port_listeners(port: u16) -> Vec<String> {
    let output = Command::new("lsof").args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Fpc"]).output();
    let Ok(output) = output else { return vec![] };
    let mut found = Vec::new();
    let mut pid = String::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some(p) = line.strip_prefix('p') {
            pid = p.to_string();
        } else if let Some(c) = line.strip_prefix('c') {
            found.push(format!("{pid} {c}"));
        }
    }
    found
}

fn get_page(port: u16) -> Res<String> {
    let mut stream = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(2))
        .map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(|e| e.to_string())?;
    stream.write_all(b"GET / HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n").map_err(|e| e.to_string())?;
    let mut body = String::new();
    stream.read_to_string(&mut body).map_err(|e| e.to_string())?;
    Ok(body)
}

#[derive(Debug, Clone, Serialize)]
struct Proc {
    pid: u32,
    command: String,
    cwd: Option<String>,
}

/// The processes that name the trial or work in its folder, as `sort_processes` sorts them.
#[derive(Debug, Default)]
struct Processes {
    /// The trial's own: in its Herdr session, or working in its data, bots or practice folder.
    trial: Vec<Proc>,
    /// The rest that name the trial folder or work elsewhere in it, such as someone's `tail -f` of `trial.log` or a
    /// loop that waits on it: listed, never counted as the trial's, never stopped.
    observers: Vec<Proc>,
}

impl Processes {
    /// The trial's processes the harness may stop: those its bots and runtime started, in the Herdr session or working
    /// in the data or bots folder. A shell someone opened in the practice repository is reported and left alone.
    fn stoppable(&self, layout: &Layout, session: &str) -> Vec<u32> {
        let started = |p: &&Proc| {
            p.command.contains(session)
                || p.cwd
                    .as_deref()
                    .is_some_and(|c| Path::new(c).starts_with(&layout.data) || Path::new(c).starts_with(&layout.bots))
        };
        self.trial.iter().filter(started).map(|p| p.pid).collect()
    }
}

/// The trial's processes and its observers, from `ps` and the working folders `lsof` gives.
fn trial_processes(layout: &Layout, session: &str) -> Processes {
    let mut cwds: BTreeMap<u32, String> = BTreeMap::new();
    if let Ok(output) = Command::new("lsof").args(["-nP", "-d", "cwd", "-Fpn"]).stderr(Stdio::null()).output() {
        let mut pid = 0;
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if let Some(p) = line.strip_prefix('p') {
                pid = p.parse().unwrap_or(0);
            } else if let Some(n) = line.strip_prefix('n') {
                cwds.insert(pid, n.to_string());
            }
        }
    }
    let Ok(output) = Command::new("ps").args(["-axo", "pid=,ppid=,command="]).output() else {
        return Processes::default();
    };
    let listed: Vec<(u32, u32, String)> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let (pid, parent) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
            Some((pid, parent, parts.collect::<Vec<_>>().join(" ")))
        })
        .collect();
    sort_processes(&listed, &cwds, layout, session, std::process::id())
}

/// Sorts the processes `listed` as (pid, parent, command), with their working folders `cwds`. The trial's own run in
/// its Herdr session (`session` in the command) or work in its data, bots or practice folder. A process that only
/// names the trial folder, or works elsewhere in it, is an observer: in the first live trial an observer's `tail -f`
/// of `trial.log` and a wait loop failed the leftover check. The harness (`me`), the processes that started it and
/// the `ps` and `lsof` it runs are left out: a shell that ran it may name the trial folder.
fn sort_processes(
    listed: &[(u32, u32, String)],
    cwds: &BTreeMap<u32, String>,
    layout: &Layout,
    session: &str,
    me: u32,
) -> Processes {
    let mut ancestors = BTreeSet::from([me]);
    let mut at = me;
    while let Some(&(_, parent, _)) = listed.iter().find(|(pid, ..)| *pid == at) {
        if parent <= 1 || !ancestors.insert(parent) {
            break;
        }
        at = parent;
    }
    let fixture = layout.fixture();
    let own = [layout.data.as_path(), layout.bots.as_path(), fixture.as_path()];
    let mut found = Processes::default();
    for (pid, _, command) in listed {
        if ancestors.contains(pid) || command.starts_with("ps ") || command.starts_with("lsof ") {
            continue;
        }
        let cwd = cwds.get(pid).cloned();
        let within = |dir: &Path| cwd.as_deref().is_some_and(|c| Path::new(c).starts_with(dir));
        let trial = command.contains(session) || own.into_iter().any(within);
        let observer = !trial && (names(command, &layout.root) || within(&layout.root));
        let found_in = if trial {
            &mut found.trial
        } else if observer {
            &mut found.observers
        } else {
            continue;
        };
        found_in.push(Proc { pid: *pid, command: command.clone(), cwd });
    }
    found
}

/// Whether `command` names the folder `dir` or something in it, not another folder whose name starts the same.
fn names(command: &str, dir: &Path) -> bool {
    let dir = dir.display().to_string();
    command
        .match_indices(&dir)
        .any(|(at, _)| !command[at + dir.len()..].starts_with(|c: char| c.is_alphanumeric() || "-_.".contains(c)))
}

// ---------------------------------------------------------------------------------------------------------------
// The trial

#[derive(Debug, Clone, Copy)]
enum Who {
    Admin,
    Pm,
}

#[derive(Debug, Clone, Copy)]
enum Plan {
    Planned,
    /// An unplanned PM answer to a pause, only with --allow-pm-recovery.
    Recovery,
    /// A stop so a task the scenario leaves spends nothing more: its time ran out, or its bot waits for an answer
    /// the PM won't give.
    Safety,
}

struct Trial {
    args: Args,
    layout: Layout,
    words: Words,
    log: Mutex<std::fs::File>,
    results: Mutex<Results>,
    project: OnceLock<String>,
    snapshots: AtomicU32,
    /// What each scenario set bots to work on, in order, for `usage` and `problems`.
    worked: Mutex<Vec<(Scenario, Worked)>>,
    /// The problem reports the PM dismissed, as they were then: the project's list no longer has them.
    dismissed: Mutex<Vec<ProblemReport>>,
}

impl Trial {
    fn say(&self, line: impl AsRef<str>) {
        let line = format!("{} {}", chrono::Local::now().format("%H:%M:%S"), line.as_ref());
        println!("{line}");
        let _ = writeln!(self.log.lock().unwrap(), "{line}");
    }

    fn save(&self) {
        let results = self.results.lock().unwrap();
        let body = serde_json::to_vec_pretty(&results.json()).unwrap_or_default();
        if let Err(e) = std::fs::write(&results.path, body) {
            eprintln!("could not write {}: {e}", results.path.display());
        }
    }

    fn check(&self, id: &'static str, status: Status, detail: impl Into<String>, evidence: Value) {
        debug_assert!(CHECKS.iter().any(|c| c.id == id), "unknown check {id}");
        let detail = detail.into();
        self.say(format!("[check] {id}: {} - {detail}", status.word()));
        self.results.lock().unwrap().records.insert(id, Record { status, detail, evidence });
        self.save();
    }

    /// Records a check that a scenario may read twice, as `publish` and `publish-update` read the forge's other
    /// remote: a failure the first reading recorded stays, with both details.
    fn check_again(&self, id: &'static str, status: Status, detail: String, evidence: Value) {
        let earlier = self.results.lock().unwrap().records.get(id).cloned();
        match earlier {
            Some(earlier) if earlier.status == Status::Failed && status != Status::Failed => {
                let detail = format!("{}; then: {detail}", earlier.detail);
                self.check(id, Status::Failed, detail, json!({"earlier": earlier.evidence, "then": evidence}));
            }
            _ => self.check(id, status, detail, evidence),
        }
    }

    fn passed_if(&self, id: &'static str, ok: bool, detail: impl Into<String>, evidence: Value) {
        self.check(id, if ok { Status::Passed } else { Status::Failed }, detail, evidence);
    }

    /// Logs an action the harness took as the admin or the PM, with what came of it.
    fn act<T>(
        &self,
        who: Who,
        scenario: Option<Scenario>,
        action: &str,
        plan: Plan,
        detail: Value,
        result: Res<T>,
    ) -> Res<T> {
        let outcome = match &result {
            Ok(_) => "ok".to_string(),
            Err(e) => format!("refused: {e}"),
        };
        let (who, plan) = (format!("{who:?}").to_lowercase(), format!("{plan:?}").to_lowercase());
        let scope = scenario.map_or(String::new(), |s| format!("[{s}] "));
        self.say(format!("{scope}[{who}] {action} ({plan}) {detail} -> {outcome}"));
        self.results.lock().unwrap().actions.push(json!({
            "at": now_stamp(), "who": who, "scenario": scenario.map(Scenario::name), "action": action,
            "kind": plan, "detail": detail, "result": outcome,
        }));
        self.save();
        result
    }

    fn cleanup_note(&self, key: &str, value: Value) {
        self.results.lock().unwrap().cleanup.insert(key.into(), value);
        self.save();
    }

    async fn snapshot(&self, engine: &Engine, label: &str) {
        let Some(project) = self.project.get() else { return };
        let scoped = engine.request_project(Some(project), &[]).map_err(why);
        let view = match &scoped {
            Ok(scoped) => scoped.project_overview().await.map_err(why),
            Err(e) => Err(e.clone()),
        };
        let view = match view.and_then(|v| serde_json::to_value(v).map_err(why)) {
            Ok(view) => view,
            Err(e) => return self.say(format!("[overview] could not read the Overview at {label}: {e}")),
        };
        let problems = match &scoped {
            Ok(scoped) => problems_shown(scoped, &view).unwrap_or_else(|e| json!({"error": e})),
            Err(_) => Value::Null,
        };
        let texts = overview_texts(&view, &problems, &self.words);
        let name = format!("{:02}-{label}.json", self.snapshots.fetch_add(1, Ordering::SeqCst) + 1);
        let body = json!({"label": label, "at": now_stamp(), "texts": texts, "overview": view, "problems": problems});
        let path = self.layout.root.join("overview").join(&name);
        if let Err(e) = std::fs::write(&path, serde_json::to_vec_pretty(&body).unwrap_or_default()) {
            self.say(format!("[overview] could not write {}: {e}", path.display()));
        }
        self.say(format!("[overview] {label}: {}", texts["deliveries"]));
        self.results
            .lock()
            .unwrap()
            .snapshots
            .push(json!({"file": format!("overview/{name}"), "label": label, "texts": texts}));
        self.save();
    }

    async fn run(&self) -> bool {
        self.say(format!(
            "Delivery routes trial, {} mode, scenarios {:?}, in {}",
            if self.args.mode == Mode::Dry { "dry" } else { "live" },
            self.args.scenarios.iter().map(|s| s.name()).collect::<Vec<_>>(),
            self.layout.root.display()
        ));
        self.check(
            "isolation",
            Status::Passed,
            "fresh folders of one trial folder; no link leads out",
            json!({"root": self.layout.root, "data": self.layout.data, "bots": self.layout.bots}),
        );
        let user = user_env().await;
        let mut refusals = self.preflight(&user).await;
        let baseline = match self.fixture() {
            Ok(baseline) => Some(baseline),
            Err(e) => {
                self.check("fixture", Status::Failed, e.clone(), Value::Null);
                refusals.push(e);
                None
            }
        };
        // Bots would work on a practice repository that does not behave as planned.
        let broken: Vec<&str> = ["fixture_tests", "fixture_page"]
            .into_iter()
            .filter(|id| self.results.lock().unwrap().records.get(id).is_some_and(|r| r.status == Status::Failed))
            .collect();
        if !broken.is_empty() {
            refusals.push(format!("the practice repository failed {}", broken.join(", ")));
        }
        let herdr = std::env::var_os("SONATA_HERDR_BIN").map(PathBuf::from).filter(|p| p.is_file());
        if herdr.is_none() {
            let e = "SONATA_HERDR_BIN must name the herdr binary".to_string();
            self.check("herdr", Status::Failed, e.clone(), Value::Null);
            refusals.push(e);
        }
        let ended = match (herdr, &baseline) {
            (Some(herdr), Some(_)) if self.args.mode == Mode::Dry || refusals.is_empty() => {
                self.with_engine(herdr, &user).await
            }
            _ => Err(format!("refused before starting Sonata: {}", refusals.join("; "))),
        };
        self.closing_checks(baseline.as_ref());
        self.finish(ended)
    }

    /// Records how the trial ended, `finished` or what stopped it, and says whether it succeeded: it ran to its end
    /// and no check failed. A trial that stopped early fails `trial_outcome` with what stopped it, whatever its other
    /// checks saw.
    fn finish(&self, ended: Res<()>) -> bool {
        let outcome = match &ended {
            Ok(()) => "finished".to_string(),
            Err(e) => e.clone(),
        };
        self.passed_if("trial_outcome", ended.is_ok(), outcome.clone(), Value::Null);
        let failed = {
            let mut results = self.results.lock().unwrap();
            results.outcome = outcome.clone();
            results.complete = true;
            results.failed()
        };
        self.save();
        self.say(format!("Trial over: {outcome}"));
        self.say(format!("Results: {}", self.layout.root.join("results.json").display()));
        if !failed.is_empty() {
            self.say(format!("Failed checks: {}", failed.join(", ")));
        }
        failed.is_empty()
    }

    /// What must hold before Sonata starts. A live trial refuses to start with any problem; a dry one records
    /// them and goes on, since it starts no bot.
    async fn preflight(&self, user: &UserEnv) -> Vec<String> {
        let mut problems = Vec::new();
        let (sbot, built) = sbot_dir();
        match built {
            Ok(path) => self.check("sbot", Status::Passed, path, json!({"dir": sbot})),
            Err(e) => {
                self.check("sbot", Status::Failed, e.clone(), json!({"dir": sbot}));
                problems.push(e);
            }
        }
        match self.args.mode {
            // Found only: a dry trial runs no provider's command at all.
            Mode::Dry => {
                let found: BTreeMap<&str, Option<PathBuf>> =
                    ["codex", "claude"].into_iter().map(|name| (name, on_path(name, &user.search_path))).collect();
                let all = found.values().all(Option::is_some);
                self.passed_if("providers", all, "looked up on the login shell's PATH; not run (dry)", json!(found));
            }
            Mode::Live => {
                let mut found = BTreeMap::new();
                for provider in [Provider::Codex, Provider::Claude] {
                    let status = detect::detect(provider, &user.search_path).await;
                    if status.logged_in != Some(true) {
                        problems.push(format!("{} is not installed or not signed in", provider.as_str()));
                    }
                    found.insert(
                        provider.as_str(),
                        json!({"path": status.path, "version": status.version, "logged_in": status.logged_in}),
                    );
                }
                let ok = found.values().all(|s| s["logged_in"] == true);
                self.passed_if("providers", ok, "the app's own provider detection", json!(found));
            }
        }
        let port = self.args.port;
        if listening(port) {
            let who = port_listeners(port);
            self.check(
                "port_free_at_start",
                Status::Failed,
                format!("port {port} is taken: {who:?}"),
                json!({"port": port, "listeners": who}),
            );
            problems.push(format!("port {port} is taken"));
        } else {
            self.check("port_free_at_start", Status::Passed, format!("port {port} is free"), json!({"port": port}));
        }
        problems
    }

    /// The practice repository, its baseline and a look at it working as planned before any bot sees it.
    fn fixture(&self) -> Res<Baseline> {
        let dir = self.layout.fixture();
        make_fixture(&dir)?;
        let commits = git(&dir, &["rev-list", "--count", "HEAD"])?.trim().to_string();
        let files: Vec<String> = git(&dir, &["ls-files"])?.lines().map(str::to_string).collect();
        let mut planned: Vec<String> = fixture_files().iter().map(|(name, _)| name.to_string()).collect();
        planned.sort();
        let baseline = read_baseline(&dir)?;
        let ok = commits == "1" && baseline.branch == "main" && baseline.status.is_empty() && files == planned;
        let evidence = json!({"path": dir, "head": baseline.head, "branch": baseline.branch, "files": files});
        self.passed_if(
            "fixture",
            ok,
            format!("{commits} commit on {} at {}", baseline.branch, baseline.head),
            evidence,
        );
        std::fs::write(
            self.layout.root.join("baseline.json"),
            serde_json::to_vec_pretty(&baseline).unwrap_or_default(),
        )
        .map_err(|e| e.to_string())?;

        let tests = Command::new("node").args(["--test", "--test-reporter=tap"]).current_dir(&dir).output();
        match tests {
            Ok(output) => {
                let report = String::from_utf8_lossy(&output.stdout).into_owned();
                let counts = tap_counts(&report);
                let detail = match counts {
                    Some((pass, fail)) => format!("{pass} passed, {fail} failed"),
                    None => "no TAP summary".into(),
                };
                self.passed_if("fixture_tests", counts == Some((3, 1)), detail, json!({"counts": counts}));
            }
            Err(e) => self.check("fixture_tests", Status::Failed, format!("could not run node: {e}"), Value::Null),
        }

        let port = self.args.port;
        if listening(port) {
            self.check("fixture_page", Status::Failed, format!("port {port} is taken"), Value::Null);
        } else {
            let server = Command::new("node")
                .arg("server.js")
                .current_dir(&dir)
                .env("PORT", port.to_string())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            match server {
                Ok(mut child) => {
                    let begun = Instant::now();
                    while !listening(port) && begun.elapsed() < Duration::from_secs(5) {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    let page = get_page(port);
                    let _ = child.kill();
                    let _ = child.wait();
                    match page {
                        Ok(body) => self.passed_if(
                            "fixture_page",
                            page_ok(&body),
                            format!("http://127.0.0.1:{port}/ answered ({} bytes)", body.len()),
                            json!({"sha256": sha256_hex(body.as_bytes())}),
                        ),
                        Err(e) => self.check("fixture_page", Status::Failed, e, Value::Null),
                    }
                }
                Err(e) => self.check("fixture_page", Status::Failed, format!("could not start node: {e}"), Value::Null),
            }
        }
        Ok(baseline)
    }

    /// Starts Sonata's engine as the app does, runs the trial in it and stops it, also on Ctrl-C. Ends `Ok` when
    /// the trial ran to its end, else with what stopped it.
    async fn with_engine(&self, herdr: PathBuf, user: &UserEnv) -> Res<()> {
        let paths = AppPaths::new(&self.layout.data, &self.layout.bots);
        if let Err(e) =
            paths.ensure().map_err(|e| e.to_string()).and_then(|()| refuse_links(&[&paths.data_dir, &paths.bots_root]))
        {
            return Err(format!("refused: {e}"));
        }
        let _lock = match paths.lock() {
            Ok(lock) => lock,
            Err(e) => return Err(format!("refused: could not lock the data folder: {e}")),
        };
        let (sbot, _) = sbot_dir();
        let guard = Arc::new(TrialRuntime {
            herdr: HerdrRuntime::new_with_env(herdr, paths.herdr_session(), user.server_env.clone()),
            dry: self.args.mode == Mode::Dry,
            starts: Mutex::new(vec![]),
            stopped: Mutex::new(None),
        });
        let store = match Store::open(&paths.db_path()) {
            Ok(store) => store,
            Err(e) => return Err(format!("could not open the trial's database: {}", why(e))),
        };
        let engine = Engine::new(
            store,
            guard.clone(),
            EngineConfig {
                paths: paths.clone(),
                sbot_dir: sbot,
                fallback_lines: 200,
                turn_start_grace: Some(Duration::from_secs(10)),
            },
        );
        engine.set_system_language("en");
        engine.set_command_path(user.search_path.clone());
        // The real gh and glab never run: the engine gets only the fakes of the publish scenario's forge.
        let forge_asked = Arc::new(Mutex::new(Vec::new()));
        let forge_bin = self.layout.root.join("forge").join("bin");
        engine.set_forge_resolver(forge_resolver(forge_bin, user.search_path.clone(), forge_asked.clone()));
        if let Err(e) = engine.ensure_default_bots() {
            self.say(format!("could not complete the default setup: {}", why(e)));
        }
        let _ = engine.sweep_evidence();
        let events = engine.run_event_loop();
        let watchdog = engine.run_watchdog(WATCHDOG_EVERY);
        let bridge = sonata_core::bridge::serve(&paths.bridge_socket(), engine.clone());
        let outcome = match bridge {
            Err(e) => Err(format!("could not serve the bridge: {e}")),
            Ok(bridge) => {
                let outcome = tokio::select! {
                    result = self.inside(&engine, &paths) => result.map_err(|e| format!("stopped: {e}")),
                    signal = interrupted() => {
                        self.say(format!("{signal}: stopping the trial and cleaning up"));
                        Err(format!("interrupted by {signal}"))
                    }
                };
                self.snapshot(&engine, "end").await;
                bridge.abort();
                outcome
            }
        };
        engine.shutdown().await;
        events.abort();
        watchdog.abort();
        // Once every bot has stopped, so the CLIs' logs are complete.
        if self.args.mode == Mode::Live {
            self.record_usage(&engine, &paths);
            self.record_problems(&paths);
        }
        let stopped = guard.stopped.lock().unwrap().clone();
        match stopped {
            Some(Ok(())) => self.check("runtime_stopped", Status::Passed, "the Herdr session stopped", Value::Null),
            Some(Err(e)) => self.check("runtime_stopped", Status::Failed, e, Value::Null),
            None => self.check("runtime_stopped", Status::Failed, "the runtime was not asked to stop", Value::Null),
        }
        let starts = guard.starts.lock().unwrap().clone();
        if self.args.mode == Mode::Dry {
            self.passed_if(
                "no_bot_started",
                starts.is_empty(),
                format!("{} start(s) asked", starts.len()),
                json!(starts),
            );
        } else {
            let (status, detail) = connectors_off(&starts);
            let claude: Vec<&Value> = starts.iter().filter(|s| s["kind"] == "claude").collect();
            self.check("claude_connectors_off", status, detail, json!(claude));
            let (status, detail) = memory_off(&starts);
            self.check("claude_memory_off", status, detail, json!(claude));
        }
        let asked = forge_asked.lock().unwrap().clone();
        let (status, detail) = forge_status(&asked);
        self.check("forge_fakes_only", status, detail, json!(asked));
        self.results.lock().unwrap().bots_started = starts;
        self.cleanup_note("herdr_session", json!(paths.herdr_session()));
        outcome
    }

    /// The trial, once Sonata runs.
    async fn inside(&self, engine: &Engine, paths: &AppPaths) -> Res<()> {
        engine.recover().await.map_err(why)?;
        match engine.runtime_health().await {
            Ok(health) => self.check(
                "herdr",
                Status::Passed,
                format!("herdr {} with protocol {}", health.version, health.protocol),
                json!(health),
            ),
            Err(e) => {
                self.check("herdr", Status::Failed, why(&e), Value::Null);
                return Err("Herdr did not answer".into());
            }
        }
        let fixture = self.layout.fixture();
        let input = ProjectInput {
            name: PROJECT_NAME.into(),
            default_directory: Some(fixture.display().to_string()),
            default_provider: Provider::Claude,
        };
        let detail = json!({"name": PROJECT_NAME, "folder": fixture, "provider": "claude"});
        let project = self.act(
            Who::Admin,
            None,
            "finish_project_setup",
            Plan::Planned,
            detail,
            engine.finish_project_setup(input).map_err(why),
        )?;
        let _ = self.project.set(project.id.clone());
        let ctx = Ctx {
            t: self,
            engine: engine.clone(),
            project: project.id,
            reader: Store::open(&paths.db_path()).map_err(why)?,
            db: paths.db_path(),
            recoveries: Mutex::new(BTreeMap::new()),
            answered: Mutex::new(BTreeMap::new()),
            tasks: Mutex::new(Vec::new()),
        };
        ctx.set_up().await?;
        match self.args.mode {
            Mode::Dry => ctx.dry().await,
            Mode::Live => ctx.live().await,
        }
    }

    /// After Sonata stopped: the practice repository, the processes and the port.
    fn closing_checks(&self, baseline: Option<&Baseline>) {
        match baseline.map(|before| (before, read_baseline(&self.layout.fixture()))) {
            Some((before, Ok(after))) => {
                let problems = compare_baseline(before, &after);
                let added: Vec<&String> = after.refs.keys().filter(|r| !before.refs.contains_key(*r)).collect();
                let detail = if problems.is_empty() {
                    format!("unchanged; {} ref(s) added", added.len())
                } else {
                    problems.join("; ")
                };
                self.passed_if(
                    "baseline",
                    problems.is_empty(),
                    detail,
                    json!({"before": before, "after": after, "added_refs": added}),
                );
            }
            Some((_, Err(e))) => self.check("baseline", Status::Failed, e, Value::Null),
            None => {}
        }
        let session = AppPaths::new(&self.layout.data, &self.layout.bots).herdr_session();
        let mut found = trial_processes(&self.layout, &session);
        if !found.trial.is_empty() {
            let stopped = found.stoppable(&self.layout, &session);
            for pid in &stopped {
                let _ = Command::new("kill").args(["-TERM", &pid.to_string()]).status();
            }
            self.say(format!("left after the runtime stopped: {:?}; sent TERM to {stopped:?}", found.trial));
            self.cleanup_note("terminated", json!(stopped));
            std::thread::sleep(Duration::from_secs(2));
            found = trial_processes(&self.layout, &session);
        }
        if !found.observers.is_empty() {
            self.say(format!("observers of the trial folder, left alone: {:?}", found.observers));
        }
        self.results.lock().unwrap().observers = found.observers.iter().map(|p| json!(p)).collect();
        self.passed_if(
            "no_process_left",
            found.trial.is_empty(),
            format!("{} trial process(es) left; {} observer(s) left alone", found.trial.len(), found.observers.len()),
            json!({"trial": found.trial, "observers": found.observers}),
        );
        let port = self.args.port;
        let listeners = port_listeners(port);
        let free = !listening(port) && listeners.is_empty();
        self.passed_if(
            "port_free_at_end",
            free,
            format!("port {port}: {listeners:?}"),
            json!({"port": port, "listeners": listeners}),
        );
    }

    /// Records `usage`: each bot step the scenarios saw, with its time and the tokens its CLI's own log counts in it,
    /// totals per scenario and for the trial, and a table at the end of the log. Of the logs, only the ids, times and
    /// usage are read.
    fn record_usage(&self, engine: &Engine, paths: &AppPaths) {
        let steps = match self.project.get() {
            Some(project) => self.usage_steps(engine, paths, project),
            None => Err("the project was not set up".into()),
        };
        let steps = match steps {
            Ok(steps) => steps,
            Err(e) => {
                self.say(format!("[usage] could not read the steps: {e}"));
                self.results.lock().unwrap().usage = json!(format!("not_observed: {e}"));
                let detail = format!("could not read the steps: {e}");
                return self.check("effort_as_set", Status::NotObserved, detail, Value::Null);
            }
        };
        let (status, detail, evidence) = effort_as_set(&steps);
        self.check("effort_as_set", status, detail, evidence);
        let rows: Vec<(&str, UsageTotal)> = self
            .args
            .scenarios
            .iter()
            .map(|s| (s.name(), usage_total(&steps.iter().filter(|u| u.scenario == s.name()).collect::<Vec<_>>())))
            .collect();
        // The trial's time is its scenarios' own, without the harness's waits between them.
        let total = UsageTotal {
            seconds: rows.iter().map(|(_, t)| t.seconds).sum(),
            ..usage_total(&steps.iter().collect::<Vec<_>>())
        };
        for line in usage_lines(&rows, &total) {
            self.say(format!("[usage] {line}"));
        }
        let scenarios: Vec<Value> = rows
            .iter()
            .map(|(name, t)| {
                let mut row = json!(t);
                row["scenario"] = json!(name);
                row
            })
            .collect();
        self.results.lock().unwrap().usage =
            json!({"read_at": now_stamp(), "steps": steps, "scenarios": scenarios, "total": total});
        self.save();
    }

    /// Each bot step of what the scenarios set bots to work on (`worked`): the visits of the bot steps of each task's
    /// run and its parts' runs, a task a bot works on with no workflow, and the chat with Master. Each with its time,
    /// from its start to its hand-in (or its end), and the tokens its chat's CLI logged in the step's window
    /// (`token_windows`).
    fn usage_steps(&self, engine: &Engine, paths: &AppPaths, project: &str) -> Res<Vec<StepUsage>> {
        let store = Store::open(&paths.db_path()).map_err(why)?.scoped(project);
        let scoped = engine.request_project(Some(project), &[]).map_err(why)?;
        let items = store.list_work_items().map_err(why)?;
        let log = std::fs::read_to_string(self.layout.root.join("engine.log")).unwrap_or_default();
        let worked = self.worked.lock().unwrap().clone();
        let mut found: Vec<Found> = Vec::new();
        for (scenario, work) in &worked {
            let scenario = scenario.name();
            match work {
                Worked::Task(root) => {
                    for item in items.iter().filter(|w| w.id == *root).chain(below(&items, root)) {
                        let Some(run_id) = &item.workflow_run_id else {
                            if let Some(session) = &item.primary_session_id {
                                found.push(Found {
                                    scenario,
                                    delivery: Some(root.clone()),
                                    task: Some(item.id.clone()),
                                    workflow: None,
                                    run: None,
                                    step: "task".into(),
                                    visit: 1,
                                    session: session.clone(),
                                    started_at: item.created_at.clone(),
                                    ended_at: item.finished_at.clone(),
                                });
                            }
                            continue;
                        };
                        let Some(run) = store.get_run(run_id).map_err(why)? else { continue };
                        for visit in store.run_visits(run_id).map_err(why)? {
                            let bot_step = run.def.steps.iter().any(|s| s.id == visit.step_id && s.kind.is_bot());
                            let Some(session) = visit.session_id.filter(|_| bot_step) else { continue };
                            found.push(Found {
                                scenario,
                                delivery: Some(root.clone()),
                                task: Some(item.id.clone()),
                                workflow: Some(run.name.clone()),
                                run: Some(run.id.clone()),
                                step: visit.step_id,
                                visit: visit.n,
                                session,
                                started_at: visit.started_at,
                                ended_at: visit.ended_at,
                            });
                        }
                    }
                }
                // Master hands nothing in: the chat lasts until Master's last message in it.
                Worked::Chat(session) => {
                    let Some(chat) = store.get_session(session).map_err(why)? else { continue };
                    let messages = store.messages_of_session(session).map_err(why)?;
                    let last = messages.into_iter().filter(|m| m.sender == chat.bot_id).map(|m| m.created_at).max();
                    found.push(Found {
                        scenario,
                        delivery: None,
                        task: None,
                        workflow: None,
                        run: None,
                        step: "chat".into(),
                        visit: 1,
                        session: session.clone(),
                        started_at: chat.created_at,
                        ended_at: last,
                    });
                }
            }
        }
        let starts: Vec<(&str, i64)> =
            found.iter().map(|f| (f.session.as_str(), millis(&f.started_at).unwrap_or_default())).collect();
        let windows = token_windows(&starts);
        let (claude, codex_sessions) = cli_log_dirs();
        let now = chrono::Utc::now().timestamp_millis();
        let earliest = found.iter().filter_map(|f| millis(&f.started_at)).min().unwrap_or(now);
        let mut rollouts: Option<Vec<Rollout>> = None;
        let mut answers: BTreeMap<String, Result<(Vec<Answer>, String), String>> = BTreeMap::new();
        let mut steps = Vec::new();
        for (f, until) in found.into_iter().zip(windows) {
            let Some(chat) = store.get_session(&f.session).map_err(why)? else { continue };
            let Some(bot) = store.get_bot(&chat.bot_id).map_err(why)? else { continue };
            let read = answers.entry(f.session.clone()).or_insert_with(|| {
                let codex: &[Rollout] = match bot.provider {
                    Provider::Codex => rollouts.get_or_insert_with(|| codex_rollouts(&codex_sessions, earliest, now)),
                    _ => &[],
                };
                let cwd = scoped.bot_folder(&bot.id).unwrap_or_else(|_| paths.bot_dir(&bot.handle));
                let logs = CliLogs { claude: &claude, codex_sessions: &codex_sessions, rollouts: codex };
                chat_answers(bot.provider, chat.provider_session_id.as_deref(), &cwd, &logs)
            });
            let start = millis(&f.started_at);
            let (turns, tokens, (model, effort), source) = match (&*read, start) {
                (Ok((all, source)), Some(start)) => {
                    let zero =
                        Tokens { cache_write: (bot.provider == Provider::Claude).then_some(0), ..Tokens::default() };
                    let (turns, tokens) = answers_between(all, start, until, zero);
                    (Some(turns), Some(tokens), ran_between(all, start, until), source.clone())
                }
                (Ok(_), None) => {
                    (None, None, (None, None), format!("unknown: the step's start {} is not a time", f.started_at))
                }
                (Err(e), _) => (None, None, (None, None), format!("unknown: {e}")),
            };
            let end = f.ended_at.as_deref().and_then(millis);
            let handed =
                start.and_then(|start| hand_ins(&log, &bot.handle, chat.number, start, end.map(|e| e + 1)).pop());
            let seconds = start.map(|start| (handed.or(end).unwrap_or(now) - start) as f64 / 1000.0);
            steps.push(StepUsage {
                scenario: f.scenario,
                delivery: f.delivery,
                task: f.task,
                workflow: f.workflow,
                run: f.run,
                step: f.step,
                visit: f.visit,
                bot: bot.handle,
                provider: bot.provider.as_str(),
                // What the CLI's log says ran; what the bot is set to when the log names nothing.
                model: model.or(bot.model),
                effort,
                effort_set: bot.effort,
                started_at: f.started_at,
                handed_in_at: handed.and_then(stamp_millis),
                ended_at: f.ended_at,
                seconds,
                turns,
                tokens,
                source,
            });
        }
        Ok(steps)
    }

    /// Records `problems`: every report bots filed in the trial, in any scenario, and lists them at the end of the log.
    /// They are findings to read, not checks: what a bot found broken around it, which may be the harness's doing.
    fn record_problems(&self, paths: &AppPaths) {
        let filed = match self.project.get() {
            Some(project) => self.problems_filed(paths, project),
            None => Err("the project was not set up".into()),
        };
        let filed = match filed {
            Ok(filed) => filed,
            Err(e) => {
                self.say(format!("[problems] could not read the reports: {e}"));
                self.results.lock().unwrap().problems = json!(format!("not_observed: {e}"));
                return self.save();
            }
        };
        for line in problem_lines(&filed) {
            self.say(format!("[problems] {line}"));
        }
        self.results.lock().unwrap().problems = json!(filed);
        self.save();
    }

    /// The reports Sonata keeps once it has stopped, the project's open ones and those the PM dismissed, the first
    /// reported first, each with the scenario whose work it came from (`scenario_of`) and its step's name.
    fn problems_filed(&self, paths: &AppPaths, project: &str) -> Res<Vec<FiledProblem>> {
        let store = Store::open(&paths.db_path()).map_err(why)?.scoped(project);
        let items = store.list_work_items().map_err(why)?;
        let worked = self.worked.lock().unwrap().clone();
        let mut reports: Vec<(ProblemReport, bool)> =
            store.problems(None).map_err(why)?.into_iter().map(|r| (r, false)).collect();
        for gone in self.dismissed.lock().unwrap().iter() {
            if !reports.iter().any(|(r, _)| r.id == gone.id) {
                reports.push((gone.clone(), true));
            }
        }
        reports.sort_by(|(a, _), (b, _)| (&a.first_at, &a.id).cmp(&(&b.first_at, &b.id)));
        let mut filed = Vec::new();
        for (report, dismissed) in reports {
            let run = match &report.run_id {
                Some(run) => store.get_run(run).map_err(why)?,
                None => None,
            };
            let step_name = run
                .zip(report.step_id.as_deref())
                .and_then(|(run, step)| run.def.steps.iter().find(|s| s.id == step).map(|s| s.name.clone()));
            filed.push(FiledProblem {
                scenario: scenario_of(&report, &items, &worked),
                id: report.id,
                bot: report.handle,
                task: report.work_item_id,
                run: report.run_id,
                step: report.step_id,
                step_name,
                text: report.text,
                count: report.count,
                first_at: report.first_at,
                last_at: report.last_at,
                dismissed,
            });
        }
        Ok(filed)
    }
}

/// The project's open problem reports as the Overview reads them (`useProblems.ts`): all of them, the last reported
/// first, and each delivery's own and its parts' (`of`, by the delivery's task: the reports that list its task in
/// `work_items`); with the step names of the deliveries' routes (`steps`, by route and step id), which name the step a
/// report came from.
fn problems_shown(engine: &Engine, view: &Value) -> Res<Value> {
    let all = engine.problems(None).map_err(why)?;
    let (mut of, mut steps) = (serde_json::Map::new(), serde_json::Map::new());
    if !all.is_empty() {
        let deliveries = view["deliveries"].as_array().cloned().unwrap_or_default();
        for d in &deliveries {
            let task = text(&d["task"]["id"]);
            let own: Vec<&str> = all.iter().filter(|p| p.work_items.contains(&task)).map(|p| p.id.as_str()).collect();
            of.insert(task, json!(own));
        }
        for flow in engine.list_workflows().map_err(why)? {
            if deliveries.iter().any(|d| d["route"] == flow.name.as_str()) {
                let names = flow.def.steps.iter().map(|s| (s.id.clone(), json!(s.name))).collect();
                steps.insert(flow.name, Value::Object(names));
            }
        }
    }
    Ok(json!({"all": all, "of": of, "steps": steps}))
}

async fn interrupted() -> &'static str {
    use tokio::signal::unix::{signal, SignalKind};
    async fn on(kind: SignalKind) {
        match signal(kind) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    }
    tokio::select! {
        _ = on(SignalKind::interrupt()) => "Ctrl-C",
        _ = on(SignalKind::terminate()) => "SIGTERM",
        _ = on(SignalKind::hangup()) => "SIGHUP",
    }
}

/// What the harness reads about a task while it waits.
struct Seen {
    item: WorkItem,
    run: Option<RunView>,
    /// Every task of the project, as the board lists them: the task's parts among them.
    items: Vec<WorkItem>,
}

/// What a look at a delivery's parts found.
enum PartsSeen {
    /// Nothing that waits for the PM.
    Going,
    /// The PM answered a part's pause or its bot's question; the delivery goes on.
    Answered,
    /// The scenario ends here: a part paused and the PM won't answer it, for the reason given; the task stays as it
    /// is (`Ended::GaveUp`).
    GaveUp(String),
    /// The scenario ends here: a part's bot waits for an answer the PM won't give, so the harness stopped the task
    /// (`Ended::Stopped`).
    Stopped,
}

enum Ended {
    Finished,
    /// At an expected pause.
    Paused(RunGlance),
    /// The harness stopped the task and the scenario ends, for the reason given: its time ran out, or its bot waits
    /// for an answer the PM won't give.
    Stopped(String),
    /// The scenario stops here, for the reason given; the task stays as it is.
    GaveUp(String),
}

/// Whether the delivery's turn on the project's branch should end once its scenario ended: Sonata ends the turn of a
/// task that finished, that the harness stopped or that ended cancelled (`end_turns`, project-branch.md §3.8), and
/// the next delivery starts. After a stop the turn may end a little later: a bot that was still starting is closed
/// first (20edeba), so `check_turn_ended` waits for it. A paused task keeps its turn.
fn turn_due(ended: &Ended, outcome: Option<&str>) -> bool {
    matches!(ended, Ended::Finished | Ended::Stopped(_)) || outcome == Some("cancelled")
}

/// A turn that still has the project's branch: holding it, or running from before the branch came.
fn on_turn(turn: &DeliveryTurn) -> bool {
    matches!(turn.state, TurnState::Holding | TurnState::Adopted)
}

/// The commits a delivery's `turn` added on the project's `branch`, as Git names the range: from the commit it
/// started from to the one where its turn ended, or to the branch's tip while it still holds the turn. None before
/// it took the turn.
fn turn_range(turn: &DeliveryTurn, branch: &str) -> Option<String> {
    let start = turn.start_sha.as_deref().filter(|sha| !sha.is_empty())?;
    match turn.end_sha.as_deref().filter(|sha| !sha.is_empty()) {
        Some(end) => Some(format!("{start}..{end}")),
        None if !branch.is_empty() => Some(format!("{start}..refs/heads/{branch}")),
        None => None,
    }
}

/// The first twelve characters of a commit, as the trial logs it.
fn short_sha(sha: &str) -> &str {
    &sha[..sha.len().min(12)]
}

/// `*_turn_ended`: how the delivery's `turn` ended once its task was over (project-branch.md §3.8). Handed on (`done`)
/// with its folder gone passes; so does a turn held for Keep or Discard after the task was stopped, which is how
/// Sonata keeps a stopped delivery's commits. A task that `succeeded` and still left its turn held had its branch
/// rewritten or moved by a bot; a turn still on the branch after the wait, or one whose branch could not be made,
/// fails. Not observed when the task never took a turn.
fn turn_end_status(turn: Option<&DeliveryTurn>, succeeded: bool, folder_gone: bool) -> (Status, String) {
    let Some(turn) = turn else {
        return (Status::NotObserved, "the task never took a turn on the project's branch".into());
    };
    let end = turn.end_sha.as_deref().map_or("no commit", short_sha);
    let commits = turn.commits.unwrap_or(0);
    let folder = if folder_gone { "its folder is gone" } else { "its folder is still there" };
    match turn.state {
        TurnState::Waiting => (Status::Failed, "it still waits for its turn".into()),
        TurnState::Holding | TurnState::Adopted => match &turn.error {
            Some(error) => (Status::Failed, format!("Sonata could not end its turn: {error}")),
            None => (Status::Failed, format!("it still holds the turn after {} s", TURN_END_WAIT.as_secs())),
        },
        TurnState::Failed => {
            (Status::Failed, format!("the branch could not be made: {}", turn.error.as_deref().unwrap_or("no error")))
        }
        TurnState::Held if succeeded => (
            Status::Failed,
            format!("held ({}) though the task succeeded", turn.hold.map_or("no reason", |h| h.as_str())),
        ),
        TurnState::Done | TurnState::Held => {
            let how = match turn.state {
                TurnState::Done => format!("handed on at {end} with {commits} commit(s)"),
                _ => format!(
                    "held ({}) at {end} with {commits} commit(s), for the PM to keep or discard",
                    turn.hold.map_or("no reason", |h| h.as_str())
                ),
            };
            let status = if folder_gone { Status::Passed } else { Status::Failed };
            (status, format!("{how}; {folder}"))
        }
        TurnState::Kept | TurnState::Discarded => {
            (Status::Passed, format!("{} by the PM at {end}; {folder}", turn.state.as_str()))
        }
    }
}

/// A question a bot of the task asked the PM with `sbot ask`, which no answer has closed yet.
#[derive(Debug, Clone)]
struct Asked {
    session: String,
    bot: String,
    handle: String,
    /// The question's message.
    message: String,
    /// Its words, on one line and cut short.
    question: String,
    /// The step the bot works on, or the task's title outside a workflow step.
    step: String,
}

/// What the PM does about a bot's question.
#[derive(Debug, PartialEq)]
enum Reply {
    Answer(String),
    /// The scenario stops, for the reason given.
    Stop(&'static str),
}

/// The PM answers a bot's question once per scenario, with the text --answer gives and only with
/// --allow-pm-recovery, while the scenario has recoveries left. Otherwise the scenario stops at once: the bot would
/// wait for the PM until the scenario's time ran out, as the Feature task did for 46 minutes in the first live trial.
fn reply(args: &Args, answered: bool, used: u32) -> Reply {
    match &args.answer {
        _ if !args.allow_pm_recovery => Reply::Stop("--allow-pm-recovery with --answer lets the harness answer it"),
        None => Reply::Stop("no --answer was given to answer it with"),
        Some(_) if answered => Reply::Stop("the harness answers one question per scenario"),
        Some(_) if used >= MAX_RECOVERIES => Reply::Stop("this scenario has no recoveries left"),
        Some(text) => Reply::Answer(text.clone()),
    }
}

/// A bot's words as the trial logs them: on one line, cut short as the Overview cuts a bot's question.
fn one_line(text: &str, max: usize) -> String {
    let line = sonata_core::envelope::flat(text).trim().to_string();
    if line.chars().count() <= max {
        return line;
    }
    line.chars().take(max - 1).chain(['…']).collect()
}

/// A bot's question as `results.json` lists it among the pauses: of kind `question`, with who asks, the question
/// and what the Overview said meanwhile (`shown`).
fn question_pause(scenario: Scenario, asked: &Asked, shown: Option<String>) -> Value {
    json!({
        "at": now_stamp(), "scenario": scenario.name(), "step": asked.step, "kind": "question", "who": asked.handle,
        "question": asked.question, "text": shown, "session": asked.session, "message": asked.message,
    })
}

/// Whether the setup check's item `name`, with its `result` and the status the bot's own check reported (`bot`), reads
/// as the practice repository plans: its tests run and one fails on purpose, which the QA bot reports `failed` and
/// Delivery setup shows as already failing, a notice (60e7dc0); and the browser works.
fn as_planned(name: &str, result: &str, bot: Option<&str>) -> bool {
    match name {
        "tests" => result == "already_failing" && bot == Some("failed"),
        "browser" => result == "passed",
        _ => false,
    }
}

/// What a step's message says about browser testing (`code_section`).
fn browser_word(body: &str) -> &'static str {
    if body.contains("\nBrowser verified for you") {
        "works"
    } else if body.contains("\nBrowser capability unknown.") {
        "unknown_browser"
    } else if body.contains("\nBrowser unavailable") {
        "did_not_work"
    } else {
        "none"
    }
}

/// What a step's request told its recipient about browser testing, as its handle and its `browser_word`, when the
/// recipient is a bot of the project (`handle`). A request to no bot is left out: an approval step's request goes to
/// the PM, and in the second live trial the Feature's two approvals failed `setup_browser_line` as a bot told nothing.
fn told_bot(handle: Option<String>, body: &str) -> Option<(String, &'static str)> {
    Some((handle?, browser_word(body)))
}

/// Whether the delivery steps' messages, `told` as each one's bot and its `browser_word`, said browser testing works
/// to the QA bot only. The setup check proves a browser for its own bot (abaa5be): once it has (`proven`), the QA bot
/// is told it works and every other bot that its capability is unknown, a line that names no bot since the second live
/// trial. Passed only when the QA bot was told and no other bot was.
fn browser_lines(told: &[(String, &str)], proven: bool) -> (Status, String) {
    let (qa, others): (Vec<_>, Vec<_>) = told.iter().partition(|(bot, _)| bot == QA);
    if let Some((bot, _)) = others.iter().find(|(_, line)| *line == "works") {
        return (Status::Failed, format!("@{bot} was told browser testing works"));
    }
    if proven {
        if let Some((bot, line)) = others.iter().find(|(_, line)| *line != "unknown_browser") {
            return (Status::Failed, format!("@{bot} was not told to try its own browser (its line: {line})"));
        }
        if let Some((_, line)) = qa.iter().find(|(_, line)| *line != "works") {
            return (Status::Failed, format!("@{QA} was not told browser testing works (its line: {line})"));
        }
    }
    match (qa.len(), proven) {
        (0, _) => (
            Status::NotObserved,
            format!("no step message went to @{QA}; none of the {} to other bots says it works", others.len()),
        ),
        (_, false) => (Status::NotObserved, "the setup check proved no browser; no bot was told it works".into()),
        (n, true) => (
            Status::Passed,
            format!(
                "@{QA} verified in {n} step message(s). {} messages tell other bots to try their own isolated browser",
                others.len()
            ),
        ),
    }
}

/// Where a step's or a part's bot owed its result: the session, from when and until when (milliseconds; none: still
/// open). A step's visit owes it from its start to its end, a part's task sessions from the part's start to its end.
#[derive(Debug, Clone, Serialize)]
struct Owed {
    session: String,
    from: i64,
    to: Option<i64>,
}

/// Whether no terminal dump reached the PM from a step's or a part's session (raw_none): of `messages`, a
/// `raw_fallback` to the user that a session sent while it `owed` a result. Such a turn posts the notice
/// `step_turn_no_result` instead (T17), the bot's terminal text folded under it; the live trial of 2026-12-06 saw "API
/// Error: Connection lost mid-response" reach the PM as a message of its own. The dumps found, by message, come last.
/// Not observed when no step or part session was seen.
fn raw_none(messages: &[Message], owed: &[Owed]) -> (Status, String, Vec<String>) {
    if owed.is_empty() {
        return (Status::NotObserved, "no step's or part's session was seen".into(), vec![]);
    }
    let owes = |m: &Message, at: i64| {
        owed.iter()
            .any(|o| m.sender_session.as_deref() == Some(&*o.session) && at >= o.from && o.to.is_none_or(|to| at <= to))
    };
    let dumps: Vec<String> = messages
        .iter()
        .filter(|m| m.kind == MessageKind::RawFallback && m.recipient == USER)
        .filter(|m| millis(&m.created_at).is_some_and(|at| owes(m, at)))
        .map(|m| m.id.clone())
        .collect();
    let sessions = owed.iter().map(|o| &o.session).collect::<BTreeSet<_>>().len();
    match dumps.len() {
        0 => (
            Status::Passed,
            format!("no terminal text reached the PM as a message from the {sessions} step and part session(s)"),
            dumps,
        ),
        n => (
            Status::Failed,
            format!("{n} terminal dump(s) reached the PM from a step's or a part's session: {}", dumps.join(", ")),
            dumps,
        ),
    }
}

/// Whether each `failed_before` check that an accepted receipt made, `used` as (receipt, check), stands on the setup
/// check's record `setup`, as Sonata's rule asks (`gates::failed_before`): the setup check's bot reported a check of
/// the same name `failed`, with the same command. Not observed when no bot used `failed_before`: a refused receipt
/// is never recorded, so the harness sees only the accepted ones.
fn failed_before_status(used: &[(String, Check)], setup: Option<&[Check]>) -> (Status, String) {
    if used.is_empty() {
        return (Status::NotObserved, "no accepted review or requirements receipt called a check failed before".into());
    }
    let command = |check: &Check| check.command.as_deref().unwrap_or_default().trim().to_string();
    for (receipt, check) in used {
        let name = check.name.trim();
        let seen = setup.and_then(|checks| checks.iter().rev().find(|c| c.name.trim().eq_ignore_ascii_case(name)));
        let same = |c: &&Check| {
            c.status == CheckStatus::Failed && command(c).split_whitespace().eq(command(check).split_whitespace())
        };
        if seen.filter(same).is_none() {
            let saw = match (setup, seen) {
                (None, _) => "nothing: the trial found no setup check for the current settings".to_string(),
                (Some(_), None) => format!("no `{name}` check"),
                (Some(_), Some(c)) => format!("`{name}` as {} with `{}`", word(&c.status), command(c)),
            };
            let detail = format!(
                "receipt {receipt} calls `{name}` (`{}`) failed before, but the setup check recorded {saw}",
                command(check)
            );
            return (Status::Failed, detail);
        }
    }
    let shown: Vec<String> = used.iter().map(|(r, c)| format!("`{}` (`{}`) in {r}", c.name, command(c))).collect();
    (Status::Passed, format!("accepted: {}; the setup check saw the same command fail", shown.join(", ")))
}

// ---------------------------------------------------------------------------------------------------------------
// The parts of a Large feature

/// A time the engine recorded, in milliseconds.
fn millis(at: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(at).ok().map(|t| t.timestamp_millis())
}

/// Seconds from `from` to `to`, both as the engine records times; none when either is missing.
fn seconds(from: Option<&str>, to: Option<&str>) -> Option<f64> {
    Some((millis(to?)? - millis(from?)?) as f64 / 1000.0)
}

/// The tasks below `root`, at any depth, in the board's order.
fn below<'a>(items: &'a [WorkItem], root: &str) -> Vec<&'a WorkItem> {
    let mut within = BTreeSet::from([root.to_string()]);
    loop {
        let before = within.len();
        for item in items {
            if item.parent_id.as_ref().is_some_and(|parent| within.contains(parent)) {
                within.insert(item.id.clone());
            }
        }
        if within.len() == before {
            break;
        }
    }
    items.iter().filter(|w| w.id != root && within.contains(&w.id)).collect()
}

/// A part of a delivery as the board lists it: a task below the delivery's task that a plan started.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct PartState {
    id: String,
    key: String,
    title: String,
    /// The plan's state for it: waiting, running, awaiting_review, succeeded, failed, blocked or cancelled.
    state: String,
    /// The board's: pending, working, needs_you or finished.
    board: String,
    waiting_turn: bool,
    run: Option<String>,
    orchestration: String,
}

/// The parts below the delivery's task `root`, with the state the plan and the board give each.
fn parts_of(items: &[WorkItem], root: &str) -> Vec<PartState> {
    below(items, root)
        .into_iter()
        .filter_map(|w| {
            let task = w.execution.as_ref()?;
            Some(PartState {
                id: w.id.clone(),
                key: task.spec.key.clone(),
                title: w.title.clone(),
                state: word(&task.state),
                board: w.state.clone(),
                waiting_turn: w.waiting_turn,
                run: w.workflow_run_id.clone(),
                orchestration: w.orchestration_id.clone()?,
            })
        })
        .collect()
}

/// The parts on one line, for the log: each part's key and what it does.
fn parts_line(parts: &[PartState]) -> String {
    let what = |p: &PartState| if p.waiting_turn { "waits for its turn".to_string() } else { p.state.clone() };
    parts.iter().map(|p| format!("{} {}", p.key, what(p))).collect::<Vec<_>>().join(", ")
}

/// What the harness saw of a delivery's parts, one look per poll.
#[derive(Debug, Default)]
struct PartWatch {
    first: Option<Instant>,
    /// Each look once the delivery had parts: seconds since the first such look, parts running, parts waiting for
    /// their turn.
    polls: Vec<(f64, usize, usize)>,
    /// The parts each time they changed, with when.
    changes: Vec<Value>,
    /// How many looks saw a ready part wait for its turn while another part ran, and the first of them.
    turn_looks: usize,
    first_turn: Option<Value>,
}

impl PartWatch {
    /// Records a look at the parts at `at`; returns whether they changed since the last look.
    fn look(&mut self, parts: &[PartState], at: Instant, stamp: &str) -> bool {
        if parts.is_empty() {
            return false;
        }
        let first = *self.first.get_or_insert(at);
        let secs = at.duration_since(first).as_secs_f64();
        let keys = |keep: fn(&PartState) -> bool| -> Vec<String> {
            parts.iter().filter(|p| keep(p)).map(|p| p.key.clone()).collect()
        };
        let running = keys(|p| p.state == "running");
        let waiting = keys(|p| p.waiting_turn);
        self.polls.push((secs, running.len(), waiting.len()));
        if !running.is_empty() && !waiting.is_empty() {
            self.turn_looks += 1;
            if self.first_turn.is_none() {
                self.first_turn = Some(json!({"at": stamp, "running": running, "waiting_turn": waiting}));
            }
        }
        let now: Vec<Value> = parts
            .iter()
            .map(|p| json!({"key": p.key, "state": p.state, "board": p.board, "waiting_turn": p.waiting_turn}))
            .collect();
        let changed = self.changes.last().is_none_or(|last| last["parts"] != json!(now));
        if changed {
            self.changes.push(json!({"at": stamp, "secs": secs, "parts": now}));
        }
        changed
    }

    /// The polls as (seconds, parts running).
    fn running(&self) -> Vec<(f64, usize)> {
        self.polls.iter().map(|&(secs, running, _)| (secs, running)).collect()
    }
}

/// From the polls' (seconds since the first, parts running): the most parts seen running at once, how many polls saw
/// more than one, and the longest stretch that did, from its first poll to the next poll that saw at most one (or to
/// the last poll). Polls come every few seconds, so a shorter overlap between two polls is not seen here.
fn overlap(polls: &[(f64, usize)]) -> (usize, usize, f64) {
    let most = polls.iter().map(|p| p.1).max().unwrap_or(0);
    let seen = polls.iter().filter(|p| p.1 > 1).count();
    let (mut longest, mut began) = (0.0_f64, None);
    for &(secs, running) in polls {
        match (running > 1, began) {
            (true, None) => began = Some(secs),
            (false, Some(start)) => {
                longest = longest.max(secs - start);
                began = None;
            }
            _ => {}
        }
    }
    if let (Some(start), Some(&(last, _))) = (began, polls.last()) {
        longest = longest.max(last - start);
    }
    (most, seen, longest)
}

/// The longest time two of the `runs`, each (part, start, end) in milliseconds as the engine recorded them, were on
/// at once, and which two; a run still on lasts until `now`.
fn longest_shared(runs: &[(String, i64, Option<i64>)], now: i64) -> (i64, Option<(String, String)>) {
    let mut found = (0, None);
    for (i, (a, a_start, a_end)) in runs.iter().enumerate() {
        for (b, b_start, b_end) in &runs[i + 1..] {
            let shared = a_end.unwrap_or(now).min(b_end.unwrap_or(now)) - a_start.max(b_start);
            if shared > found.0 {
                found = (shared, Some((a.clone(), b.clone())));
            }
        }
    }
    found
}

/// The visit that started a plan: of the run's `visits` in the plan's chat `session`, the one that was open when the
/// plan was `made`. One writer chat serves every visit of its role in a run (the spec's and the plan's), so the first
/// visit in that chat is not the planner's.
fn planning_visit<'a>(visits: &'a [Visit], session: &str, made: &str) -> Option<&'a Visit> {
    let made = millis(made)?;
    visits.iter().rev().find(|v| {
        v.session_id.as_deref() == Some(session)
            && millis(&v.started_at).is_some_and(|start| start <= made)
            && v.ended_at.as_deref().is_none_or(|end| millis(end).is_some_and(|end| made <= end))
    })
}

/// When the bot `bot` handed in a result from its chat number `session`, in milliseconds, as the engine's log lines
/// "a bot handed in a result" say: those at `from` or later and before `to` (none: no end).
fn hand_ins(log: &str, bot: &str, session: i64, from: i64, to: Option<i64>) -> Vec<i64> {
    let (bot, session) = (format!("bot={bot}"), format!("session={session}"));
    log.lines()
        .filter(|line| line.contains(" a bot handed in a result "))
        .filter(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            fields.contains(&bot.as_str()) && fields.contains(&session.as_str())
        })
        .filter_map(|line| millis(line.split_whitespace().next()?))
        .filter(|at| *at >= from && to.is_none_or(|to| *at < to))
        .collect()
}

/// Each requested revision starts a new submission window. A stopped part can also
/// invalidate the final submitted draft, requiring one more hand-in.
fn valid_plan_submissions(handed: &[i64], changes: &[i64], stopped: bool) -> bool {
    let drafts = changes.len() + 1;
    (handed.len() == drafts || (stopped && handed.len() == drafts + 1))
        && changes.iter().enumerate().all(|(i, &at)| handed[i] <= at && at <= handed[i + 1])
}

/// The parts the planner's bot was told of though Sonata accepted them: of the planner chat's `reports`, each the part
/// a report is about and whether it reached the bot, those about a part in `accepted`.
fn woken_by_accepted(reports: &[(Option<String>, bool)], accepted: &BTreeSet<String>) -> Vec<String> {
    reports
        .iter()
        .filter(|(_, typed)| *typed)
        .filter_map(|(part, _)| part.clone().filter(|part| accepted.contains(part)))
        .collect()
}

/// What the planner's chat `session` wrote to the PM from `after` (milliseconds) and before `to` (none: no end): its
/// own text messages to the user, which are neither a step's request or result nor a notice of Sonata's.
fn told_pm<'a>(messages: &'a [Message], session: &str, after: i64, to: Option<i64>) -> Vec<&'a Message> {
    messages
        .iter()
        .filter(|m| m.sender_session.as_deref() == Some(session) && m.recipient == USER)
        .filter(|m| m.kind == MessageKind::Text && m.system_code.is_none() && m.workflow_mark.is_none())
        .filter(|m| millis(&m.created_at).is_some_and(|at| at >= after && to.is_none_or(|to| at < to)))
        .collect()
}

/// The base a step's request gives in its Code section: what "(from `…`)" names on the line about the copy.
fn told_base(request: &str) -> Option<&str> {
    let line = request.lines().find(|line| line.starts_with("Work in the copy of the code at "))?;
    let from = &line[line.rfind("(from `")? + "(from `".len()..];
    Some(&from[..from.find('`')?])
}

/// The commit a delivery on the project's branch started from, as its request's Code section tells it: "This
/// delivery started from commit `…`".
fn told_start(request: &str) -> Option<&str> {
    const SAID: &str = "This delivery started from commit `";
    let from = &request[request.find(SAID)? + SAID.len()..];
    Some(&from[..from.find('`')?])
}

/// `tq_review_base`: each review of the delivery that started at `start` read from it, as its request's Code section
/// tells it (`requests`, each the review visit and its request): "(from `start`)" on the line about the code, and
/// "This delivery started from commit `start`". Not observed when no review got a request.
fn review_base_status(requests: &[(u32, String)], start: Option<&str>) -> (Status, String) {
    let Some(start) = start else {
        return (Status::NotObserved, "the delivery recorded no commit it started from".into());
    };
    if requests.is_empty() {
        return (Status::NotObserved, "no review got a request".into());
    }
    let wrong: Vec<String> = requests
        .iter()
        .filter(|(_, body)| told_base(body) != Some(start) || told_start(body) != Some(start))
        .map(|(n, body)| {
            format!(
                "review {n} was told it reads from {} and started from {}",
                told_base(body).unwrap_or("nothing"),
                told_start(body).unwrap_or("nothing")
            )
        })
        .collect();
    if wrong.is_empty() {
        (Status::Passed, format!("{} review(s), each told it started from {}", requests.len(), short_sha(start)))
    } else {
        (Status::Failed, format!("{}, not {}", wrong.join("; "), short_sha(start)))
    }
}

/// `tq_start`, `hd_next_start`, `hk_next_start` and `nb_next_branch`'s start: the `next` delivery took its turn at
/// `expected`, which `what` names. Not observed when it never took its turn or nothing is expected.
fn start_status(next: Option<&DeliveryTurn>, expected: Option<&str>, what: &str) -> (Status, String) {
    let Some(start) = next.and_then(|turn| turn.start_sha.as_deref()) else {
        return (Status::NotObserved, "the next delivery never took its turn".into());
    };
    match expected {
        None => (Status::NotObserved, format!("the trial has no commit for {what}")),
        Some(expected) if expected == start => (Status::Passed, format!("started at {}, {what}", short_sha(start))),
        Some(expected) => {
            (Status::Failed, format!("started at {}, not at {} ({what})", short_sha(start), short_sha(expected)))
        }
    }
}

/// `tq_waits`, `hd_waits` and `hk_waits`: the delivery waits for its turn (`turn`, and the board's `waiting_turn`),
/// and its card's headline (`now`, as the app words it in `shown`) says it waits for the delivery `holder`, titled
/// `title`, for the reason `waits_for`.
fn waits_status(
    turn: Option<&DeliveryTurn>,
    waiting_turn: bool,
    now: &Value,
    shown: &str,
    (holder, title, waits_for): (&str, &str, &str),
) -> (Status, String) {
    let mut problems = Vec::new();
    if turn.is_none_or(|turn| turn.state != TurnState::Waiting) {
        problems.push(format!("its turn is {}", turn.map_or("missing", |turn| turn.state.as_str())));
    }
    if !waiting_turn {
        problems.push("the board doesn't say it waits for its turn".to_string());
    }
    if now["kind"] != "waits_turn" {
        problems.push(format!("its card says {}", text(&now["kind"])));
    } else if now["holder"]["id"] != holder || now["waits_for"] != waits_for {
        problems.push(format!(
            "its card waits for {} ({}), not {title} ({waits_for})",
            text(&now["holder"]["title"]),
            text(&now["waits_for"])
        ));
    }
    if !shown.contains(title) {
        problems.push(format!("\"{shown}\" doesn't name {title}"));
    }
    match problems.is_empty() {
        true => (Status::Passed, format!("the Overview says \"{shown}\"")),
        false => (Status::Failed, problems.join("; ")),
    }
}

/// `hd_held` and `hk_held`: a delivery cancelled after its writer committed ends its turn `held` (unfinished), the
/// Overview lists its task in Needs you (`needs_you`), and its card shows the Keep or Discard line (`code`).
fn held_status(turn: Option<&DeliveryTurn>, needs_you: bool, code: Option<&str>, w: &Words) -> (Status, String) {
    let Some(turn) = turn else { return (Status::NotObserved, "the delivery never took a turn".into()) };
    let mut problems = Vec::new();
    if turn.state != TurnState::Held {
        problems.push(format!("its turn is {}, not held", turn.state.as_str()));
    }
    if !needs_you {
        problems.push("the Overview doesn't list it in Needs you".to_string());
    }
    let held = w.t("overview.held", &[]);
    if !code.is_some_and(|code| code.contains(&held)) {
        problems.push(format!("its card says {code:?}, not the Keep or Discard line"));
    }
    match problems.is_empty() {
        true => (
            Status::Passed,
            format!(
                "held ({}) at {} with {} commit(s); in Needs you, with Keep and Discard",
                turn.hold.map_or("no reason", |h| h.as_str()),
                turn.end_sha.as_deref().map_or("no commit", short_sha),
                turn.commits.unwrap_or(0)
            ),
        ),
        false => (Status::Failed, problems.join("; ")),
    }
}

/// `hd_discarded`: the held `turn` is discarded, the branch's `tip` is back at the turn's start, and `saved`, what
/// `refs/sonata/discarded/<task>` points at, is the commit where the turn ended.
fn discarded_status(turn: Option<&DeliveryTurn>, tip: Option<&str>, saved: Option<&str>) -> (Status, String) {
    let Some(turn) = turn else { return (Status::NotObserved, "the delivery never took a turn".into()) };
    let (start, end) = (turn.start_sha.as_deref(), turn.end_sha.as_deref());
    let mut problems = Vec::new();
    if turn.state != TurnState::Discarded {
        problems.push(format!("its turn is {}, not discarded", turn.state.as_str()));
    }
    if tip.is_none() || tip != start {
        problems.push(format!(
            "the branch is at {}, not at the start {}",
            tip.unwrap_or("nothing"),
            start.unwrap_or("?")
        ));
    }
    if saved.is_none() || saved != end {
        problems.push(format!(
            "the discarded ref is at {}, not at the end {}",
            saved.unwrap_or("nothing"),
            end.unwrap_or("?")
        ));
    }
    match problems.is_empty() {
        true => (
            Status::Passed,
            format!(
                "the branch is back at {}; {} keeps {}",
                start.map_or("?", short_sha),
                turn.discarded_ref.as_deref().unwrap_or("the discarded ref"),
                end.map_or("?", short_sha)
            ),
        ),
        false => (Status::Failed, problems.join("; ")),
    }
}

/// `hk_kept`: the held `turn` is kept, the branch's `tip` is still where the turn ended, and the card says the PM kept
/// its changes (`code`).
fn kept_turn_status(turn: Option<&DeliveryTurn>, tip: Option<&str>, code: Option<&str>, w: &Words) -> (Status, String) {
    let Some(turn) = turn else { return (Status::NotObserved, "the delivery never took a turn".into()) };
    let end = turn.end_sha.as_deref();
    let mut problems = Vec::new();
    if turn.state != TurnState::Kept {
        problems.push(format!("its turn is {}, not kept", turn.state.as_str()));
    }
    if tip.is_none() || tip != end {
        problems.push(format!("the branch is at {}, not at the end {}", tip.unwrap_or("nothing"), end.unwrap_or("?")));
    }
    let kept = w.t("overview.kept", &[]);
    if !code.is_some_and(|code| code.contains(&kept)) {
        problems.push(format!("its card says {code:?}, not \"{kept}\""));
    }
    match problems.is_empty() {
        true => (Status::Passed, format!("kept at {}; the card says \"{kept}\"", end.map_or("?", short_sha))),
        false => (Status::Failed, problems.join("; ")),
    }
}

/// What an engine call's refusal is, as the app gets it: its code and params, or the engine's words for an error
/// that is no refusal.
fn refusal(error: &CoreError) -> Value {
    match error {
        CoreError::Refused(rule) => json!({"code": rule.code(), "params": rule.params()}),
        other => json!({"code": null, "error": why(other)}),
    }
}

/// `nb_refused_busy` and `nb_refused_held`: Start a new branch was refused with `code`, and the app's words for it
/// name the delivery titled `title`.
fn refused_status(answer: &Result<(), Value>, code: &str, title: &str, w: &Words) -> (Status, String) {
    match answer {
        Ok(()) => (Status::Failed, format!("accepted, though it should be refused with {code}")),
        Err(error) if error["code"] == code => {
            let said = error_text(error, w);
            match said.contains(title) {
                true => (Status::Passed, format!("refused: \"{said}\"")),
                false => (Status::Failed, format!("refused with {code}, but \"{said}\" doesn't name {title}")),
            }
        }
        Err(error) => (Status::Failed, format!("refused with {}, not {code}: {error}", text(&error["code"]))),
    }
}

/// `nb_earlier` and `pub_earlier`: the Overview's earlier branches (`earlier`, as the app gets them) list the
/// branch `id` with the finished deliveries it holds, `finished`, and its pull request's address `url` when it has one.
/// A branch with neither needn't be listed, so one that isn't is not observed.
fn earlier_status(earlier: &[Value], id: &str, url: Option<&str>, finished: u64) -> (Status, String) {
    let listed = earlier.iter().find(|e| e["id"] == id);
    let has = url.map_or_else(|| "no pull request".to_string(), |url| url.to_string());
    match listed {
        Some(e) if e["deliveries"].as_u64() != Some(finished) => {
            (Status::Failed, format!("listed with {} finished deliveries, not {finished}", text(&e["deliveries"])))
        }
        Some(e) if e["publication"]["url"].as_str() != url => (
            Status::Failed,
            format!("listed with {}, not {has}", e["publication"]["url"].as_str().unwrap_or("no pull request")),
        ),
        Some(e) => (
            Status::Passed,
            format!(
                "listed under earlier branches as {} with {finished} finished deliveries and {has}",
                text(&e["branch"])
            ),
        ),
        None if finished == 0 && url.is_none() => {
            (Status::NotObserved, "not listed: it holds no finished delivery and has no pull request".into())
        }
        None => (
            Status::Failed,
            format!("not listed under earlier branches, though it holds {finished} finished deliveries and {has}"),
        ),
    }
}

/// How many finished deliveries the project's branch `branch` holds, as the Overview counts them: its turns that
/// ended done or kept with commits.
fn finished_on(turns: &[DeliveryTurn], branch: &str) -> u64 {
    let added = |t: &&DeliveryTurn| {
        t.branch_id.as_deref() == Some(branch)
            && matches!(t.state, TurnState::Done | TurnState::Kept)
            && t.commits.is_some_and(|commits| commits > 0)
    };
    turns.iter().filter(added).count() as u64
}

/// The name Sonata gives the project's next branch: `stem`, else the first of `stem-2`, `stem-3`… that no branch of
/// the project had (`used`).
fn next_branch_name(stem: &str, used: &BTreeSet<String>) -> String {
    (1..)
        .map(|n| if n == 1 { stem.to_string() } else { format!("{stem}-{n}") })
        .find(|name| !used.contains(name))
        .unwrap_or_default()
}

/// `nb_next_branch`: after Start a new branch, the next delivery took its turn (`on`) on a new ready branch, not the
/// `old` one, named as Sonata names the next (`next_branch_name` of `PROJECT_BRANCH`, past the names the project had,
/// `used`), which started from main's tip (`main`), and so did the delivery.
fn next_branch_status(
    on: Option<&OnBranch>,
    old: &ProjectBranch,
    used: &BTreeSet<String>,
    main: Option<&str>,
) -> (Status, String) {
    let Some(on) = on else { return (Status::Failed, "the next delivery never took its turn".into()) };
    let Some(branch) = &on.branch else { return (Status::Failed, "the next delivery's turn names no branch".into()) };
    let expected = next_branch_name(PROJECT_BRANCH, used);
    let mut problems = Vec::new();
    if branch.id == old.id {
        problems.push(format!("it took its turn on the old branch {}", old.branch));
    }
    if branch.branch != expected {
        problems.push(format!("it is on {}, not {expected}", branch.branch));
    }
    if branch.status != BranchStatus::Ready {
        problems.push(format!("the branch is {}", branch.status.as_str()));
    }
    match main {
        None => problems.push(format!("{BASE} has no tip")),
        Some(main) => {
            if branch.base_sha != main {
                problems.push(format!(
                    "the branch started from {}, not {BASE}'s tip {}",
                    short_sha(&branch.base_sha),
                    short_sha(main)
                ));
            }
            if on.turn.start_sha.as_deref() != Some(main) {
                let start = on.turn.start_sha.as_deref().map_or("nothing", short_sha);
                problems.push(format!("the delivery started from {start}, not {BASE}'s tip {}", short_sha(main)));
            }
        }
    }
    if problems.is_empty() {
        let main = main.map_or("?", short_sha);
        (Status::Passed, format!("{} from {BASE}'s tip {main}, and the delivery started there", branch.branch))
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// `nb_old_kept`: the branch the project left (`branch`, Sonata's record of it) is put away, or being put away, and
/// still has its commits: its tip now (`now`) is where it was as the PM started a new one (`before`).
fn old_kept_status(branch: Option<&ProjectBranch>, before: Option<&str>, now: Option<&str>) -> (Status, String) {
    let Some(branch) = branch else { return (Status::Failed, "Sonata has no record of the old branch".into()) };
    let Some(before) = before else {
        return (Status::NotObserved, format!("{} had no tip as the PM started a new branch", branch.branch));
    };
    let mut problems = Vec::new();
    if !matches!(branch.status, BranchStatus::Retiring | BranchStatus::Retired) {
        problems.push(format!("{} is {}, not put away", branch.branch, branch.status.as_str()));
    }
    match now {
        None => problems.push(format!("{} is gone", branch.branch)),
        Some(now) if now != before => {
            problems.push(format!("{} moved from {} to {}", branch.branch, short_sha(before), short_sha(now)))
        }
        Some(_) => {}
    }
    if problems.is_empty() {
        (Status::Passed, format!("{} is {}, still at {}", branch.branch, branch.status.as_str(), short_sha(before)))
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// Where a part started and where its reviews read from, for lf_part_base.
#[derive(Debug, Clone, Serialize)]
struct PartBase {
    key: String,
    /// The commit the engine recorded as the part started.
    started_from: Option<String>,
    /// Each review visit and the base its Code section gave.
    reviews: Vec<(u32, Option<String>)>,
    /// The parent of the part's first commit on the delivery's branch, when it made one.
    first_parent: Option<String>,
}

/// What is wrong with where the parts' reviews read from: a reviewed part with no starting commit, a review whose Code
/// section gives another base, and a first commit that is not on top of the commit its part started from.
fn base_problems(parts: &[PartBase]) -> Vec<String> {
    let mut problems = Vec::new();
    for part in parts {
        let Some(start) = &part.started_from else {
            if !part.reviews.is_empty() {
                problems.push(format!("part {} recorded no commit it started from", part.key));
            }
            continue;
        };
        for (n, base) in &part.reviews {
            if base.as_ref() != Some(start) {
                let base = base.as_deref().unwrap_or("no commit");
                problems.push(format!(
                    "part {}'s review {n} read from {base}, not from {start} where the part started",
                    part.key
                ));
            }
        }
        if let Some(parent) = part.first_parent.as_ref().filter(|parent| *parent != start) {
            problems.push(format!(
                "part {}'s first commit is on top of {parent}, not of {start} where the part started",
                part.key
            ));
        }
    }
    problems
}

/// Which part made each commit, by its time: a commit belongs to the part whose run was on when it was made
/// (`windows` as (part, start, end) in milliseconds; a commit's time has whole seconds, so a second's slack either
/// side). The rest were made outside every part's run, such as the spec's.
fn attribute(
    commits: &[(String, i64)],
    windows: &[(String, i64, i64)],
) -> (BTreeMap<String, Vec<String>>, Vec<String>) {
    let mut found: BTreeMap<String, Vec<String>> = windows.iter().map(|(part, ..)| (part.clone(), vec![])).collect();
    let mut outside = Vec::new();
    for (sha, secs) in commits {
        let at = secs * 1000;
        match windows.iter().find(|(_, start, end)| at >= start - 1000 && at <= end + 1000) {
            Some((part, ..)) => found.entry(part.clone()).or_default().push(sha.clone()),
            None => outside.push(sha.clone()),
        }
    }
    (found, outside)
}

/// How a part was accepted.
#[derive(Debug, PartialEq)]
enum Acceptance {
    NotAccepted,
    AfterPass,
    /// Accepted though its review had not passed, for the reason given.
    Wrong(String),
}

/// Whether a part with `outcome`, accepted (finished) at `accepted`, was accepted only after its review passed:
/// `review` is its last review's verdict and when that review ended, in milliseconds.
fn acceptance(outcome: Option<&str>, review: Option<(&str, Option<i64>)>, accepted: Option<i64>) -> Acceptance {
    if outcome != Some("succeeded") {
        return Acceptance::NotAccepted;
    }
    match review {
        None => Acceptance::Wrong("accepted with no review verdict".into()),
        Some((verdict, _)) if verdict != "passed" => Acceptance::Wrong(format!("accepted after a {verdict} review")),
        Some((_, None)) => Acceptance::Wrong("accepted while its review was still open".into()),
        Some((_, Some(ended))) if accepted.is_some_and(|at| at < ended) => {
            Acceptance::Wrong("accepted before its review ended".into())
        }
        Some(_) => Acceptance::AfterPass,
    }
}

/// A part as the writer planned it, and the board task it became.
#[derive(Debug, Clone, Serialize)]
struct PlannedPart {
    key: String,
    title: String,
    depends_on: Vec<String>,
    route: String,
    files: Vec<String>,
    acceptance_criteria: Vec<String>,
    instructions: String,
    task: Option<String>,
    parent: Option<String>,
}

/// What is wrong with a plan of the delivery `root` for this trial: fewer than two parts, a part that is no task under
/// the delivery's task or doesn't run Dev: Quick fix, or an order that names no part of the plan.
fn plan_problems(parts: &[PlannedPart], root: &str) -> Vec<String> {
    let mut problems = Vec::new();
    if parts.len() < 2 {
        problems.push(format!("the plan has {} part(s), not two or more", parts.len()));
    }
    let keys: BTreeSet<&str> = parts.iter().map(|p| p.key.as_str()).collect();
    for part in parts {
        match (&part.task, part.parent.as_deref()) {
            (None, _) => problems.push(format!("part {} is no task on the board", part.key)),
            (Some(_), parent) if parent != Some(root) => {
                problems.push(format!("part {} is not under the delivery's task", part.key))
            }
            _ => {}
        }
        if part.route != QUICK_FIX {
            problems.push(format!("part {} runs {}, not {QUICK_FIX}", part.key, part.route));
        }
        for key in part.depends_on.iter().filter(|key| !keys.contains(key.as_str())) {
            problems.push(format!("part {} waits for {key}, which the plan lacks", part.key));
        }
    }
    problems
}

/// Whether `text` names the requirement `id` (such as R1, or csv-export:R1) as a word of its own: R1 is not R10.
fn names_requirement(text: &str, id: &str) -> bool {
    !id.is_empty()
        && text.match_indices(id).any(|(at, _)| {
            let before = text[..at].chars().next_back();
            let after = text[at + id.len()..].chars().next();
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
}

/// The approved requirements `ids` that no part names in its acceptance criteria, where the plan step says a part
/// names the requirements it builds. Instructions also name the ones a part must leave alone ("no R2 test").
fn unplanned(ids: &[String], parts: &[PlannedPart]) -> Vec<String> {
    ids.iter()
        .filter(|id| !parts.iter().any(|p| p.acceptance_criteria.iter().any(|c| names_requirement(c, id))))
        .cloned()
        .collect()
}

/// Whether `depends_on` orders every two parts of the plan, one after the other: then no part is ready while another
/// runs, so none ever waits for its turn.
fn in_one_line(parts: &[PlannedPart]) -> bool {
    let after = |key: &str| {
        let mut found: BTreeSet<String> = BTreeSet::new();
        let mut next = vec![key.to_string()];
        while let Some(at) = next.pop() {
            for dep in parts.iter().filter(|p| p.key == at).flat_map(|p| &p.depends_on) {
                if found.insert(dep.clone()) {
                    next.push(dep.clone());
                }
            }
        }
        found
    };
    parts
        .iter()
        .enumerate()
        .all(|(i, a)| parts[i + 1..].iter().all(|b| after(&a.key).contains(&b.key) || after(&b.key).contains(&a.key)))
}

/// A delivery's turn on the project's branch, and that branch, as Sonata recorded them.
#[derive(Debug, Clone, Serialize)]
struct OnBranch {
    turn: DeliveryTurn,
    branch: Option<ProjectBranch>,
}

impl OnBranch {
    /// The branch's name; empty until Sonata chose it.
    fn name(&self) -> &str {
        self.branch.as_ref().map_or("", |b| b.branch.as_str())
    }

    /// The commits the turn added, as Git names the range (`turn_range`).
    fn range(&self) -> Option<String> {
        turn_range(&self.turn, self.name())
    }

    /// Where the turn's commits end: the commit its turn ended at, or the branch while it still has the turn.
    fn tip(&self) -> Option<String> {
        let branch = (!self.name().is_empty()).then(|| format!("refs/heads/{}", self.name()));
        self.turn.end_sha.clone().or(branch)
    }
}

struct Ctx<'t> {
    t: &'t Trial,
    engine: Engine,
    project: String,
    /// A second connection to the trial's database, for reading what no engine method shows.
    reader: Store,
    db: PathBuf,
    recoveries: Mutex<BTreeMap<Scenario, u32>>,
    /// The question each scenario's PM answered, by its message.
    answered: Mutex<BTreeMap<Scenario, String>>,
    /// The tasks the scenarios created, in order.
    tasks: Mutex<Vec<String>>,
}

impl Ctx<'_> {
    /// The engine for this project, as each app command asks for it (`request_project`).
    fn scoped(&self, targets: &[(&str, &str)]) -> Res<Engine> {
        self.engine.request_project(Some(&self.project), targets).map_err(why)
    }

    fn store(&self) -> Store {
        self.reader.scoped(&self.project)
    }

    fn pm<T>(&self, scenario: Scenario, action: &str, plan: Plan, detail: Value, result: Res<T>) -> Res<T> {
        self.t.act(Who::Pm, Some(scenario), action, plan, detail, result)
    }

    async fn snapshot(&self, label: &str) {
        self.t.snapshot(&self.engine, label).await;
    }

    // -- Setting up, as the admin does once

    async fn set_up(&self) -> Res<()> {
        let engine = self.scoped(&[])?;
        let fixture = self.t.layout.fixture();
        let master = engine.master_bot().map_err(why)?;
        let project = engine.current_project().map_err(why)?;
        let ok = project.default_directory.as_deref() == Some(&*fixture.display().to_string())
            && master.as_ref().is_some_and(|m| m.provider == Provider::Claude && m.model.is_none());
        self.t.passed_if(
            "project",
            ok,
            format!(
                "project {} in {}, Master on {}",
                project.id,
                project.default_directory.as_deref().unwrap_or("no folder"),
                master.as_ref().map_or("nothing".into(), |m| word(&m.provider))
            ),
            json!({
                "project": project.id, "folder": project.default_directory,
                "master": master.as_ref().map(|m| json!({"handle": m.handle, "provider": m.provider,
                                                         "model": m.model})),
            }),
        );

        let bundle = std::fs::canonicalize(BUNDLE).map_err(|e| format!("{BUNDLE}: {e}"))?;
        let providers: ImportProviders =
            [(WRITER, Provider::Codex), (REVIEWER, Provider::Claude), (QA, Provider::Claude)]
                .into_iter()
                .map(|(handle, provider)| (handle.to_string(), ImportProvider { provider, model: None }))
                .collect();
        let chosen = json!({"bundle": bundle, "providers": providers});
        let preview = engine.preview_config_import_with_providers(&bundle, &providers).map_err(why);
        let preview = self.t.act(Who::Admin, None, "preview_config_import", Plan::Planned, chosen.clone(), preview)?;
        let imported =
            engine.import_config_with_providers(&bundle, ImportMode::AddNew, &preview.token, &providers).map_err(why);
        let report = match self.t.act(Who::Admin, None, "import_config", Plan::Planned, chosen, imported)? {
            ImportOutcome::Done { report } => report,
            ImportOutcome::Changed { .. } => {
                self.t.check("import", Status::Failed, "the bundle changed between preview and import", Value::Null);
                return Err("the import did not happen".into());
            }
        };
        let written: Vec<String> = report.written.iter().map(|w| w.name.clone()).collect();
        self.t.passed_if("import", report.error.is_none(), format!("wrote {}", written.join(", ")), json!(report));
        if report.error.is_some() {
            return Err("the import failed".into());
        }

        let bots = engine.list_bots().await.map_err(why)?;
        let bot = |handle: &str| bots.iter().map(|b| &b.bot).find(|b| b.handle == handle);
        let mut ids = BTreeMap::new();
        let mut ok = true;
        let mut seen = BTreeMap::new();
        for (handle, provider) in [(WRITER, Provider::Codex), (REVIEWER, Provider::Claude), (QA, Provider::Claude)] {
            match bot(handle) {
                Some(b) => {
                    ok &= b.provider == provider && b.model.is_none();
                    ids.insert(handle, b.id.clone());
                    seen.insert(handle, json!({"id": b.id, "provider": b.provider, "model": b.model}));
                }
                None => {
                    ok = false;
                    seen.insert(handle, Value::Null);
                }
            }
        }
        let shown: Vec<String> =
            seen.iter().map(|(handle, bot)| format!("{handle} on {}", text(&bot["provider"]))).collect();
        self.t.passed_if("bot_providers", ok, shown.join(", "), json!(seen));
        // Each role's bot in the header, with the model Sonata starts it with (none: the CLI's own).
        let role = |b: Option<&Bot>| b.map(|b| json!({"bot": b.handle, "provider": b.provider, "model": b.model}));
        self.t.results.lock().unwrap().head["providers"] = json!({
            "writer": role(bot(WRITER)), "reviewer": role(bot(REVIEWER)), "qa": role(bot(QA)),
            "master": role(master.as_ref()),
        });
        self.t.save();
        if ids.len() != 3 {
            return Err("the bundle's bots are missing".into());
        }

        let port = self.t.args.port;
        let input = DeliverySettingsInput {
            repository: fixture.display().to_string(),
            base_branch: "main".into(),
            separate_copies: true,
            workflows: vec![],
            test_command: "npm test".into(),
            qa_guide: Default::default(),
            test_environment: format!(
                "Node.js only; there are no packages to install. Start the page with `PORT={port} npm start` and open \
                 http://127.0.0.1:{port}/ . Stop the server when you are done."
            ),
            browser_qa: true,
            roles: DeliveryRoles {
                writer: ids.get(WRITER).cloned(),
                reviewer: ids.get(REVIEWER).cloned(),
                qa: ids.get(QA).cloned(),
            },
            publication: None,
            allow_no_review: false,
        };
        let detail = json!({"repository": input.repository, "base_branch": "main", "test_command": "npm test",
                            "browser_qa": true, "roles": input.roles, "publication": null});
        // Saving runs Git, so the app keeps it off the async workers.
        let saving = tokio::task::spawn_blocking({
            let engine = engine.clone();
            move || engine.save_delivery_settings(input)
        })
        .await
        .map_err(why)
        .and_then(|saved| saved.map_err(why));
        let view = self.t.act(Who::Admin, None, "save_delivery_settings", Plan::Planned, detail, saving)?;
        let settings = view.settings.clone();
        let ok = view.problems.is_empty()
            && settings.as_ref().is_some_and(|s| {
                s.repository == fixture.display().to_string()
                    && s.base_branch == "main"
                    && s.test_command == "npm test"
                    && s.publication.is_none()
                    && s.roles.writer.as_ref() == ids.get(WRITER)
                    && s.roles.reviewer.as_ref() == ids.get(REVIEWER)
                    && s.roles.qa.as_ref() == ids.get(QA)
            });
        self.t.passed_if("delivery_settings", ok, format!("{} problem(s)", view.problems.len()), json!(view));

        let workflows = engine.list_workflows().map_err(why)?;
        let missing: Vec<&str> = ROUTES.iter().copied().filter(|r| !workflows.iter().any(|w| w.name == *r)).collect();
        self.t.passed_if(
            "routes_exist",
            missing.is_empty(),
            if missing.is_empty() { "all four".to_string() } else { format!("missing {}", missing.join(", ")) },
            json!(workflows.iter().map(|w| &w.name).collect::<Vec<_>>()),
        );

        // As the task form's `needsSetup` (WorkItemForm.tsx, `botOf`): a role step takes the bot its role chose,
        // which must be a bot of the project; here also the one the trial chose for that role.
        let roles = settings.map(|s| s.roles).unwrap_or_default();
        let expected = |role: DeliveryRole| match role {
            DeliveryRole::Writer => WRITER,
            DeliveryRole::Reviewer => REVIEWER,
            DeliveryRole::Qa => QA,
        };
        let mut ok = missing.is_empty();
        let mut resolved = BTreeMap::new();
        for flow in workflows.iter().filter(|w| ROUTES.contains(&w.name.as_str())) {
            let mut steps = Vec::new();
            for step in flow.def.steps.iter().filter(|s| s.kind.is_bot()) {
                let bot_id = match step.role {
                    Some(role) if step.bot_id.is_empty() => roles.bot(role).unwrap_or_default().to_string(),
                    _ => step.bot_id.clone(),
                };
                let found = bots.iter().map(|b| &b.bot).find(|b| b.id == bot_id);
                let handle = found.map(|b| b.handle.clone());
                ok &= match step.role {
                    Some(role) => handle.as_deref() == Some(expected(role)),
                    None => found.is_some(),
                };
                steps.push(
                    json!({"step": step.name, "role": step.role, "bot": handle, "provider": found.map(|b| b.provider)}),
                );
            }
            resolved.insert(flow.name.clone(), steps);
        }
        self.t.passed_if("routes_resolve", ok, "role steps checked as the task form checks them", json!(resolved));
        Ok(())
    }

    // -- Dry

    async fn dry(&self) -> Res<()> {
        let engine = self.scoped(&[])?;
        let input = task_input(QUICK_FIX_TITLE, QUICK_FIX_REQUEST, QUICK_FIX, true);
        let detail = json!({"title": QUICK_FIX_TITLE, "route": QUICK_FIX, "manual_start": true});
        let created = engine.create_work_item(input).map_err(why);
        let item = self.t.act(Who::Pm, None, "create_work_item", Plan::Planned, detail, created)?;
        let listed = engine.list_work_items().await.map_err(why)?;
        let now = listed.iter().find(|w| w.id == item.id);
        // A task that waits for the PM to start it has asked for no turn on the project's branch.
        let turn = self.store().delivery_turn(&item.id).map_err(why)?;
        let (state, run) = (now.map(|w| w.state.clone()), now.and_then(|w| w.workflow_run_id.clone()));
        let ok = state.as_deref() == Some("pending") && run.is_none() && turn.is_none();
        let detail = format!(
            "task {} is {}, {}, {}",
            item.id,
            state.as_deref().unwrap_or("gone"),
            run.as_deref().map_or("no run".into(), |r| format!("run {r}")),
            turn.as_ref().map_or("no turn".into(), |t| format!("turn {}", t.state.as_str()))
        );
        let evidence = json!({"task": item.id, "state": state, "run": run, "turn": turn});
        self.t.passed_if("quick_fix_unstarted", ok, detail, evidence);
        let view = serde_json::to_value(engine.project_overview().await.map_err(why)?).map_err(why)?;
        let card =
            view["deliveries"].as_array().and_then(|d| d.iter().find(|d| d["task"]["id"] == item.id.as_str()).cloned());
        let shown = card.as_ref().map(|d| now_text(&d["now"], &self.t.words));
        let expected = self.t.words.t("overview.now.not_started", &[]);
        self.t.passed_if(
            "overview_not_started",
            shown.as_deref() == Some(expected.as_str()),
            format!("the Overview says \"{}\"", shown.as_deref().unwrap_or("nothing")),
            json!({"now": card.map(|d| d["now"].clone()), "text": shown}),
        );
        self.snapshot("dry").await;
        Ok(())
    }

    // -- Live

    async fn live(&self) -> Res<()> {
        for &scenario in &self.t.args.scenarios {
            self.t.say(format!(
                "== scenario {scenario}, up to {} minutes ==",
                self.t.args.timeout(scenario).as_secs() / 60
            ));
            let result = match scenario {
                Scenario::Setup => self.setup_check().await,
                Scenario::QuickFix => self.quick_fix().await,
                Scenario::Feature => self.feature().await,
                Scenario::Suggestion => self.suggestion().await,
                Scenario::CopyProcesses => self.copy_processes().await,
                Scenario::LargeFeature => self.large_feature().await,
                Scenario::Lessons => self.lessons().await,
                Scenario::Defect => self.defect().await,
                Scenario::ReviewDepth => self.review_depth().await,
                Scenario::Problem => self.problem().await,
                Scenario::TurnQueue => self.turn_queue().await,
                Scenario::HeldDiscard => self.held(Scenario::HeldDiscard).await,
                Scenario::HeldKeep => self.held(Scenario::HeldKeep).await,
                Scenario::NewBranch => self.new_branch().await,
                Scenario::Publish => self.publish().await,
                Scenario::PublishUpdate => self.publish_update().await,
            };
            let end = result.unwrap_or_else(|e| format!("stopped: {e}"));
            self.t.say(format!("== scenario {scenario}: {end} =="));
            self.t.results.lock().unwrap().scenario_ends.insert(scenario.name(), end);
            self.snapshot(&format!("{scenario}-end")).await;
        }
        // Read once every delivery scenario sent its steps' messages.
        if self.t.args.scenarios.contains(&Scenario::Setup) {
            self.browser_line().await;
        }
        self.terminal_dumps().await;
        let snapshots = self.t.results.lock().unwrap().snapshots.clone();
        let (status, detail) = dialog_shown(&snapshots);
        let needs: Vec<&Value> = snapshots.iter().filter(|s| text(&s["label"]).ends_with("-needs-you")).collect();
        self.t.check("nd_dialog", status, detail, json!(needs));
        Ok(())
    }

    async fn look(&self, task: &str) -> Res<Seen> {
        let engine = self.scoped(&[("work_items", task)])?;
        let items = engine.list_work_items().await.map_err(why)?;
        let item = items.iter().find(|w| w.id == task).cloned().ok_or_else(|| format!("task {task} is gone"))?;
        let run = match item.workflow_run_id.as_deref() {
            Some(id) => Some(engine.get_workflow_run(id).map_err(why)?),
            None => None,
        };
        Ok(Seen { item, run, items })
    }

    /// The task's delivery card on the Overview, as the app gets it.
    async fn card(&self, task: &str) -> Option<Value> {
        let view = self.scoped(&[]).ok()?.project_overview().await.ok()?;
        serde_json::to_value(view.deliveries.into_iter().find(|d| d.task.id == task)?).ok()
    }

    /// What the Overview says the task's delivery does now, in the PM's words.
    async fn now_shown(&self, task: &str) -> Option<String> {
        Some(now_text(&self.card(task).await?["now"], &self.t.words))
    }

    async fn heartbeat(&self, scenario: Scenario, since: Instant, seen: &Seen) {
        let now = self.now_shown(&seen.item.id).await;
        let run = seen.run.as_ref().map_or("not started".to_string(), |r| word(&r.run.status));
        let step = seen.run.as_ref().and_then(|r| {
            let open = r.visits.iter().rev().find(|v| v.ended_at.is_none())?;
            Some(format!("{} (visit {})", step_name(r, &open.step_id), open.n))
        });
        let parts = parts_of(&seen.items, &seen.item.id);
        let parts = if parts.is_empty() { String::new() } else { format!(", parts: {}", parts_line(&parts)) };
        self.t.say(format!(
            "[{scenario}] {} min: task {}, run {run}, step {}{parts}, Overview: \"{}\"",
            since.elapsed().as_secs() / 60,
            seen.item.state,
            step.unwrap_or_else(|| "-".into()),
            now.unwrap_or_default()
        ));
    }

    /// Waits for the task to finish or pause, with a heartbeat each minute. A pause in `expect` comes back to the
    /// scenario; any other is logged and stops the scenario, unless --allow-pm-recovery lets the PM answer it. A bot's
    /// question stops the task and the scenario, unless the PM answers it (`question`). With `parts`, the task's
    /// parts are looked at on every poll as well (`look_at_parts`).
    async fn drive(
        &self,
        scenario: Scenario,
        task: &str,
        deadline: Instant,
        expect: &[&str],
        parts: Option<&Mutex<PartWatch>>,
    ) -> Ended {
        let (since, mut beat, mut errors, mut state) = (Instant::now(), Instant::now(), 0, String::new());
        loop {
            let seen = match self.look(task).await {
                Ok(seen) => seen,
                Err(e) if errors < 5 => {
                    errors += 1;
                    self.t.say(format!("[{scenario}] could not read the task ({e}); trying again"));
                    tokio::time::sleep(POLL).await;
                    continue;
                }
                Err(e) => return Ended::GaveUp(format!("could not read the task: {e}")),
            };
            errors = 0;
            if seen.item.state == "finished" {
                return Ended::Finished;
            }
            if let Some(glance) = seen.item.waiting.clone().filter(|g| g.pause.is_some()) {
                let raw = serde_json::to_value(&glance).unwrap_or_default();
                let kind = text(&raw["pause"]["kind"]);
                self.snapshot(&format!("{scenario}-pause-{kind}")).await;
                let reapproval =
                    glance.approval.as_ref().is_some_and(|a| !a.changed.is_empty() || !a.removed.is_empty());
                if expect.contains(&kind.as_str()) && !reapproval {
                    return Ended::Paused(glance);
                }
                if !self.unexpected_pause(scenario, &glance, &raw).await {
                    return Ended::GaveUp(format!("paused: {}", pause_text(&raw, &self.t.words)));
                }
                tokio::time::sleep(POLL).await;
                continue;
            }
            // A bot that asks the PM leaves the run working and pauses nothing: the task waits for the answer.
            if let Some(asked) = self.open_question(scenario, &seen) {
                if !self.question(scenario, &seen.item, &asked).await {
                    return Ended::Stopped(WAITING_FOR_ANSWER.into());
                }
                tokio::time::sleep(POLL).await;
                continue;
            }
            // This opt-in scenario explicitly acts as the PM approving the plan and choosing run-all.
            // It never resumes a paused mode or answers a task's review on behalf of the PM.
            if scenario == Scenario::LargeFeature {
                if let Err(error) = self.approve_trial_parts(&seen.item.id) {
                    return Ended::GaveUp(error);
                }
            }
            // Needing the PM with no pause and no question: a bot waits on a dialog in its terminal. The harness
            // answers no dialog; it records what the PM sees.
            if seen.item.state != state {
                state = seen.item.state.clone();
                if state == "needs_you" {
                    self.t.say(format!("[{scenario}] the task needs the PM, with no pause and no question"));
                    self.snapshot(&format!("{scenario}-needs-you")).await;
                }
            }
            if let Some(watch) = parts {
                match self.look_at_parts(scenario, &seen, watch).await {
                    PartsSeen::Going => {}
                    PartsSeen::Answered => {
                        tokio::time::sleep(POLL).await;
                        continue;
                    }
                    PartsSeen::GaveUp(reason) => return Ended::GaveUp(reason),
                    PartsSeen::Stopped => return Ended::Stopped(WAITING_FOR_ANSWER.into()),
                }
            }
            if Instant::now() >= deadline {
                self.safety_stop(scenario, &seen.item, "the scenario's time ran out").await;
                return Ended::Stopped(format!("timed out after {} minutes", since.elapsed().as_secs() / 60));
            }
            if beat.elapsed() >= HEARTBEAT {
                self.heartbeat(scenario, since, &seen).await;
                beat = Instant::now();
            }
            tokio::time::sleep(POLL).await;
        }
    }

    fn approve_trial_parts(&self, task: &str) -> Res<()> {
        let engine = self.scoped(&[("work_items", task)])?;
        for view in engine.list_orchestrations().map_err(why)? {
            let run = view.run;
            if run.status != sonata_core::orchestration::Status::Active
                || !run.control.as_ref().is_some_and(|c| {
                    !c.approved
                        && !c.legacy
                        && c.decisions.is_empty()
                        && c.plan_review
                            .as_ref()
                            .is_none_or(|r| r.phase == sonata_core::plan_review::Phase::AwaitingApproval)
                })
                || !self.store().root_task_of_session(&run.session_id).map_err(why)?.is_some_and(|w| w.id == task)
            {
                continue;
            }
            let approved = self.pm(
                Scenario::LargeFeature,
                "approve_task_plan",
                Plan::Planned,
                json!({"task": task, "plan": run}),
                engine.control_parts(&run.id, run.revision, PartsAction::ApprovePlan, None).map_err(why),
            )?;
            self.pm(
                Scenario::LargeFeature,
                "run_all_parts",
                Plan::Planned,
                json!({"task": task, "plan": approved.id, "revision": approved.revision}),
                engine
                    .control_parts(
                        &approved.id,
                        approved.revision,
                        PartsAction::Start { mode: ExecutionMode::All },
                        None,
                    )
                    .map_err(why),
            )?;
        }
        Ok(())
    }

    /// Looks at the parts of the delivery `seen`: records them for the one-at-a-time check and snapshots the Overview
    /// when they changed. A part is a task of its own, so its pause or its bot's question waits for the PM as the
    /// delivery's would: no part pauses as planned, and when the PM won't answer a part's bot, the whole delivery is
    /// stopped, which cancels its parts.
    async fn look_at_parts(&self, scenario: Scenario, seen: &Seen, watch: &Mutex<PartWatch>) -> PartsSeen {
        let parts = parts_of(&seen.items, &seen.item.id);
        let changed = watch.lock().unwrap().look(&parts, Instant::now(), &now_stamp());
        if changed {
            self.t.say(format!("[{scenario}] parts: {}", parts_line(&parts)));
            let running = parts.iter().any(|p| p.state == "running");
            self.snapshot(&format!("{scenario}-parts{}", if running { "-running" } else { "" })).await;
        }
        for part in parts.iter().filter(|p| p.board != "finished") {
            let Some(item) = seen.items.iter().find(|w| w.id == part.id) else { continue };
            if let Some(glance) = item.waiting.clone().filter(|g| g.pause.is_some()) {
                let raw = serde_json::to_value(&glance).unwrap_or_default();
                self.t.say(format!("[{scenario}] part {} ({}) paused", part.key, part.title));
                self.snapshot(&format!("{scenario}-part-pause-{}", text(&raw["pause"]["kind"]))).await;
                if !self.unexpected_pause(scenario, &glance, &raw).await {
                    let words = pause_text(&raw, &self.t.words);
                    return PartsSeen::GaveUp(format!("part {} paused: {words}", part.key));
                }
                return PartsSeen::Answered;
            }
            let run = item.workflow_run_id.as_deref().and_then(|id| {
                self.scoped(&[("workflow_runs", id)]).ok().and_then(|engine| engine.get_workflow_run(id).ok())
            });
            let part_seen = Seen { item: item.clone(), run, items: vec![] };
            if let Some(asked) = self.open_question(scenario, &part_seen) {
                self.t.say(format!("[{scenario}] the question comes from part {} ({})", part.key, part.title));
                if !self.question(scenario, &seen.item, &asked).await {
                    return PartsSeen::Stopped;
                }
                return PartsSeen::Answered;
            }
        }
        PartsSeen::Going
    }

    /// Logs a pause the scenario did not plan for. Returns whether the PM answered it (--allow-pm-recovery) and
    /// the run goes on.
    async fn unexpected_pause(&self, scenario: Scenario, glance: &RunGlance, raw: &Value) -> bool {
        let words = pause_text(raw, &self.t.words);
        let step = glance.step.clone().unwrap_or_default();
        self.t.say(format!("[{scenario}] unexpected pause at \"{step}\": {words} {}", raw["pause"]));
        self.t.results.lock().unwrap().pauses.push(json!({
            "at": now_stamp(), "scenario": scenario.name(), "step": step, "kind": raw["pause"]["kind"],
            "reason": raw["pause"]["kind"], "text": words, "raw": raw,
        }));
        self.t.save();
        if !self.t.args.allow_pm_recovery {
            self.t.say(format!(
                "[{scenario}] stopping this scenario; --allow-pm-recovery lets the harness answer such a pause"
            ));
            return false;
        }
        let used = *self.recoveries.lock().unwrap().entry(scenario).or_default();
        if used >= MAX_RECOVERIES {
            self.t.say(format!("[{scenario}] {used} recoveries used; stopping this scenario"));
            return false;
        }
        let run = glance.run_id.as_str();
        let Ok(engine) = self.scoped(&[("workflow_runs", run)]) else { return false };
        let detail = json!({"run": run, "pause": raw["pause"]});
        let (action, result) = match text(&raw["pause"]["kind"]).as_str() {
            "review_rounds" => ("another_round", engine.another_round(run)),
            "verdict" | "not_independent" | "bot_missing" | "no_result" | "visit_cap" => {
                ("retry_step", engine.retry_step(run, None))
            }
            _ => return false,
        };
        *self.recoveries.lock().unwrap().entry(scenario).or_default() += 1;
        self.pm(scenario, action, Plan::Recovery, detail, result.map_err(why)).is_ok()
    }

    /// The question a bot of the task asked the PM and no answer has closed yet, read where the Overview reads it
    /// (`DeliveryNow::Question`, `question_of`): the session's waiting question, the open step's chat first, then the
    /// task's other chats.
    fn asked(&self, seen: &Seen) -> Option<Asked> {
        let open = seen.run.as_ref().and_then(|view| {
            let visit = view.visits.iter().rev().find(|v| v.ended_at.is_none())?;
            Some((visit.session_id.clone()?, step_name(view, &visit.step_id)))
        });
        let step = open.as_ref().map_or_else(|| seen.item.title.clone(), |(_, step)| step.clone());
        let chats = open.map(|(session, _)| session).into_iter();
        let chats = chats.chain(seen.item.primary_session_id.clone()).chain(seen.item.session_ids.iter().cloned());
        let store = self.store();
        for id in chats {
            let Some(session) = store.get_session(&id).ok().flatten() else { continue };
            let Some(message) = session.waiting_question_id.as_deref() else { continue };
            let Some(question) = store.get_message(message).ok().flatten() else { continue };
            let handle = store.get_bot(&session.bot_id).ok().flatten().map_or(session.bot_id.clone(), |b| b.handle);
            return Some(Asked {
                session: id,
                bot: session.bot_id,
                handle,
                message: question.id,
                question: one_line(&question.body, QUESTION_SHOWN),
                step,
            });
        }
        None
    }

    /// `asked`, unless it is the question this scenario's PM answered: storing the answer closes the question, but a
    /// look in between may still show it.
    fn open_question(&self, scenario: Scenario, seen: &Seen) -> Option<Asked> {
        let asked = self.asked(seen)?;
        let answered = self.answered.lock().unwrap().get(&scenario).is_some_and(|message| *message == asked.message);
        (!answered).then_some(asked)
    }

    /// A bot of the task asked the PM a question: logs who asks and what, records it as a pause of kind `question`
    /// and snapshots the Overview. The PM answers it as `reply` allows; otherwise the harness stops the task, which
    /// would wait for the PM until its time ran out. Returns whether the PM answered and the task goes on.
    async fn question(&self, scenario: Scenario, item: &WorkItem, asked: &Asked) -> bool {
        let answered = self.answered.lock().unwrap().contains_key(&scenario);
        self.t.say(format!("[{scenario}] @{} asks the PM at \"{}\": \"{}\"", asked.handle, asked.step, asked.question));
        let shown = self.now_shown(&item.id).await;
        self.t.results.lock().unwrap().pauses.push(question_pause(scenario, asked, shown));
        self.t.save();
        self.snapshot(&format!("{scenario}-question")).await;
        let used = *self.recoveries.lock().unwrap().entry(scenario).or_default();
        let why = match reply(&self.t.args, answered, used) {
            Reply::Answer(body) => {
                *self.recoveries.lock().unwrap().entry(scenario).or_default() += 1;
                self.answered.lock().unwrap().insert(scenario, asked.message.clone());
                let detail = json!({"to": asked.handle, "session": asked.session, "question": asked.message,
                                    "asked": asked.question, "body": body});
                let sent = self.answer(asked, &body);
                if self.pm(scenario, "send_message", Plan::Recovery, detail, sent).is_ok() {
                    return true;
                }
                "the PM's answer was refused"
            }
            Reply::Stop(why) => why,
        };
        self.t.say(format!("[{scenario}] stopping this scenario: {why}"));
        self.safety_stop(scenario, item, "its bot waits for the PM's answer").await;
        false
    }

    /// The PM's answer, sent as the task card's answer box sends it (`TaskCard.tsx` QuestionBody, the `send_message`
    /// command with the question's chat): queued in that chat and delivered in the background.
    fn answer(&self, asked: &Asked, body: &str) -> Res<()> {
        let engine = self.scoped(&[("bots", &asked.bot), ("sessions", &asked.session)])?;
        engine.queue_user_message_to_session(&asked.session, body, &[]).map_err(why)?;
        tokio::spawn(engine.pump_session(&asked.session));
        Ok(())
    }

    /// Stops what a task still runs, so a task its scenario leaves spends nothing more.
    async fn safety_stop(&self, scenario: Scenario, item: &WorkItem, reason: &str) {
        self.stop(scenario, item, Plan::Safety, reason).await;
    }

    /// Stops what a task still runs, as the PM does with Stop on its run, or Cancel on a task with none, as `plan`.
    async fn stop(&self, scenario: Scenario, item: &WorkItem, plan: Plan, reason: &str) {
        let result = match item.workflow_run_id.as_deref() {
            Some(run) => match self.scoped(&[("workflow_runs", run)]) {
                Ok(engine) => engine.stop_run(run).await.map_err(why),
                Err(e) => Err(e),
            },
            None => match self.scoped(&[("work_items", &item.id)]) {
                Ok(engine) => engine.cancel_work_item(&item.id).await.map_err(why),
                Err(e) => Err(e),
            },
        };
        let action = if item.workflow_run_id.is_some() { "stop_run" } else { "cancel_work_item" };
        let detail = json!({"task": item.id, "run": item.workflow_run_id, "why": reason});
        let _ = self.pm(scenario, action, plan, detail, result);
    }

    /// The task's run, once it started one: a delivery starts its run once it took its turn on the project's branch,
    /// which may wait for the branch to be made or the last one to be put away.
    async fn run_of(&self, task: &str) -> Res<String> {
        let begun = Instant::now();
        loop {
            if let Some(run) = self.look(task).await?.item.workflow_run_id {
                return Ok(run);
            }
            if begun.elapsed() > TURN_END_WAIT {
                return Err("the task did not start a run".into());
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    fn create(&self, scenario: Scenario, input: NewWorkItem, how: &str) -> Res<WorkItem> {
        let detail = json!({"title": input.title, "route": route_of(&input), "manual_start": input.manual_start,
                            "files": input.files, "review_depth": input.review_depth, "how": how});
        let created = self.scoped(&[]).and_then(|engine| engine.create_work_item(input).map_err(why));
        let item = self.pm(scenario, "create_work_item", Plan::Planned, detail, created)?;
        self.tasks.lock().unwrap().push(item.id.clone());
        self.t.worked.lock().unwrap().push((scenario, Worked::Task(item.id.clone())));
        Ok(item)
    }

    fn receipts(&self, message: &str) -> Vec<RecordedReceipt> {
        self.scoped(&[("messages", message)]).and_then(|e| e.receipt_records(message).map_err(why)).unwrap_or_default()
    }

    /// Copies the receipts and the files they bind into the trial folder, once each.
    fn keep_receipts(&self, label: &str, records: &[RecordedReceipt]) {
        let dir = self.t.layout.root.join("receipts");
        for receipt in records {
            if !self.t.results.lock().unwrap().kept.insert(receipt.id.clone()) {
                continue;
            }
            let name = format!("{label}-{}.json", receipt.id);
            let _ = std::fs::write(dir.join(&name), serde_json::to_vec_pretty(receipt).unwrap_or_default());
            let mut files = Vec::new();
            for (i, binding) in receipt.artifacts.iter().enumerate() {
                let safe: String = binding
                    .attachment
                    .name
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() || ".-_".contains(c) { c } else { '_' })
                    .collect();
                let copy = format!("{}-{i}-{safe}", receipt.id);
                if std::fs::copy(&binding.attachment.path, dir.join(&copy)).is_ok() {
                    files.push(copy);
                }
            }
            self.t.results.lock().unwrap().receipts.push(json!({
                "label": label, "id": receipt.id, "stage": receipt.report.stage, "verdict": receipt.report.verdict,
                "provider": receipt.provider, "round": receipt.stamp.as_ref().and_then(|s| s.review_round),
                "file": format!("receipts/{name}"), "artifacts": files,
            }));
        }
        self.t.save();
    }

    /// The run's visits, each with its receipts, which are kept in the trial folder.
    fn visits(&self, scenario: Scenario, view: &RunView) -> Vec<Value> {
        self.visits_as(scenario.name(), view)
    }

    /// `visits`, with the receipts kept under `label`.
    fn visits_as(&self, label: &str, view: &RunView) -> Vec<Value> {
        view.visits
            .iter()
            .map(|v| {
                let receipts = v.result_message.as_deref().map(|m| self.receipts(m)).unwrap_or_default();
                self.keep_receipts(&format!("{label}-{}-{}", v.step_id, v.n), &receipts);
                let briefs: Vec<Value> = receipts
                    .iter()
                    .map(|r| {
                        let stamp = r.stamp.as_ref();
                        let candidate = stamp.and_then(|s| s.candidate.as_ref());
                        let checks: Vec<Value> = r
                            .report
                            .checks
                            .iter()
                            .map(|c| json!({"name": c.name, "status": c.status, "command": c.command}))
                            .collect();
                        json!({"id": r.id, "stage": r.report.stage, "verdict": r.report.verdict,
                               "round": stamp.and_then(|s| s.review_round),
                               "head_sha": candidate.map(|c| c.head_sha.clone()),
                               "branch": candidate.map(|c| c.branch.clone()),
                               "worktree": candidate.map(|c| c.worktree.clone()),
                               "dirty": candidate.map(|c| c.dirty), "checks": checks,
                               "proof": stamp.and_then(|s| s.proof.clone())})
                    })
                    .collect();
                json!({"step": v.step_id, "name": step_name(view, &v.step_id), "n": v.n, "verdict": v.verdict,
                       "outcome": v.outcome, "session": v.session_id, "started_at": v.started_at,
                       "ended_at": v.ended_at,
                       "request_message": v.request_message, "result_message": v.result_message, "receipts": briefs})
            })
            .collect()
    }

    /// The delivery's turn on the project's branch, with the branch, as Sonata recorded them.
    fn on_branch(&self, task: &str) -> Option<OnBranch> {
        let store = self.store();
        let turn = store.delivery_turn(task).ok().flatten()?;
        let branch = turn.branch_id.as_deref().and_then(|id| store.project_branch(id).ok().flatten());
        Some(OnBranch { turn, branch })
    }

    /// The commit `reference` names in the practice repository, where the project's branches and Sonata's refs are.
    fn rev(&self, reference: &str) -> Option<String> {
        let sha = git(&self.t.layout.fixture(), &["rev-parse", "--verify", "--quiet", reference]).ok()?;
        Some(sha.trim().to_string()).filter(|sha| !sha.is_empty())
    }

    /// Commits the delivery's turn added on the project's branch, read in the practice repository, where the branch
    /// is.
    fn commits(&self, on: &OnBranch) -> Res<Vec<Value>> {
        let Some(range) = on.range() else { return Ok(vec![]) };
        let log = git(&self.t.layout.fixture(), &["log", "--reverse", "--format=%H%x09%an%x09%s", &range])?;
        Ok(log
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                Some(json!({"sha": parts.next()?, "author": parts.next()?, "subject": parts.next()?}))
            })
            .collect())
    }

    /// Records the turn and whether its branch sits where Sonata keeps the project's branch, on a sonata/* branch,
    /// with the commit it started from.
    fn check_branch(&self, id: &'static str, on: Option<&OnBranch>) {
        let Some(on) = on else { return };
        let deliveries = self.t.layout.data.join("deliveries");
        let branch = on.branch.as_ref();
        let ok = on.turn.start_sha.is_some()
            && branch.is_some_and(|b| Path::new(&b.path).starts_with(&deliveries) && b.branch.starts_with("sonata/"));
        let detail = match branch {
            Some(b) => format!(
                "{} on {}, from {}",
                b.path,
                b.branch,
                on.turn.start_sha.as_deref().map_or("no commit", short_sha)
            ),
            None => format!("its turn is {} with no branch", on.turn.state.as_str()),
        };
        self.t.passed_if(id, ok, detail, json!(on));
    }

    /// The delivery's own folder, with its evidence: Sonata removes it when the turn ends.
    fn delivery_folder(&self, task: &str) -> PathBuf {
        self.t.layout.data.join("deliveries").join(&self.project).join(task)
    }

    /// Waits up to `TURN_END_WAIT` for a finished or stopped task's turn to end; the turn then.
    async fn turn_end(&self, task: &str) -> Option<OnBranch> {
        let begun = Instant::now();
        loop {
            let on = self.on_branch(task);
            let over = on.as_ref().is_none_or(|on| !on_turn(&on.turn) && on.turn.state != TurnState::Waiting);
            if over || begun.elapsed() > TURN_END_WAIT {
                return on;
            }
            tokio::time::sleep(POLL).await;
        }
    }

    /// Waits for a finished or stopped task's turn to end; records how it ended.
    async fn check_turn_ended(&self, id: &'static str, task: &str) {
        let on = self.turn_end(task).await;
        let outcome = self.look(task).await.ok().and_then(|seen| seen.item.outcome);
        let folder = self.delivery_folder(task);
        let succeeded = outcome.as_deref() == Some("succeeded");
        let (status, detail) = turn_end_status(on.as_ref().map(|on| &on.turn), succeeded, !folder.exists());
        self.t.check(id, status, detail, json!({"turn": on, "outcome": outcome, "folder": folder}));
    }

    /// Waits until the delivery `task` holds its turn on a ready project branch, with the commit it started from, up
    /// to `deadline`; None when its task ended or paused first, or the time ran out.
    async fn taken(&self, task: &str, deadline: Instant) -> Option<OnBranch> {
        loop {
            let ready = |on: &OnBranch| {
                on.turn.state == TurnState::Holding
                    && on.turn.start_sha.is_some()
                    && on.branch.as_ref().is_some_and(|b| b.status == BranchStatus::Ready)
            };
            if let Some(on) = self.on_branch(task).filter(ready) {
                return Some(on);
            }
            let seen = self.look(task).await.ok()?;
            let paused = seen.item.waiting.as_ref().is_some_and(|g| g.pause.is_some());
            if seen.item.state == "finished" || paused || Instant::now() >= deadline {
                return None;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    /// Waits until the delivery `on` committed on the project's branch on top of the commit its turn started from, up
    /// to `deadline`; the branch's tip then, or None when its task ended or paused first, or the time ran out.
    async fn first_commit(&self, task: &str, on: &OnBranch, deadline: Instant) -> Option<String> {
        let (start, branch) = (on.turn.start_sha.clone()?, format!("refs/heads/{}", on.name()));
        loop {
            if let Some(tip) = self.rev(&branch).filter(|tip| *tip != start) {
                if leads_to(&self.t.layout.fixture(), &start, &tip) == Some(true) {
                    return Some(tip);
                }
            }
            let seen = self.look(task).await.ok()?;
            let paused = seen.item.waiting.as_ref().is_some_and(|g| g.pause.is_some());
            if seen.item.state == "finished" || paused || Instant::now() >= deadline {
                return None;
            }
            tokio::time::sleep(POLL).await;
        }
    }

    /// The PM's Start a new branch on the project's branch (`start_new_project_branch`), with `reason` in the log:
    /// the engine's answer, a refusal as the app gets it.
    fn start_new(&self, scenario: Scenario, branch: &ProjectBranch, reason: &str) -> Result<(), Value> {
        let answer = match self.scoped(&[("project_branches", &branch.id)]) {
            Ok(engine) => engine.start_new_branch(&branch.id).map_err(|e| refusal(&e)),
            Err(e) => Err(json!({"code": null, "error": e})),
        };
        let detail = json!({"branch": branch.id, "name": branch.branch, "why": reason});
        let logged = answer.clone().map_err(|e| e.to_string());
        let _ = self.pm(scenario, "start_new_project_branch", Plan::Planned, detail, logged);
        answer
    }

    /// The PM's Keep (`keep`) or Discard on the card of the held delivery `task` (`keep_delivery_changes`,
    /// `discard_delivery_changes`), as `plan`.
    async fn decide(&self, scenario: Scenario, task: &str, keep: bool, plan: Plan, reason: &str) -> Res<()> {
        let engine = self.scoped(&[("work_items", task)])?;
        let (action, result) = match keep {
            true => ("keep_delivery_changes", engine.keep_delivery_changes(task).map_err(why)),
            false => ("discard_delivery_changes", engine.discard_delivery_changes(task).await.map_err(why)),
        };
        self.pm(scenario, action, plan, json!({"task": task, "why": reason}), result)
    }

    /// The PM cancels the task `task` from its card (`cancel_work_item`).
    async fn cancel(&self, scenario: Scenario, task: &str, reason: &str) -> Res<()> {
        let cancelled = match self.scoped(&[("work_items", task)]) {
            Ok(engine) => engine.cancel_work_item(task).await.map_err(why),
            Err(e) => Err(e),
        };
        self.pm(scenario, "cancel_work_item", Plan::Planned, json!({"task": task, "why": reason}), cancelled)
    }

    /// Frees the project's line before a scenario's delivery. A task an earlier scenario left waiting for its turn is
    /// cancelled, and one that still has the turn, such as a paused one, is stopped and its turn waited for; a held
    /// delivery's changes are discarded. These are safety actions. With `fresh`, a branch with deliveries' changes on
    /// it is left for a new one, as the PM would with Start a new branch, so the delivery starts from main as the
    /// practice repository has it, with its known bug.
    async fn clear_line(&self, scenario: Scenario, fresh: bool) -> Res<()> {
        let items = self.scoped(&[])?.list_work_items().await.map_err(why)?;
        for turn in self.store().delivery_turns().map_err(why)? {
            let Some(item) = items.iter().find(|w| w.id == turn.work_item_id && w.state != "finished") else {
                continue;
            };
            let reason = match turn.state {
                TurnState::Waiting => "an earlier scenario left it waiting for its turn",
                TurnState::Holding | TurnState::Adopted => "an earlier scenario left it on the project's branch",
                _ => continue,
            };
            self.safety_stop(scenario, item, reason).await;
        }
        // The turns of stopped tasks end on one of Sonata's next passes.
        let begun = Instant::now();
        while self.store().delivery_turns().map_err(why)?.iter().any(on_turn) && begun.elapsed() < TURN_END_WAIT {
            tokio::time::sleep(POLL).await;
        }
        for turn in self.store().delivery_turns().map_err(why)?.into_iter().filter(|t| t.state == TurnState::Held) {
            let (task, reason) = (turn.work_item_id.as_str(), "an earlier scenario left its changes held");
            if self.decide(scenario, task, false, Plan::Safety, reason).await.is_err() {
                let _ = self.decide(scenario, task, true, Plan::Safety, reason).await;
            }
        }
        if !fresh {
            return Ok(());
        }
        let store = self.store();
        let Some(branch) = store.current_branch().map_err(why)? else { return Ok(()) };
        let changed = store.delivery_turns().map_err(why)?.iter().any(|t| {
            t.branch_id.as_deref() == Some(branch.id.as_str())
                && matches!(t.state, TurnState::Done | TurnState::Kept)
                && t.commits.is_some_and(|n| n > 0)
        });
        if changed {
            let _ = self.start_new(scenario, &branch, "this scenario needs main as it is, with its known bug");
        }
        Ok(())
    }

    /// Records whether a finished task succeeded.
    fn check_finished(&self, id: &'static str, item: &WorkItem) {
        let ok = item.state == "finished" && item.outcome.as_deref() == Some("succeeded");
        self.t.passed_if(
            id,
            ok,
            format!("state {}, outcome {:?}", item.state, item.outcome),
            json!({"task": item.id, "outcome": item.outcome, "finished_at": item.finished_at}),
        );
    }

    // -- Scenario: setup check

    async fn setup_check(&self) -> Res<String> {
        let scenario = Scenario::Setup;
        let deadline = Instant::now() + self.t.args.timeout(scenario);
        let title = self.t.words.t("deliverySetup.checkTaskTitle", &[]);
        let engine = self.scoped(&[])?;
        // The check runs Git and makes a throwaway copy, so the app keeps it off the async workers.
        let started = tokio::task::spawn_blocking({
            let (engine, title) = (engine.clone(), title.clone());
            move || engine.check_delivery_setup(&title)
        })
        .await
        .map_err(why)
        .and_then(|r| r.map_err(why));
        let view = self.pm(scenario, "check_delivery_setup", Plan::Planned, json!({"title": title}), started)?;
        let task = view.check.task_id.clone();
        if let Some(id) = &task {
            self.t.worked.lock().unwrap().push((scenario, Worked::Task(id.clone())));
        }
        let (since, mut beat) = (Instant::now(), Instant::now());
        let view = loop {
            let view = engine.delivery_settings().map_err(why)?;
            if view.check.status != SetupStatus::Checking {
                break view;
            }
            let seen = match &task {
                Some(id) => self.look(id).await.ok(),
                None => None,
            };
            // The QA bot may ask the PM too, which would leave the check waiting until its time ran out.
            if let Some((seen, asked)) =
                seen.as_ref().and_then(|seen| Some((seen, self.open_question(scenario, seen)?)))
            {
                if !self.question(scenario, &seen.item, &asked).await {
                    let detail = format!("@{} asked the PM: \"{}\"", asked.handle, asked.question);
                    let evidence = json!({"task": task, "question": asked.message});
                    self.t.check("setup_finished", Status::Failed, detail, evidence);
                    return Err(WAITING_FOR_ANSWER.into());
                }
                tokio::time::sleep(POLL).await;
                continue;
            }
            if Instant::now() >= deadline {
                if let Some(seen) = &seen {
                    self.safety_stop(scenario, &seen.item, "the setup check's time ran out").await;
                }
                self.t.check(
                    "setup_finished",
                    Status::Failed,
                    "still checking when the time ran out",
                    json!(view.check),
                );
                return Err("timed out".into());
            }
            if beat.elapsed() >= HEARTBEAT {
                let state = seen.as_ref().map(|s| s.item.state.as_str()).unwrap_or_default();
                self.t.say(format!("[{scenario}] {} min: checking, task {state}", since.elapsed().as_secs() / 60));
                beat = Instant::now();
            }
            tokio::time::sleep(POLL).await;
        };
        let check = &view.check;
        self.t.check("setup_finished", Status::Passed, format!("status {}", word(&check.status)), json!(check));
        let item = |name: &str| check.items.iter().find(|i| i.name == name);
        let result = |name: &str| item(name).map(|i| word(&i.result));
        let engine_items: BTreeMap<&str, Option<String>> =
            ["repository", "copy", "roles", "publication"].into_iter().map(|n| (n, result(n))).collect();
        let ok = engine_items.iter().all(|(name, r)| {
            r.as_deref() == Some("passed") || (*name == "publication" && r.as_deref() == Some("skipped"))
        });
        let shown: Vec<String> =
            engine_items.iter().map(|(name, r)| format!("{name} {}", r.as_deref().unwrap_or("missing"))).collect();
        self.t.passed_if("setup_engine_items", ok, shown.join(", "), json!(engine_items));

        let probes: Vec<RecordedReceipt> = match &task {
            Some(id) => {
                let seen = self.look(id).await?;
                let records = seen.item.result_message_id.as_deref().map(|m| self.receipts(m)).unwrap_or_default();
                self.keep_receipts("setup", &records);
                records.into_iter().filter(|r| r.report.stage == Stage::QaProbe).collect()
            }
            None => vec![],
        };
        match probes.last() {
            Some(probe) => self.t.check(
                "setup_qa_probe",
                Status::Passed,
                format!("receipt {} with verdict {}", probe.id, word(&probe.report.verdict)),
                json!({
                    "receipt": probe.id, "verdict": probe.report.verdict, "checks": probe.report.checks,
                    "limitations": probe.report.limitations,
                }),
            ),
            None => {
                let detail = format!("no qa_probe receipt; check task {}", task.as_deref().unwrap_or("none"));
                self.t.check("setup_qa_probe", Status::NotObserved, detail, Value::Null)
            }
        }
        // The practice repository has one failing test on purpose: a truthful test run reports it as failed, and
        // the engine shows tests that ran with failures as already failing, while one that could not run is failed.
        // The bot's own check is read as well.
        let bot_check = |name: &str| {
            probes
                .last()
                .and_then(|probe| probe.report.checks.iter().rev().find(|c| c.name.trim().eq_ignore_ascii_case(name)))
        };
        let ran = bot_check("tests");
        match item("tests") {
            Some(tests) => self.t.passed_if(
                "setup_tests",
                as_planned("tests", &word(&tests.result), ran.map(|c| word(&c.status)).as_deref()),
                format!(
                    "{} (the bot: {}): {}",
                    word(&tests.result),
                    ran.map_or("no tests check".into(), |c| word(&c.status)),
                    tests.detail.clone().unwrap_or_default()
                ),
                json!({"item": tests, "bot_check": ran}),
            ),
            None => self.t.check("setup_tests", Status::NotObserved, "no tests item", Value::Null),
        }
        let opened = bot_check("browser");
        match item("browser") {
            Some(browser) => self.t.passed_if(
                "setup_browser",
                as_planned("browser", &word(&browser.result), opened.map(|c| word(&c.status)).as_deref()),
                format!("{}: {}", word(&browser.result), browser.detail.clone().unwrap_or_default()),
                json!({"item": browser, "bot_check": opened}),
            ),
            None => self.t.check("setup_browser", Status::NotObserved, "no browser item", Value::Null),
        }
        Ok(format!("setup check {}", word(&check.status)))
    }

    // -- Scenario: quick fix

    async fn quick_fix(&self) -> Res<String> {
        let scenario = Scenario::QuickFix;
        let deadline = Instant::now() + self.t.args.timeout(scenario);
        self.clear_line(scenario, scenario.fresh()).await?;
        let item =
            self.create(scenario, task_input(QUICK_FIX_TITLE, QUICK_FIX_REQUEST, QUICK_FIX, false), "the task form")?;
        let run = self.run_of(&item.id).await?;
        self.t.check(
            "qf_started",
            Status::Passed,
            format!("task {}, run {run}", item.id),
            json!({"task": item.id, "run": run}),
        );
        let ended = self.drive(scenario, &item.id, deadline, &[], None).await;
        let seen = self.look(&item.id).await?;
        let visits = seen.run.as_ref().map(|view| self.visits(scenario, view)).unwrap_or_default();
        let on = self.on_branch(&item.id);
        self.check_branch("qf_branch", on.as_ref());
        if let Some(on) = &on {
            match self.commits(on) {
                Ok(commits) if !commits.is_empty() => self.t.check(
                    "qf_commits",
                    Status::Passed,
                    format!("{} commit(s) on {} after {}", commits.len(), on.name(), on.range().unwrap_or_default()),
                    json!(commits),
                ),
                Ok(_) if matches!(ended, Ended::Finished) => {
                    self.t.check("qf_commits", Status::Failed, format!("nothing new on {}", on.name()), json!(on))
                }
                Ok(_) => {}
                Err(e) => self.t.check("qf_commits", Status::Failed, e, Value::Null),
            }
        }
        let rounds = review_rounds(&visits, "review");
        self.reviews(
            "qf_reviews",
            "qf_correction_round",
            &rounds,
            &[("review", &rounds)],
            matches!(ended, Ended::Finished),
        );
        let due = turn_due(&ended, seen.item.outcome.as_deref());
        match ended {
            Ended::Finished => {
                self.check_finished("qf_finished", &seen.item);
                self.check_turn_ended("qf_turn_ended", &item.id).await;
                Ok(format!("finished: {:?}", seen.item.outcome))
            }
            Ended::Paused(_) | Ended::Stopped(_) | Ended::GaveUp(_) => {
                let reason = match ended {
                    Ended::Stopped(reason) | Ended::GaveUp(reason) => reason,
                    _ => "paused".into(),
                };
                self.t.check(
                    "qf_finished",
                    Status::Failed,
                    format!("did not finish: {reason}"),
                    json!({"task": item.id}),
                );
                if due {
                    self.check_turn_ended("qf_turn_ended", &item.id).await;
                }
                Err(reason)
            }
        }
    }

    /// Records a loop's verdicts round by round. The last verdict must be passed once the task finished; a round
    /// that asked for changes and was then passed is a correction round, which a trial may or may not see.
    fn reviews(
        &self,
        id: &'static str,
        correction: &'static str,
        rounds: &[Value],
        loops: &[(&str, &[Value])],
        finished: bool,
    ) {
        if !rounds.is_empty() {
            let last = last_verdict(rounds);
            let status = match (last.as_deref(), finished) {
                (Some("passed"), _) => Status::Passed,
                (_, true) => Status::Failed,
                _ => Status::NotObserved,
            };
            self.t.check(id, status, format!("{} round(s), last {last:?}", rounds.len()), json!(rounds));
        }
        let corrected: Vec<&str> = loops.iter().filter(|(_, r)| correction_round(r)).map(|(step, _)| *step).collect();
        let all: BTreeMap<&str, &[Value]> = loops.iter().copied().collect();
        if corrected.is_empty() {
            self.t.check(
                correction,
                Status::NotObserved,
                "no review asked for changes that a later round passed",
                json!(all),
            );
        } else {
            self.t.check(correction, Status::Passed, format!("corrected at {corrected:?}"), json!(all));
        }
    }

    // -- Scenario: feature

    async fn feature(&self) -> Res<String> {
        let scenario = Scenario::Feature;
        let deadline = Instant::now() + self.t.args.timeout(scenario);
        self.clear_line(scenario, scenario.fresh()).await?;
        let item =
            self.create(scenario, task_input(FEATURE_TITLE, FEATURE_REQUEST, FEATURE, false), "the task form")?;
        let run = self.run_of(&item.id).await?;
        self.t.check(
            "ft_started",
            Status::Passed,
            format!("task {}, run {run}", item.id),
            json!({"task": item.id, "run": run}),
        );
        let engine = self.scoped(&[("workflow_runs", &run)])?;

        // The first approval: request changes with a concrete note.
        let first = match self.drive(scenario, &item.id, deadline, &["approval"], None).await {
            Ended::Paused(glance) => glance,
            other => return self.feature_cut_short(scenario, &item, other, "before the first approval").await,
        };
        let view = engine.get_workflow_run(&run).map_err(why)?;
        let visits = self.visits(scenario, &view);
        let spec_rounds = review_rounds(&visits, "spec_review");
        let passed = last_verdict(&spec_rounds).as_deref() == Some("passed");
        self.t.passed_if("ft_spec_review", passed, format!("{} round(s)", spec_rounds.len()), json!(spec_rounds));
        let first_file = self.approved_file(&run, &first)?;
        self.t.passed_if(
            "ft_first_approval",
            first_file.is_some(),
            format!("approve {}", first_file.as_ref().map_or("nothing".into(), |f| text(&f["repo_path"]))),
            json!({"approval": first.approval, "file": first_file}),
        );
        let approval = first
            .approval
            .as_ref()
            .map(|a| a.approval_id.clone())
            .ok_or("the approval pause shows nothing to approve")?;
        let answer = engine
            .answer_approval(&run, &approval, ApprovalAnswer::ChangesRequested, Some(FEATURE_NOTE.into()))
            .map_err(why);
        let detail = json!({"run": run, "approval": approval, "answer": "changes_requested", "note": FEATURE_NOTE});
        let answered = self.pm(scenario, "answer_approval", Plan::Planned, detail, answer);
        let shown = answered.as_ref().map_or_else(Clone::clone, |()| "accepted".into());
        self.t.passed_if("ft_changes_requested", answered.is_ok(), shown, json!({"approval": approval}));
        answered?;

        // The spec comes back, changed, with the note in the writer's request.
        let second = match self.drive(scenario, &item.id, deadline, &["approval"], None).await {
            Ended::Paused(glance) => glance,
            other => return self.feature_cut_short(scenario, &item, other, "before the spec came back").await,
        };
        let view = engine.get_workflow_run(&run).map_err(why)?;
        let asked = view.visits.iter().find(|v| v.step_id == "approve").map(|v| v.ord);
        let rewrite = view.visits.iter().find(|v| v.step_id == "spec" && asked.is_some_and(|ord| v.ord > ord));
        let request = rewrite.and_then(|v| self.store().get_message(&v.request_message).ok().flatten());
        let carried = request.as_ref().is_some_and(|m| m.body.contains(FEATURE_NOTE_MARK));
        self.t.passed_if(
            "ft_note_reached_writer",
            carried,
            format!("spec visit {:?}, request {:?}", rewrite.map(|v| v.n), request.as_ref().map(|m| &m.id)),
            json!({
                "visit": rewrite.map(|v| &v.id), "request": request.as_ref().map(|m| &m.id), "carries_note": carried,
            }),
        );
        let second_file = self.approved_file(&run, &second)?;
        let changed = match (&first_file, &second_file) {
            (Some(a), Some(b)) => a["sha256"] != b["sha256"],
            _ => false,
        };
        self.t.passed_if(
            "ft_spec_back",
            second_file.is_some() && changed,
            format!(
                "first {}, now {}",
                first_file.as_ref().map_or("none".into(), |f| text(&f["sha256"])),
                second_file.as_ref().map_or("none".into(), |f| text(&f["sha256"]))
            ),
            json!({"first": first_file, "second": second_file}),
        );
        let approval = second
            .approval
            .as_ref()
            .map(|a| a.approval_id.clone())
            .ok_or("the approval pause shows nothing to approve")?;
        let answer = engine.answer_approval(&run, &approval, ApprovalAnswer::Approved, None).map_err(why);
        let detail = json!({"run": run, "approval": approval, "answer": "approved"});
        let answered = self.pm(scenario, "answer_approval", Plan::Planned, detail, answer);
        let shown = answered.as_ref().map_or_else(Clone::clone, |()| "accepted".into());
        self.t.passed_if("ft_approved", answered.is_ok(), shown, json!({"approval": approval}));
        answered?;

        // The change, its review loop and the requirements check.
        let ended = self.drive(scenario, &item.id, deadline, &[], None).await;
        let seen = self.look(&item.id).await?;
        let finished = matches!(ended, Ended::Finished);
        let view = seen.run.as_ref().ok_or("the task lost its run")?;
        let visits = self.visits(scenario, view);
        let decided = self.decided(&run)?;
        let ok = decided.len() >= 2
            && decided
                .iter()
                .filter(|d| d["status"] == "approved" || d["status"] == "changes_requested")
                .all(|d| d["decided_by"] == USER)
            && decided.iter().any(|d| d["status"] == "changes_requested")
            && decided.iter().any(|d| d["status"] == "approved");
        self.t.passed_if("ft_approver", ok, format!("{} approval(s)", decided.len()), json!(decided));

        let on = self.on_branch(&item.id);
        let change = review_rounds(&visits, "review");
        let check = review_rounds(&visits, "check");
        let spec = review_rounds(&visits, "spec_review");
        self.reviews(
            "ft_reviews",
            "ft_correction_round",
            &change,
            &[("spec_review", &spec), ("review", &change), ("check", &check)],
            finished,
        );
        if let Some(last) = last_verdict(&check) {
            self.t.passed_if(
                "ft_final_check",
                last == "passed",
                format!("{} round(s), last {last}", check.len()),
                json!(check),
            );
        } else if finished {
            self.t.check(
                "ft_final_check",
                Status::Failed,
                "the task finished without a requirements check",
                Value::Null,
            );
        }
        if let (Some(on), Some(file)) = (&on, &second_file) {
            self.spec_kept("ft_spec_kept", on, &item.id, file);
            self.coverage("ft_coverage", &visits, file, &item.id);
            match on.range().map(|range| git(&self.t.layout.fixture(), &["diff", &range])) {
                Some(Ok(diff)) => {
                    let symbol = ["€", "&euro;", "\\u20ac", "\\u20AC", "EUR"].into_iter().find(|s| diff.contains(s));
                    self.t.passed_if(
                        "ft_note_in_code",
                        symbol.is_some(),
                        format!("found {symbol:?} in the change"),
                        json!({"branch": on.name(), "range": on.range(), "found": symbol}),
                    );
                }
                None if finished => {
                    let detail = "the delivery's turn recorded no commit it started from";
                    self.t.check("ft_note_in_code", Status::Failed, detail, json!(on));
                }
                None => {}
                Some(Err(e)) if finished => self.t.check("ft_note_in_code", Status::Failed, e, Value::Null),
                Some(Err(_)) => {}
            }
        }
        self.failed_before("ft_failed_before", &[view], &item.id).await;
        let due = turn_due(&ended, seen.item.outcome.as_deref());
        match ended {
            Ended::Finished => {
                self.check_finished("ft_finished", &seen.item);
                self.check_turn_ended("ft_turn_ended", &item.id).await;
                Ok(format!("finished: {:?}", seen.item.outcome))
            }
            Ended::Paused(_) | Ended::Stopped(_) | Ended::GaveUp(_) => {
                let reason = match ended {
                    Ended::Stopped(reason) | Ended::GaveUp(reason) => reason,
                    _ => "paused".into(),
                };
                self.t.check(
                    "ft_finished",
                    Status::Failed,
                    format!("did not finish: {reason}"),
                    json!({"task": item.id}),
                );
                if due {
                    self.check_turn_ended("ft_turn_ended", &item.id).await;
                }
                Err(reason)
            }
        }
    }

    async fn feature_cut_short(&self, scenario: Scenario, item: &WorkItem, ended: Ended, when: &str) -> Res<String> {
        let seen = self.look(&item.id).await.ok();
        let due = turn_due(&ended, seen.as_ref().and_then(|s| s.item.outcome.as_deref()));
        let reason = match ended {
            Ended::Stopped(reason) | Ended::GaveUp(reason) => reason,
            Ended::Finished => "the task finished without asking for the spec's approval".into(),
            Ended::Paused(_) => "paused".into(),
        };
        if let Some(view) = seen.as_ref().and_then(|s| s.run.as_ref()) {
            let _ = self.visits(scenario, view);
        }
        self.t.check("ft_finished", Status::Failed, format!("stopped {when}: {reason}"), json!({"task": item.id}));
        if due {
            self.check_turn_ended("ft_turn_ended", &item.id).await;
        }
        Err(format!("{reason} ({when})"))
    }

    /// Records as `id` whether a review or requirements receipt of the `views`, the delivery's run and its parts' runs,
    /// that called a check failed before the change was accepted, and on the setup check's record. A refused receipt
    /// is never recorded, so only accepted ones can be seen.
    async fn failed_before(&self, id: &'static str, views: &[&RunView], task: &str) {
        let (mut used, mut shown, mut counted) = (Vec::new(), Vec::new(), BTreeSet::new());
        for view in views {
            for visit in &view.visits {
                let Some(message) = visit.result_message.as_deref() else { continue };
                for receipt in self.receipts(message) {
                    // A plan's result carries its parts' receipts again: each receipt counts once.
                    if !matches!(receipt.report.stage, Stage::ReviewChange | Stage::VerifyCompletion)
                        || !counted.insert(receipt.id.clone())
                    {
                        continue;
                    }
                    for check in receipt.report.checks.iter().filter(|c| c.status == CheckStatus::FailedBefore) {
                        shown.push(json!({"run": view.run.id, "step": visit.step_id, "visit": visit.n,
                                          "receipt": receipt.id, "stage": receipt.report.stage,
                                          "verdict": receipt.report.verdict, "check": check}));
                        used.push((receipt.id.clone(), check.clone()));
                    }
                }
            }
        }
        let setup = self.setup_checks().await;
        let (status, detail) = failed_before_status(&used, setup.as_deref());
        let tests = setup.iter().flatten().rev().find(|c| c.name.trim().eq_ignore_ascii_case("tests"));
        let card = self.card(task).await.map(|card| card["failed_before"].clone());
        let evidence = json!({"used": shown, "setup_tests": tests, "overview_failed_before": card});
        self.t.check(id, status, detail, evidence);
    }

    /// The checks the setup check's bot handed in, from its `qa_probe` receipt, when the check is over and for the
    /// current settings: the record Sonata holds a `failed_before` check against.
    async fn setup_checks(&self) -> Option<Vec<Check>> {
        let view = self.scoped(&[]).ok()?.delivery_settings().ok()?;
        if !matches!(view.check.status, SetupStatus::Passed | SetupStatus::Problems) {
            return None;
        }
        let seen = self.look(view.check.task_id.as_deref()?).await.ok()?;
        let records = self.receipts(seen.item.result_message_id.as_deref()?);
        records.into_iter().rev().find(|r| r.report.stage == Stage::QaProbe).map(|r| r.report.checks)
    }

    /// Records whether the delivery steps' messages told only the QA bot that browser testing works, read from each
    /// step's request as the bot got it. Only the setup check proves a browser, for its own bot (abaa5be).
    async fn browser_line(&self) {
        let checked = self.scoped(&[]).and_then(|engine| engine.delivery_settings().map_err(why));
        let proven = checked.is_ok_and(|view| {
            matches!(view.check.status, SetupStatus::Passed | SetupStatus::Problems)
                && view.check.items.iter().any(|i| i.name == "browser" && word(&i.result) == "passed")
        });
        // The tasks the scenarios created, each followed by its parts: a part's steps go to bots too.
        let items = match self.scoped(&[]) {
            Ok(engine) => engine.list_work_items().await.unwrap_or_default(),
            Err(_) => vec![],
        };
        let created = self.tasks.lock().unwrap().clone();
        let tasks = created.iter().flat_map(|task| {
            std::iter::once(task.clone()).chain(below(&items, task).into_iter().map(|w| w.id.clone()))
        });
        let (store, mut told, mut seen) = (self.store(), Vec::new(), Vec::new());
        for task in tasks {
            let Some(view) = self.look(&task).await.ok().and_then(|s| s.run) else { continue };
            for visit in &view.visits {
                let Some(message) = store.get_message(&visit.request_message).ok().flatten() else { continue };
                let bot = store.get_bot(&message.recipient).ok().flatten().map(|b| b.handle);
                let Some((handle, line)) = told_bot(bot, &message.body) else {
                    seen.push(json!({"task": task, "step": visit.step_id, "visit": visit.n, "message": message.id,
                                     "to": message.recipient, "left_out": "not a bot"}));
                    continue;
                };
                seen.push(json!({"task": task, "step": visit.step_id, "visit": visit.n, "message": message.id,
                                 "bot": handle, "line": line}));
                told.push((handle, line));
            }
        }
        let (status, detail) = browser_lines(&told, proven);
        self.t.check("setup_browser_line", status, detail, json!({"browser_proven": proven, "messages": seen}));
    }

    /// Records whether no bot's terminal text reached the PM as a message from a step's or a part's session
    /// (raw_none), read from the sessions of every step of the tasks the scenarios created and of their parts, and from
    /// the parts' own sessions, as the engine stored their messages.
    async fn terminal_dumps(&self) {
        let items = match self.scoped(&[]) {
            Ok(engine) => engine.list_work_items().await.unwrap_or_default(),
            Err(_) => vec![],
        };
        let created = self.tasks.lock().unwrap().clone();
        let tasks = created.iter().flat_map(|task| {
            std::iter::once(task.clone()).chain(below(&items, task).into_iter().map(|w| w.id.clone()))
        });
        let mut owed = Vec::new();
        for task in tasks {
            let Ok(seen) = self.look(&task).await else { continue };
            for visit in seen.run.iter().flat_map(|run| &run.visits) {
                let (Some(session), Some(from)) = (&visit.session_id, millis(&visit.started_at)) else { continue };
                let to = visit.ended_at.as_deref().and_then(millis);
                owed.push(Owed { session: session.clone(), from, to });
            }
            let part = &seen.item;
            if part.orchestration_id.is_none() {
                continue;
            }
            let Some(from) = millis(&part.created_at) else { continue };
            let to = part.finished_at.as_deref().and_then(millis);
            for session in part.primary_session_id.iter().chain(&part.session_ids) {
                owed.push(Owed { session: session.clone(), from, to });
            }
        }
        let store = self.store();
        let sessions: BTreeSet<&str> = owed.iter().map(|o| &*o.session).collect();
        let mut messages = BTreeMap::new();
        for session in sessions {
            for message in store.messages_of_session(session).unwrap_or_default() {
                messages.insert(message.id.clone(), message);
            }
        }
        let messages: Vec<Message> = messages.into_values().collect();
        let (status, detail, dumps) = raw_none(&messages, &owed);
        let dumps: Vec<Value> = messages
            .iter()
            .filter(|m| dumps.contains(&m.id))
            .map(|m| json!({"message": m.id, "session": m.sender_session, "at": m.created_at}))
            .collect();
        self.t.check("raw_none", status, detail, json!({"owed": owed, "dumps": dumps}));
    }

    /// The file an approval pause asks the PM to approve, from the engine's record of the approval: its snapshot,
    /// hash and place in the copy, and the requirement ids the spec gives.
    fn approved_file(&self, run: &str, glance: &RunGlance) -> Res<Option<Value>> {
        let Some(view) = &glance.approval else { return Ok(None) };
        let approvals = self.store().run_approvals(run).map_err(why)?;
        let files = approvals.into_iter().find(|a| a.id == view.approval_id).map(|a| a.artifacts).unwrap_or_default();
        // The spec is the Markdown file the writer handed in; any other file comes after it.
        let spec = files.iter().position(|f| f.repo_path.as_deref().is_some_and(|p| p.ends_with(".md")));
        let Some(file) = spec.or((!files.is_empty()).then_some(0)).map(|i| files[i].clone()) else {
            return Ok(None);
        };
        let body = std::fs::read(&file.path).map_err(|e| format!("{}: {e}", file.path))?;
        let ids = sonata_core::workflow::requirements::requirement_ids(&String::from_utf8_lossy(&body));
        let _ =
            std::fs::write(self.t.layout.root.join("receipts").join(format!("spec-{}.md", view.approval_id)), &body);
        Ok(Some(json!({
            "approval": view.approval_id, "name": file.name, "repo_path": file.repo_path, "snapshot": file.path,
            "sha256": file.sha256, "snapshot_sha256": sha256_hex(&body), "requirements": ids.as_ref().ok(),
            "requirements_error": ids.err(), "copy": format!("receipts/spec-{}.md", view.approval_id),
        })))
    }

    /// Who answered each of the run's approvals. No engine method shows it, so it is read from the trial's own
    /// database, read-only.
    fn decided(&self, run: &str) -> Res<Vec<Value>> {
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = rusqlite::Connection::open_with_flags(&self.db, flags).map_err(why)?;
        let mut statement = conn
            .prepare(
                "SELECT id, step_id, status, decided_by, decided_at, comment FROM workflow_approvals \
                 WHERE run_id = ?1 ORDER BY created_at, rowid",
            )
            .map_err(why)?;
        let rows = statement
            .query_map([run], |r| {
                Ok(json!({"id": r.get::<_, String>(0)?, "step": r.get::<_, String>(1)?,
                          "status": r.get::<_, String>(2)?, "decided_by": r.get::<_, Option<String>>(3)?,
                          "decided_at": r.get::<_, Option<String>>(4)?,
                          "comment": r.get::<_, Option<String>>(5)?}))
            })
            .map_err(why)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(why)
    }

    /// The spec where the delivery's turn ended on the project's branch, or in its leftovers when it was never
    /// committed, is byte for byte the file the PM approved.
    fn spec_kept(&self, id: &'static str, on: &OnBranch, task: &str, file: &Value) {
        let Some(repo_path) = file["repo_path"].as_str() else {
            return self.t.check(id, Status::NotObserved, "the approved file has no place in the code", json!(file));
        };
        let fixture = self.t.layout.fixture();
        let places: Vec<String> = on.tip().into_iter().chain([format!("refs/sonata/leftovers/{task}")]).collect();
        let found = places.iter().find_map(|place| {
            let output = Command::new("git")
                .arg("-C")
                .arg(&fixture)
                .args(["show", &format!("{place}:{repo_path}")])
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .ok()?;
            output.status.success().then(|| (place.clone(), sha256_hex(&output.stdout)))
        });
        match found {
            Some((place, sha)) => self.t.passed_if(
                id,
                Some(sha.as_str()) == file["sha256"].as_str(),
                format!("{repo_path} at {place}: {sha}"),
                json!({"place": place, "sha256": sha, "approved": file["sha256"]}),
            ),
            None => self.t.check(id, Status::NotObserved, format!("{repo_path} is not on {places:?}"), Value::Null),
        }
    }

    /// The last requirements check's coverage of each requirement in the approved spec.
    fn coverage(&self, id: &'static str, visits: &[Value], file: &Value, task: &str) {
        let Some(ids) = file["requirements"].as_array() else {
            return self.t.check(
                id,
                Status::Failed,
                format!("the approved spec gives no requirement ids: {}", file["requirements_error"]),
                Value::Null,
            );
        };
        let Some(check) = visits.iter().rev().find(|v| v["step"] == "check" && present(&v["verdict"]).is_some()) else {
            return;
        };
        let message = text(&check["result_message"]);
        let receipts = self.receipts(&message);
        let Some(receipt) = receipts.iter().rev().find(|r| r.report.stage == Stage::VerifyCompletion) else {
            return self.t.check(
                id,
                Status::Failed,
                "the check handed in no verify_completion receipt",
                json!({"message": message}),
            );
        };
        let statuses: BTreeMap<String, Option<String>> = ids
            .iter()
            .map(|id| {
                let id = text(id);
                let status = receipt.report.coverage.iter().find(|c| c.requirement_id == id).map(|c| word(&c.status));
                (id, status)
            })
            .collect();
        let ok = !statuses.is_empty() && statuses.values().all(|s| s.as_deref() == Some("passed"));
        let shown: Vec<String> =
            statuses.iter().map(|(id, s)| format!("{id} {}", s.as_deref().unwrap_or("not covered"))).collect();
        self.t.passed_if(
            id,
            ok,
            shown.join(", "),
            json!({
                "task": task, "receipt": receipt.id, "coverage": receipt.report.coverage, "by_requirement": statuses,
            }),
        );
    }

    // -- Scenario: a suggestion from Master

    async fn suggestion(&self) -> Res<String> {
        let scenario = Scenario::Suggestion;
        let deadline = Instant::now() + self.t.args.timeout(scenario);
        self.clear_line(scenario, scenario.fresh()).await?;
        let master = self.scoped(&[])?.master_bot().map_err(why)?.ok_or("the project has no Master")?;
        // As the chat's send_message does without a session: start one with the message, deliver it in the
        // background.
        let engine = self.scoped(&[("bots", &master.id), ("sessions", "")])?;
        let sent = engine.start_session_with_message(&master.id, MASTER_MESSAGE, &[]).map_err(why);
        let detail = json!({"to": master.handle, "body": MASTER_MESSAGE});
        let (session, asked) = self.pm(scenario, "send_message", Plan::Planned, detail, sent)?;
        self.t.worked.lock().unwrap().push((scenario, Worked::Chat(session.id.clone())));
        tokio::spawn(engine.pump_session(&session.id));

        let (since, mut beat, mut heard, mut quiet) = (Instant::now(), Instant::now(), 0, Instant::now());
        let (card, replies) = loop {
            let chat = self.scoped(&[("sessions", &session.id)])?;
            let messages = chat.session_messages(&session.id).map_err(why)?;
            let replies: Vec<Message> =
                messages.iter().filter(|m| m.sender == master.id && m.kind == MessageKind::Text).cloned().collect();
            if let Some(card) = messages.iter().find(|m| m.system_code.as_deref() == Some("delivery_proposal")) {
                break (Some(card.clone()), replies);
            }
            // Master suggests a task during its turn; once it replied and has been idle a while, none is coming.
            let status = chat.find_session_view(&session.id).await.map(|v| v.status).ok();
            let busy = matches!(status, Some(BotStatus::Working | BotStatus::Starting));
            if replies.len() != heard || busy {
                (heard, quiet) = (replies.len(), Instant::now());
            }
            if (heard > 0 && quiet.elapsed() > REPLY_GRACE) || Instant::now() >= deadline {
                break (None, replies);
            }
            if beat.elapsed() >= HEARTBEAT {
                self.t.say(format!(
                    "[{scenario}] {} min: waiting for Master ({}), {} reply(ies)",
                    since.elapsed().as_secs() / 60,
                    status.map_or("unknown".into(), |s| word(&s)),
                    replies.len()
                ));
                beat = Instant::now();
            }
            tokio::time::sleep(POLL).await;
        };
        let said: Vec<Value> = replies.iter().map(|m| json!({"id": m.id, "body": m.body})).collect();
        let Some(card) = card else {
            self.t.check(
                "sg_card",
                Status::NotObserved,
                "Master suggested no task",
                json!({"asked": asked.id, "replies": said}),
            );
            return Ok("no suggestion card".into());
        };
        self.t.check(
            "sg_card",
            Status::Passed,
            format!("card {}", card.id),
            json!({"card": card.id, "params": card.system_params, "files": card.attachments, "replies": said}),
        );
        let input = proposal_task(&card).ok_or("the card lacks a field the board needs")?;
        let route = route_of(&input);
        let workflows = self.scoped(&[])?.list_workflows().map_err(why)?;
        // The board finds the suggested workflow by its exact name; without it the PM would have to pick one.
        let exists = workflows.iter().any(|w| w.name == route);
        self.t.passed_if("sg_route", exists, format!("suggests {route}"), json!({"route": route}));
        self.t.passed_if(
            "sg_route_quick_fix",
            route == QUICK_FIX,
            format!("suggests {route}"),
            json!({"route": route}),
        );
        if !exists {
            return Err(format!("the card suggests {route}, which the project does not have"));
        }
        let item = self.create(scenario, input, "the suggestion card")?;
        self.t.check(
            "sg_task_created",
            Status::Passed,
            format!("task {}", item.id),
            json!({"task": item.id, "card": card.id}),
        );
        let run = self.run_of(&item.id).await?;
        let view = self.scoped(&[("workflow_runs", &run)])?.get_workflow_run(&run).map_err(why)?;
        self.t.passed_if(
            "sg_request_by",
            view.run.request_by.is_none(),
            format!("request_by {:?}", view.run.request_by),
            json!({"run": run, "request_by": view.run.request_by}),
        );

        // Stop it as soon as it holds its turn on the project's branch.
        let on = self.taken(&item.id, deadline).await;
        self.check_branch("sg_turn", on.as_ref());
        let stop = self.scoped(&[("workflow_runs", &run)])?.stop_run(&run).await.map_err(why);
        let detail = json!({"run": run, "branch": on.as_ref().map(OnBranch::name)});
        self.pm(scenario, "stop_run", Plan::Planned, detail, stop)?;
        let begun = Instant::now();
        let seen = loop {
            let seen = self.look(&item.id).await?;
            let stopped = seen.run.as_ref().is_some_and(|r| r.run.status == RunStatus::Stopped);
            if (stopped && seen.item.state == "finished") || begun.elapsed() > TURN_END_WAIT {
                break seen;
            }
            tokio::time::sleep(POLL).await;
        };
        let status = seen.run.as_ref().map(|r| word(&r.run.status));
        let ok = status.as_deref() == Some("stopped") && seen.item.state == "finished";
        self.t.passed_if(
            "sg_stopped",
            ok,
            format!(
                "run {}, task {} ({})",
                status.as_deref().unwrap_or("missing"),
                seen.item.state,
                seen.item.outcome.as_deref().unwrap_or("no outcome")
            ),
            json!({"run": status, "task": seen.item.state, "outcome": seen.item.outcome}),
        );
        if let Some(view) = &seen.run {
            let _ = self.visits(scenario, view);
        }
        self.check_turn_ended("sg_turn_ended", &item.id).await;
        Ok(format!("stopped; task {:?}", seen.item.outcome))
    }

    // -- Scenario: programs left running on the project's branch

    /// A Quick fix whose writer is asked to leave the page's server running in its code, the project's branch. Once the
    /// delivery holds its turn the harness starts a program of its own in the branch's worktree, as the PM's, with no
    /// `SBOT_SOCKET`. When the task is over, Sonata should stop the writer's server before the turn ends and leave the
    /// harness's program running, naming it.
    async fn copy_processes(&self) -> Res<String> {
        let scenario = Scenario::CopyProcesses;
        let deadline = Instant::now() + self.t.args.timeout(scenario);
        self.clear_line(scenario, scenario.fresh()).await?;
        let port = self.t.args.port;
        let input = task_input(COPY_PROCESSES_TITLE, &copy_processes_request(port), QUICK_FIX, false);
        let item = self.create(scenario, input, "the task form")?;
        self.run_of(&item.id).await?;
        let on = self.taken(&item.id, deadline).await;
        let path = on.as_ref().and_then(|on| on.branch.as_ref()).map(|b| b.path.clone());
        let path = path.ok_or_else(|| format!("task {} holds no turn on a ready project branch", item.id))?;
        let minutes = self.t.args.timeout(scenario).as_secs() / 60;
        let mut mine = PmProgram::start(Path::new(&path), (minutes + 10) * 60)?;
        let name = mine.name();
        self.t.say(format!("the harness started {name:?} on the project's branch at {path}, pid {}", mine.pid()));
        let ended = self.drive(scenario, &item.id, deadline, &[], None).await;
        let seen = self.look(&item.id).await?;
        if let Some(view) = &seen.run {
            let _ = self.visits(scenario, view);
        }
        if !turn_due(&ended, seen.item.outcome.as_deref()) {
            return Err(ended_reason(&ended));
        }
        let over = self.turn_end(&item.id).await;
        let (busy, listeners) = (listening(port), port_listeners(port));
        let still_running = mine.running();
        drop(mine);
        let ended_at = over.as_ref().filter(|on| !on_turn(&on.turn)).and_then(|on| on.turn.ended_at.clone());
        if ended_at.is_none() {
            let detail = "the delivery's turn did not end in time";
            self.t.check("cp_stopped", Status::NotObserved, detail, json!(over));
            self.t.check("cp_user_left", Status::NotObserved, detail, json!(over));
            return Err(detail.into());
        }
        let chat = seen.item.primary_session_id.clone().ok_or("the task has no chat")?;
        let messages = self.scoped(&[("sessions", &chat)])?.session_messages(&chat).map_err(why)?;
        let mut running = Vec::new();
        for session in &seen.item.session_ids {
            let said = self.scoped(&[("sessions", session)])?.session_messages(session).map_err(why)?;
            running.extend(notices_of(&said, BOT_PROGRAMS_RUNNING).into_iter().map(|(params, _)| params.clone()));
        }
        let stopped = notices_of(&messages, COPY_PROGRAMS_STOPPED);
        let left = notices_of(&messages, COPY_PROGRAMS_LEFT);
        let (status, detail) = stopped_status(&stopped, &running, ended_at.as_deref(), busy);
        let evidence = json!({"stopped": stopped, "running": running, "turn_ended_at": ended_at, "port": port,
                              "listeners": listeners});
        self.t.check("cp_stopped", status, detail, evidence);
        let (status, detail) = user_left_status(&left, &name, still_running);
        self.t.check("cp_user_left", status, detail, json!({"left": left, "name": name, "running": still_running}));
        Ok(format!("ended: {}", ended_reason(&ended)))
    }

    // -- Scenario: a large feature, in parts

    /// A Large feature: the PM approves the spec, approves the task plan, and chooses run-all. Each part is a
    /// Quick fix run in turn in the delivery's turn on the project's branch, and the requirements check covers
    /// everything approved. Writes what it saw to `large-feature.json` in the trial folder.
    async fn large_feature(&self) -> Res<String> {
        let scenario = Scenario::LargeFeature;
        let (begun, deadline) = (Instant::now(), Instant::now() + self.t.args.timeout(scenario));
        self.clear_line(scenario, scenario.fresh()).await?;
        let input = task_input(LARGE_FEATURE_TITLE, LARGE_FEATURE_REQUEST, LARGE_FEATURE, false);
        let item = self.create(scenario, input, "the task form")?;
        let run = self.run_of(&item.id).await?;
        self.t.check(
            "lf_started",
            Status::Passed,
            format!("task {}, run {run}", item.id),
            json!({"task": item.id, "run": run}),
        );
        let engine = self.scoped(&[("workflow_runs", &run)])?;
        let watch = Mutex::new(PartWatch::default());

        // The spec, approved the first time it comes; then the plan, its parts in turn and the requirements check.
        let (ended, file) = match self.drive(scenario, &item.id, deadline, &["approval"], Some(&watch)).await {
            Ended::Paused(asked) => {
                let view = engine.get_workflow_run(&run).map_err(why)?;
                let spec_rounds = review_rounds(&self.visits(scenario, &view), "spec_review");
                let passed = last_verdict(&spec_rounds).as_deref() == Some("passed");
                let detail = format!("{} round(s)", spec_rounds.len());
                self.t.passed_if("lf_spec_review", passed, detail, json!(spec_rounds));
                let file = self.approved_file(&run, &asked)?;
                self.t.passed_if(
                    "lf_approval",
                    file.is_some(),
                    format!("approve {}", file.as_ref().map_or("nothing".into(), |f| text(&f["repo_path"]))),
                    json!({"approval": asked.approval, "file": file}),
                );
                let approval = asked
                    .approval
                    .as_ref()
                    .map(|a| a.approval_id.clone())
                    .ok_or("the approval pause shows nothing to approve")?;
                let answer = engine.answer_approval(&run, &approval, ApprovalAnswer::Approved, None).map_err(why);
                let detail = json!({"run": run, "approval": approval, "answer": "approved"});
                let answered = self.pm(scenario, "answer_approval", Plan::Planned, detail, answer);
                let shown = answered.as_ref().map_or_else(Clone::clone, |()| "accepted".into());
                self.t.passed_if("lf_approved", answered.is_ok(), shown, json!({"approval": approval}));
                let ended = match answered {
                    Ok(()) => self.drive(scenario, &item.id, deadline, &[], Some(&watch)).await,
                    Err(e) => Ended::GaveUp(format!("the approval was refused: {e}")),
                };
                (ended, file)
            }
            Ended::Finished => {
                let detail = "the task finished without asking for the spec's approval";
                self.t.check("lf_approval", Status::Failed, detail, json!({"task": item.id}));
                (Ended::Finished, None)
            }
            other => (other, None),
        };
        self.snapshot(&format!("{scenario}-over")).await;
        let seen = self.look(&item.id).await?;
        let mut summary = self.large_feature_report(scenario, &seen, &run, &ended, file.as_ref(), &watch).await?;
        let due = turn_due(&ended, seen.item.outcome.as_deref());
        let outcome = match &ended {
            Ended::Finished => {
                self.check_finished("lf_finished", &seen.item);
                self.check_turn_ended("lf_turn_ended", &item.id).await;
                Ok(format!("finished: {:?}", seen.item.outcome))
            }
            other => {
                let reason = ended_reason(other);
                let detail = format!("did not finish: {reason}");
                self.t.check("lf_finished", Status::Failed, detail, json!({"task": item.id}));
                if due {
                    self.check_turn_ended("lf_turn_ended", &item.id).await;
                }
                Err(reason)
            }
        };
        let worktrees = git(&self.t.layout.fixture(), &["worktree", "list", "--porcelain"]).unwrap_or_default();
        let worktrees: Vec<&str> = worktrees.lines().filter_map(|l| l.strip_prefix("worktree ")).collect();
        summary.insert("seconds".into(), json!(begun.elapsed().as_secs()));
        summary.insert("ended".into(), json!(ended_reason(&ended)));
        summary.insert("turn".into(), json!(self.on_branch(&item.id)));
        summary.insert("worktrees_after".into(), json!(worktrees));
        let path = self.t.layout.root.join("large-feature.json");
        if let Err(e) = std::fs::write(&path, serde_json::to_vec_pretty(&summary).unwrap_or_default()) {
            self.t.say(format!("could not write {}: {e}", path.display()));
        }
        outcome
    }

    /// Records what the Large feature `seen` did, from what Sonata recorded: the approval's answer, the plan, each
    /// part's run, commits and reviews, whether parts ran one at a time, the requirements check and the Overview.
    /// Returns it all for `large-feature.json`.
    async fn large_feature_report(
        &self,
        scenario: Scenario,
        seen: &Seen,
        run: &str,
        ended: &Ended,
        file: Option<&Value>,
        watch: &Mutex<PartWatch>,
    ) -> Res<serde_json::Map<String, Value>> {
        let task = seen.item.id.as_str();
        let finished = matches!(ended, Ended::Finished);
        let view = seen.run.as_ref().ok_or("the task lost its run")?;
        let visits = self.visits(scenario, view);
        let now = chrono::Utc::now().timestamp_millis();
        let store = self.store();
        let mut summary = serde_json::Map::new();
        summary.insert("task".into(), json!(task));
        summary.insert("run".into(), json!(run));
        summary.insert("request".into(), json!(LARGE_FEATURE_REQUEST));
        summary.insert("approved_spec".into(), json!(file));
        let steps: Vec<Value> = visits
            .iter()
            .map(|v| {
                let took = seconds(v["started_at"].as_str(), v["ended_at"].as_str());
                json!({"step": v["name"], "n": v["n"], "verdict": v["verdict"], "started_at": v["started_at"],
                       "ended_at": v["ended_at"], "seconds": took, "receipts": v["receipts"]})
            })
            .collect();
        summary.insert("steps".into(), json!(steps));

        if file.is_some() {
            let decided = self.decided(run)?;
            let answered: Vec<&Value> =
                decided.iter().filter(|d| d["status"] == "approved" || d["status"] == "changes_requested").collect();
            let ok = answered.len() == 1 && answered[0]["status"] == "approved" && answered[0]["decided_by"] == USER;
            let detail = format!("{} approval(s), {} answered", decided.len(), answered.len());
            self.t.passed_if("lf_approver", ok, detail, json!(decided));
        }

        // The plan: the parts below the delivery's task, as the plans that started them list them.
        let parts = parts_of(&seen.items, task);
        let plans: BTreeSet<&str> = parts.iter().map(|p| p.orchestration.as_str()).collect();
        let (mut planned, mut planners) = (Vec::new(), Vec::new());
        let log = std::fs::read_to_string(self.t.layout.root.join("engine.log")).unwrap_or_default();
        let (mut loud, mut quiet, mut unseen) = (Vec::new(), Vec::new(), Vec::new());
        for plan in plans {
            let orch = self.scoped(&[("orchestrations", plan)])?.orchestration_view(plan).map_err(why)?.run;
            let visit = planning_visit(&view.visits, &orch.session_id, &orch.created_at);
            let session = store.get_session(&orch.session_id).ok().flatten();
            let bot = session.as_ref().and_then(|s| store.get_bot(&s.bot_id).ok().flatten()).map(|b| b.handle);
            if let (Some(visit), Some(chat), Some(bot)) = (visit, &session, &bot) {
                let (problems, handed, evidence) = self.planner_quiet(&orch, visit, chat, bot, &view.visits, &log)?;
                match (problems.is_empty(), handed) {
                    (true, _) => quiet.push(evidence),
                    (false, 0) if !finished => unseen.push(evidence),
                    (false, _) => loud.push(json!({"problems": problems, "seen": evidence})),
                }
            }
            planners.push(json!({
                "plan": orch.id, "title": orch.title, "goal": orch.goal, "status": orch.status,
                "session": orch.session_id, "step": visit.map(|v| &v.step_id), "visit": visit.map(|v| v.n),
                "bot": bot, "created_at": orch.created_at, "ended_at": orch.ended_at,
            }));
            for spec in orch.tasks.iter().map(|t| &t.spec) {
                let board = seen.items.iter().find(|w| {
                    w.orchestration_id.as_deref() == Some(plan)
                        && w.execution.as_ref().is_some_and(|e| e.spec.key == spec.key)
                });
                planned.push(PlannedPart {
                    key: spec.key.clone(),
                    title: spec.title.clone(),
                    depends_on: spec.depends_on.clone(),
                    route: match &spec.executor {
                        Executor::Workflow { name } => name.clone(),
                        Executor::Bot { handle } => format!("@{handle}"),
                    },
                    files: spec.files.clone(),
                    acceptance_criteria: spec.acceptance_criteria.clone(),
                    instructions: spec.instructions.clone(),
                    task: board.map(|w| w.id.clone()),
                    parent: board.and_then(|w| w.parent_id.clone()),
                });
            }
        }
        if !planned.is_empty() || finished {
            let problems = plan_problems(&planned, task);
            let shown: Vec<String> =
                planned.iter().map(|p| format!("{} \"{}\" after {:?}", p.key, p.title, p.depends_on)).collect();
            let detail = if problems.is_empty() {
                format!("{} part(s): {}", planned.len(), shown.join("; "))
            } else {
                problems.join("; ")
            };
            self.t.passed_if("lf_plan", problems.is_empty(), detail, json!({"plans": planners, "parts": planned}));
            let ok = !planners.is_empty() && planners.iter().all(|p| p["step"] == "plan" && p["bot"] == WRITER);
            let by: Vec<String> = planners
                .iter()
                .map(|p| format!("@{} at {} visit {}", text(&p["bot"]), text(&p["step"]), p["visit"]))
                .collect();
            let detail = if by.is_empty() { "no plan".to_string() } else { by.join("; ") };
            self.t.passed_if("lf_planner", ok, detail, json!(planners));
        }
        let (status, detail) = if !loud.is_empty() {
            let said: Vec<String> = loud
                .iter()
                .flat_map(|l| l["problems"].as_array().cloned().unwrap_or_default())
                .map(|p| text(&p))
                .collect();
            (Status::Failed, said.join("; "))
        } else if quiet.is_empty() {
            (Status::NotObserved, "no plan was handed in".to_string())
        } else {
            let detail = format!(
                "{} plan(s), one submission per requested draft. No report of an accepted part reached the planner, and it wrote \
                 nothing more to the PM",
                quiet.len()
            );
            (Status::Passed, detail)
        };
        if !(loud.is_empty() && quiet.is_empty() && unseen.is_empty()) {
            let evidence = json!({"quiet": quiet, "loud": loud, "not_handed_in": unseen});
            summary.insert("planner_quiet".into(), evidence.clone());
            self.t.check("lf_planner_quiet", status, detail, evidence);
        }
        if let (Some(ids), false) = (file.and_then(|f| f["requirements"].as_array()), planned.is_empty()) {
            let ids: Vec<String> = ids.iter().map(text).collect();
            let missing = unplanned(&ids, &planned);
            let by_part: BTreeMap<&str, Vec<&String>> = planned
                .iter()
                .map(|p| {
                    let named = ids
                        .iter()
                        .filter(|id| unplanned(std::slice::from_ref(*id), std::slice::from_ref(p)).is_empty());
                    (p.key.as_str(), named.collect())
                })
                .collect();
            let detail = if missing.is_empty() {
                format!("{} requirement(s), each in a part's acceptance criteria: {by_part:?}", ids.len())
            } else {
                format!("no part's acceptance criteria name {}", missing.join(", "))
            };
            let evidence = json!({"requirements": ids, "by_part": by_part, "unplanned": missing});
            self.t.passed_if("lf_plan_covers", missing.is_empty(), detail, evidence);
        }
        summary.insert("plans".into(), json!(planners));
        summary.insert("planned".into(), json!(planned));

        // Each part's run, reviews, acceptance and the project's branch as its reviews read it.
        let on = self.on_branch(task);
        let branch = on.as_ref().and_then(|on| on.branch.clone());
        let (mut details, mut runs, mut windows, mut part_views) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut loops: Vec<(String, Vec<Value>)> = vec![("spec_review".into(), review_rounds(&visits, "spec_review"))];
        let (mut wrong, mut accepted, mut elsewhere, mut reviewed) = (Vec::new(), 0, Vec::new(), 0);
        let (mut last_reviews, mut bases) = (Vec::new(), Vec::new());
        for part in &parts {
            let board = seen.items.iter().find(|w| w.id == part.id);
            // A part works in its delivery's turn: it takes no turn of its own, and no copy.
            let own = (store.delivery_turn(&part.id).ok().flatten(), store.delivery_copy(&part.id).ok().flatten());
            if let Some(turn) = &own.0 {
                elsewhere.push(format!("part {} has a turn of its own, {}", part.key, turn.state.as_str()));
            }
            if let Some(copy) = &own.1 {
                elsewhere.push(format!("part {} has a copy of its own at {}", part.key, copy.path));
            }
            let mut detail = serde_json::Map::new();
            detail.insert("part".into(), json!(part));
            detail.insert("outcome".into(), json!(board.and_then(|w| w.outcome.clone())));
            detail.insert("accepted_at".into(), json!(board.and_then(|w| w.finished_at.clone())));
            detail.insert("own_turn".into(), json!(own.0));
            detail.insert("own_copy".into(), json!(own.1));
            let Some(part_run) = &part.run else {
                details.push(detail);
                continue;
            };
            let part_view = self.scoped(&[("workflow_runs", part_run)])?.get_workflow_run(part_run).map_err(why)?;
            let part_visits = self.visits_as(&format!("{scenario}-{}", part.key), &part_view);
            let rounds = review_rounds(&part_visits, "review");
            let told = |v: &Visit| store.get_message(&v.request_message).ok().flatten().map(|m| m.body);
            bases.push(PartBase {
                key: part.key.clone(),
                started_from: board.and_then(|w| w.execution.as_ref()).and_then(|t| t.started_from.clone()),
                reviews: part_view
                    .visits
                    .iter()
                    .filter(|v| v.step_id == "review")
                    .map(|v| (v.n, told(v).as_deref().and_then(told_base).map(str::to_string)))
                    .collect(),
                first_parent: None,
            });
            let start = millis(&part_view.run.created_at).unwrap_or(now);
            let end = part_view.run.ended_at.as_deref().and_then(millis);
            runs.push((part.key.clone(), start, end));
            windows.push((part.key.clone(), start, end.unwrap_or(now)));
            let last = part_visits.iter().rev().find(|v| v["step"] == "review" && present(&v["verdict"]).is_some());
            let review = last.map(|v| (text(&v["verdict"]), v["ended_at"].as_str().and_then(millis)));
            let at = board.and_then(|w| w.finished_at.as_deref()).and_then(millis);
            let outcome = board.and_then(|w| w.outcome.as_deref());
            match acceptance(outcome, review.as_ref().map(|(verdict, ended)| (verdict.as_str(), *ended)), at) {
                Acceptance::AfterPass => accepted += 1,
                Acceptance::Wrong(why) => wrong.push(format!("part {}: {why}", part.key)),
                Acceptance::NotAccepted => {}
            }
            for receipt in part_visits
                .iter()
                .filter(|v| v["step"] == "review")
                .flat_map(|v| v["receipts"].as_array().cloned().unwrap_or_default())
            {
                let (Some(ours), Some(read)) = (&branch, receipt["branch"].as_str()) else { continue };
                reviewed += 1;
                let worktree = text(&receipt["worktree"]);
                if read != ours.branch || !same_folder(&worktree, &ours.path) {
                    elsewhere.push(format!(
                        "part {}'s review {} read {read} at {worktree}",
                        part.key,
                        text(&receipt["id"])
                    ));
                }
            }
            let steps: Vec<Value> = part_visits
                .iter()
                .map(|v| {
                    let took = seconds(v["started_at"].as_str(), v["ended_at"].as_str());
                    json!({"step": v["name"], "n": v["n"], "verdict": v["verdict"], "started_at": v["started_at"],
                           "ended_at": v["ended_at"], "seconds": took, "receipts": v["receipts"]})
                })
                .collect();
            let took = seconds(Some(&part_view.run.created_at), part_view.run.ended_at.as_deref());
            detail.insert("run_status".into(), json!(part_view.run.status));
            detail.insert("started_at".into(), json!(part_view.run.created_at));
            detail.insert("ended_at".into(), json!(part_view.run.ended_at));
            detail.insert("seconds".into(), json!(took));
            detail.insert("steps".into(), json!(steps));
            detail.insert("rounds".into(), json!(rounds));
            detail.insert("change_result".into(), json!(self.result_words(&part_view.visits, "change", 400)));
            detail.insert("review_result".into(), json!(self.result_words(&part_view.visits, "review", 400)));
            last_reviews.push((part.key.clone(), rounds.len(), last_verdict(&rounds)));
            loops.push((format!("{} review", part.key), rounds));
            part_views.push(part_view);
            details.push(detail);
        }

        // The commits the delivery's turn added on the project's branch, each given to the part whose run was on when
        // it was made.
        let commits = match &on {
            Some(on) => self.timed_commits(on)?,
            None => vec![],
        };
        let times: Vec<(String, i64)> = commits.iter().map(|(sha, at, _)| (sha.clone(), *at)).collect();
        let (by_part, outside) = attribute(&times, &windows);
        let shown = |shas: &[String]| -> Vec<Value> {
            shas.iter()
                .filter_map(|sha| commits.iter().find(|(s, ..)| s == sha))
                .map(|(sha, at, subject)| json!({"sha": sha, "time": at, "subject": subject}))
                .collect()
        };
        for detail in &mut details {
            let key = text(&detail["part"]["key"]);
            detail.insert("commits".into(), json!(shown(by_part.get(&key).map_or(&[][..], Vec::as_slice))));
        }
        summary.insert("parts".into(), json!(details));
        summary.insert("commits_outside_parts".into(), json!(shown(&outside)));

        // Where each part's reviews read from: the commit the part started from, under its own first commit.
        for base in &mut bases {
            if let Some(first) = by_part.get(&base.key).and_then(|shas| shas.first()) {
                let parent = git(&self.t.layout.fixture(), &["rev-parse", &format!("{first}^")]);
                base.first_parent = parent.ok().map(|sha| sha.trim().to_string());
            }
        }
        if !bases.is_empty() {
            let problems = base_problems(&bases);
            let reviewed: Vec<String> = bases
                .iter()
                .filter(|b| !b.reviews.is_empty())
                .map(|b| {
                    format!(
                        "{} from {}",
                        b.key,
                        b.started_from.as_deref().map_or("none", |sha| &sha[..sha.len().min(7)])
                    )
                })
                .collect();
            let (status, detail) = match (problems.is_empty(), reviewed.is_empty()) {
                (false, _) => (Status::Failed, problems.join("; ")),
                (true, true) => (Status::NotObserved, "no part was reviewed".to_string()),
                (true, false) => (
                    Status::Passed,
                    format!("each review read from the commit its part started from: {}", reviewed.join(", ")),
                ),
            };
            summary.insert("part_bases".into(), json!(bases));
            self.t.check("lf_part_base", status, detail, json!({"parts": bases, "problems": problems}));
        }
        summary.insert("branch".into(), json!(branch.as_ref().map(|b| &b.branch)));

        if let (Some(on), Some(ours), false) = (&on, &branch, parts.is_empty()) {
            if !Path::new(&ours.path).starts_with(self.t.layout.data.join("deliveries"))
                || !ours.branch.starts_with("sonata/")
            {
                elsewhere.push(format!("the project's branch is at {} on {}", ours.path, ours.branch));
            }
            let (status, detail) = if !elsewhere.is_empty() {
                (Status::Failed, elsewhere.join("; "))
            } else if reviewed == 0 {
                (Status::NotObserved, "no part's review recorded the code it read".to_string())
            } else {
                let detail = format!(
                    "{} part(s), none with a turn or copy of its own; {reviewed} review(s) read {} at {}",
                    parts.len(),
                    ours.branch,
                    ours.path
                );
                (Status::Passed, detail)
            };
            self.t.check("lf_one_branch", status, detail, json!({"turn": on, "problems": elsewhere}));

            let counts: Vec<String> =
                parts.iter().map(|p| format!("{} {}", p.key, by_part.get(&p.key).map_or(0, Vec::len))).collect();
            let lacking: Vec<&PartState> =
                parts.iter().filter(|p| by_part.get(&p.key).is_none_or(Vec::is_empty)).collect();
            let status = match lacking.is_empty() {
                true => Status::Passed,
                false if finished || lacking.iter().any(|p| p.state == "succeeded") => Status::Failed,
                false => Status::NotObserved,
            };
            let detail = format!(
                "commits by part: {} on {}; {} made outside every part's run",
                counts.join(", "),
                ours.branch,
                outside.len()
            );
            let evidence = json!({"branch": ours.branch, "range": on.range(), "by_part": by_part, "outside": outside,
                                  "commits": commits});
            self.t.check("lf_part_commits", status, detail, evidence);
        }
        if !parts.is_empty() {
            let shown: Vec<String> = last_reviews
                .iter()
                .map(|(key, n, last)| format!("{key}: {n} round(s), last {}", last.as_deref().unwrap_or("none")))
                .collect();
            let all_passed = last_reviews.len() == parts.len()
                && last_reviews.iter().all(|(_, _, last)| last.as_deref() == Some("passed"));
            let status = match (all_passed, finished) {
                (true, _) => Status::Passed,
                (false, true) => Status::Failed,
                (false, false) => Status::NotObserved,
            };
            let evidence =
                json!(loops.iter().skip(1).map(|(name, r)| json!({"loop": name, "rounds": r})).collect::<Vec<_>>());
            self.t.check("lf_part_reviews", status, shown.join("; "), evidence);

            let (status, detail) = match (wrong.is_empty(), accepted) {
                (false, _) => (Status::Failed, wrong.join("; ")),
                (true, 0) => (Status::NotObserved, "no part was accepted".to_string()),
                (true, n) => {
                    (Status::Passed, format!("{n} of {} part(s) accepted, each after its review passed", parts.len()))
                }
            };
            self.t.check("lf_parts_accepted", status, detail, json!({"accepted": accepted, "wrong": wrong}));
        }

        // One part at a time: what every poll saw, and the parts' runs as the engine recorded them.
        let pm_turn = self.t.words.t("board.waitingTurn", &[]);
        let snapshots: Vec<Value> = {
            let prefix = format!("{scenario}-");
            let results = self.t.results.lock().unwrap();
            results.snapshots.iter().filter(|s| text(&s["label"]).starts_with(&prefix)).cloned().collect()
        };
        {
            let watch = watch.lock().unwrap();
            let (most, overlapping, longest) = overlap(&watch.running());
            let (shared, pair) = longest_shared(&runs, now);
            let runs_json: Vec<Value> =
                runs.iter().map(|(key, start, end)| json!({"part": key, "start_ms": start, "end_ms": end})).collect();
            let evidence = json!({
                "polls": watch.polls.len(), "most_running": most, "polls_overlapping": overlapping,
                "longest_overlap_seconds": longest, "recorded_overlap_ms": shared, "recorded_pair": pair,
                "runs": runs_json, "changes": watch.changes,
                "polls_seconds_running_waiting": watch.polls,
            });
            summary.insert("one_at_a_time".into(), evidence.clone());
            if !parts.is_empty() {
                let pair = pair.map_or(String::new(), |(a, b)| format!(", {a} and {b}"));
                let detail = format!(
                    "{} poll(s) while parts existed, at most {most} running at once, {overlapping} poll(s) with two or \
                     more (longest {longest:.0} s); the runs' recorded times overlap by {shared} ms at most{pair}",
                    watch.polls.len()
                );
                let status = if overlapping > 0 || shared > 0 {
                    Status::Failed
                } else if runs.len() < 2 {
                    Status::NotObserved
                } else {
                    Status::Passed
                };
                self.t.check("lf_one_at_a_time", status, detail, evidence);

                let said = snapshots.iter().any(|s| {
                    s["texts"]["waiting"].as_array().is_some_and(|w| w.iter().any(|t| t["status"] == pm_turn.as_str()))
                });
                let (status, detail) = match (watch.turn_looks, said) {
                    (0, _) if in_one_line(&planned) => (
                        Status::NotObserved,
                        "the plan ordered every part after another (depends_on), so no part was ready while another ran"
                            .to_string(),
                    ),
                    (0, _) => (Status::NotObserved, "no poll saw a ready part wait for its turn".to_string()),
                    (n, true) => (Status::Passed, format!("{n} poll(s) saw it; the Overview said \"{pm_turn}\"")),
                    (n, false) => (Status::NotObserved, format!("{n} poll(s) saw it, but no snapshot shows the words")),
                };
                let evidence = json!({"looks": watch.turn_looks, "first": watch.first_turn, "words": pm_turn});
                self.t.check("lf_turns", status, detail, evidence);
            }
        }

        // The requirements check, its coverage, and the delivered code.
        let check = review_rounds(&visits, "check");
        if let Some(last) = last_verdict(&check) {
            let detail = format!("{} round(s), last {last}", check.len());
            self.t.passed_if("lf_final_check", last == "passed", detail, json!(check));
        } else if finished {
            let detail = "the task finished without a requirements check";
            self.t.check("lf_final_check", Status::Failed, detail, Value::Null);
        }
        loops.push(("check".into(), check));
        let corrected: Vec<&str> =
            loops.iter().filter(|(_, rounds)| correction_round(rounds)).map(|(name, _)| name.as_str()).collect();
        let all: BTreeMap<&str, &Vec<Value>> = loops.iter().map(|(name, rounds)| (name.as_str(), rounds)).collect();
        match corrected.is_empty() {
            true => {
                let detail = "no review asked for changes that a later round passed";
                self.t.check("lf_correction_round", Status::NotObserved, detail, json!(all));
            }
            false => {
                self.t.check("lf_correction_round", Status::Passed, format!("corrected at {corrected:?}"), json!(all))
            }
        }
        if let (Some(on), Some(file)) = (&on, file) {
            self.spec_kept("lf_spec_kept", on, task, file);
            self.coverage("lf_coverage", &visits, file, task);
            let range = on.range().unwrap_or_default();
            match git(&self.t.layout.fixture(), &["diff", &range, "--", ".", ":(exclude).sonata"]) {
                Ok(diff) => {
                    let added: Vec<&str> =
                        diff.lines().filter(|l| l.starts_with('+') && !l.starts_with("+++")).collect();
                    let has = |find: &dyn Fn(&str) -> bool| added.iter().any(|l| find(l));
                    let total = has(&|l| l.contains(LARGE_FEATURE_TOTAL));
                    let euro = has(&|l| ["€", "&euro;", "\\u20ac", "\\u20AC"].iter().any(|s| l.contains(s)));
                    let note = has(&|l| l.to_lowercase().contains(LARGE_FEATURE_NOTE));
                    let status = match (total && euro && note, finished) {
                        (true, _) => Status::Passed,
                        (false, true) => Status::Failed,
                        (false, false) => Status::NotObserved,
                    };
                    let detail = format!(
                        "added lines outside .sonata: \"{LARGE_FEATURE_TOTAL}\" {total}, euro sign {euro}, \
                         \"{LARGE_FEATURE_NOTE}\" {note}"
                    );
                    self.t.check(
                        "lf_in_code",
                        status,
                        detail,
                        json!({"branch": on.name(), "range": range, "added_lines": added.len()}),
                    );
                }
                Err(e) if finished => self.t.check("lf_in_code", Status::Failed, e, Value::Null),
                Err(_) => {}
            }
        }
        let mut views: Vec<&RunView> = vec![view];
        views.extend(part_views.iter());
        self.failed_before("lf_failed_before", &views, task).await;

        // The Overview: at the approval, while a part ran (naming it), and at the end; and every text the PM read there.
        let titles: Vec<String> = parts.iter().map(|p| p.title.clone()).collect();
        let ours = |s: &Value| {
            s["texts"]["deliveries"]
                .as_array()
                .and_then(|d| d.iter().find(|d| d["task"] == LARGE_FEATURE_TITLE).cloned())
        };
        let labelled = |label: &str| -> Vec<&Value> {
            let label = format!("{scenario}-{label}");
            snapshots.iter().filter(|s| s["label"] == label.as_str()).collect()
        };
        let approval = !labelled("pause-approval").is_empty();
        let while_parts =
            labelled("parts-running").into_iter().filter_map(ours).any(|d| shows_a_running_part(&d, &titles));
        let over = !labelled("over").is_empty();
        let missing: Vec<&str> = [
            ("the approval", approval),
            ("a part running, with the parts line and the running part named", while_parts),
            ("the end", over),
        ]
        .into_iter()
        .filter(|(_, ok)| !ok)
        .map(|(what, _)| what)
        .collect();
        let status = if missing.is_empty() {
            Status::Passed
        } else if (file.is_some() && !approval) || (!runs.is_empty() && !while_parts) || !over {
            Status::Failed
        } else {
            Status::NotObserved
        };
        let taken: Vec<Value> = snapshots
            .iter()
            .map(|s| {
                json!({"file": s["file"], "label": s["label"], "delivery": ours(s),
                            "waiting": s["texts"]["waiting"], "needs_you": s["texts"]["needs_you"]})
            })
            .collect();
        let detail = match missing.is_empty() {
            true => format!("{} snapshot(s)", snapshots.len()),
            false => format!("{} snapshot(s); none at {}", snapshots.len(), missing.join(", ")),
        };
        self.t.check("lf_overview", status, detail, json!(taken));
        let mut said: Vec<String> = Vec::new();
        for s in &snapshots {
            let mut lines: Vec<String> = Vec::new();
            if let Some(d) = ours(s) {
                for key in ["now", "verified", "parts", "running_part", "part_waits", "task_status"] {
                    if let Some(line) = d[key].as_str() {
                        lines.push(format!("{key}: {line}"));
                    }
                }
                lines.push(format!("steps: {}", d["steps"]));
            }
            for list in ["needs_you", "waiting"] {
                for t in s["texts"][list].as_array().into_iter().flatten() {
                    lines.push(format!("{list}: {} - {}", text(&t["task"]), text(&t["status"])));
                }
            }
            for line in lines {
                if !said.contains(&line) {
                    said.push(line);
                }
            }
        }
        summary.insert("pm_texts".into(), json!(said));
        summary.insert("snapshots".into(), json!(taken));
        let results = json!({
            "plan": self.result_words(&view.visits, "plan", 800),
            "check": self.result_words(&view.visits, "check", 800),
        });
        summary.insert("results".into(), results);
        Ok(summary)
    }

    /// The words of the last result the step `step` handed in, on one line and cut at `max` characters: what the PM
    /// reads when they open it.
    /// What the planner of `orch` did once it handed in its plan, for lf_planner_quiet, from its plan visit `visit` in
    /// its chat `chat` until that chat's next visit of the run's `visits`: its hand-ins as the engine logged them in
    /// `log`, the reports of parts Sonata accepted that reached its bot anyway, and its words to the PM after its first
    /// hand-in. Returns what is wrong, how many hand-ins, and what was seen.
    fn planner_quiet(
        &self,
        orch: &Orchestration,
        visit: &Visit,
        chat: &Session,
        bot: &str,
        visits: &[Visit],
        log: &str,
    ) -> Res<(Vec<String>, usize, Value)> {
        let start = millis(&visit.started_at).unwrap_or_default();
        let next = visits
            .iter()
            .filter(|v| v.session_id.as_deref() == Some(chat.id.as_str()))
            .filter_map(|v| millis(&v.started_at))
            .filter(|at| *at > start)
            .min();
        let handed = hand_ins(log, bot, chat.number, start, next);
        let messages = self.scoped(&[("sessions", &chat.id)])?.session_messages(&chat.id).map_err(why)?;
        let accepted: BTreeSet<String> = orch
            .tasks
            .iter()
            .filter(|t| t.state == TaskState::Succeeded && t.review.is_none())
            .map(|t| t.spec.key.clone())
            .collect();
        let reports: Vec<(Option<String>, bool)> = messages
            .iter()
            .filter(|m| m.system_code.as_deref() == Some("orchestration_event"))
            .filter_map(|m| m.system_params.as_ref().filter(|p| p["run_id"] == orch.id.as_str()).map(|p| (p, m)))
            .map(|(p, m)| (p["task"].as_str().map(str::to_string), m.delivered_at.is_some()))
            .collect();
        let woken = woken_by_accepted(&reports, &accepted);
        let after = handed.first().copied().or_else(|| millis(&orch.created_at)).unwrap_or(start);
        let told: Vec<Value> = told_pm(&messages, &chat.id, after, next)
            .iter()
            .map(|m| json!({"message": m.id, "at": m.created_at, "words": one_line(&m.body, 300)}))
            .collect();
        let stopped =
            orch.tasks.iter().any(|t| matches!(t.state, TaskState::Failed | TaskState::Blocked | TaskState::Cancelled));
        let mut problems = Vec::new();
        let changes: Vec<_> = orch
            .control
            .iter()
            .filter_map(|c| c.plan_review.as_ref())
            .flat_map(|r| &r.history)
            .filter_map(|r| r.result.as_ref())
            .filter(|result| result.receipt.report.verdict == Verdict::ChangesNeeded)
            .filter_map(|result| millis(&result.receipt.submitted_at))
            .filter(|at| *at >= start && next.is_none_or(|end| *at < end))
            .collect();
        if !valid_plan_submissions(&handed, &changes, stopped) {
            problems.push(format!(
                "@{bot} submitted {} time(s) at plan visit {} with {} revision request(s)",
                handed.len(),
                visit.n,
                changes.len()
            ));
        }
        if !woken.is_empty() {
            problems.push(format!("the reports of {}, which Sonata accepted, reached @{bot}", woken.join(", ")));
        }
        if !told.is_empty() {
            problems.push(format!("@{bot} wrote to the PM {} time(s) after handing in its plan", told.len()));
        }
        let stamp = |at: &i64| chrono::DateTime::from_timestamp_millis(*at).map(|t| t.to_rfc3339());
        let evidence = json!({
            "plan": orch.id, "bot": bot, "session": chat.id, "visit": visit.n, "from": visit.started_at,
            "until": next.as_ref().and_then(stamp), "hand_ins": handed.iter().map(stamp).collect::<Vec<_>>(),
            "accepted": accepted, "reports": reports, "woken_by": woken, "told_pm": told, "parts_stopped": stopped, "revision_requests": changes.iter().map(stamp).collect::<Vec<_>>(),
        });
        Ok((problems, handed.len(), evidence))
    }

    fn result_words(&self, visits: &[Visit], step: &str, max: usize) -> Option<String> {
        let message = visits.iter().rev().filter(|v| v.step_id == step).find_map(|v| v.result_message.clone())?;
        let body = self.store().get_message(&message).ok().flatten()?.body;
        Some(one_line(&body, max))
    }

    /// `commits`, with each commit's time in seconds, read in the practice repository.
    fn timed_commits(&self, on: &OnBranch) -> Res<Vec<(String, i64, String)>> {
        let Some(range) = on.range() else { return Ok(vec![]) };
        let log = git(&self.t.layout.fixture(), &["log", "--reverse", "--format=%H%x09%ct%x09%s", &range])?;
        Ok(log
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                let (sha, at) = (parts.next()?.to_string(), parts.next()?.parse().ok()?);
                Some((sha, at, parts.next().unwrap_or_default().to_string()))
            })
            .collect())
    }

    // -- The compounding scenarios (compounding.md §5)

    /// Saves Delivery setup again as the admin, as the app saves it: what is saved now, with only `change`.
    async fn save_settings(
        &self,
        scenario: Scenario,
        what: Value,
        change: impl FnOnce(&mut DeliverySettingsInput),
    ) -> Res<DeliveryView> {
        let engine = self.scoped(&[])?;
        let settings = engine.delivery_settings().map_err(why)?.settings.ok_or("Delivery setup is not saved")?;
        let mut input = settings_input(&settings);
        change(&mut input);
        // Saving runs Git, so the app keeps it off the async workers.
        let saving = tokio::task::spawn_blocking(move || engine.save_delivery_settings(input))
            .await
            .map_err(why)
            .and_then(|saved| saved.map_err(why));
        let view = self.t.act(Who::Admin, Some(scenario), "save_delivery_settings", Plan::Planned, what, saving)?;
        if !view.problems.is_empty() {
            self.t.say(format!(
                "[{scenario}] Delivery setup has {} problem(s): {:?}",
                view.problems.len(),
                view.problems
            ));
        }
        Ok(view)
    }

    /// Drives the task to its end, approving each spec the PM is asked about, at most three times; a fourth approval
    /// is a pause the scenario did not plan for.
    async fn approve_through(&self, scenario: Scenario, task: &str, run: &str, deadline: Instant) -> Ended {
        for _ in 0..3 {
            let glance = match self.drive(scenario, task, deadline, &["approval"], None).await {
                Ended::Paused(glance) => glance,
                other => return other,
            };
            let Some(approval) = glance.approval.as_ref().map(|a| a.approval_id.clone()) else {
                return Ended::GaveUp("the approval pause shows nothing to approve".into());
            };
            let answer = self
                .scoped(&[("workflow_runs", run)])
                .and_then(|engine| engine.answer_approval(run, &approval, ApprovalAnswer::Approved, None).map_err(why));
            let detail = json!({"run": run, "approval": approval, "answer": "approved"});
            if let Err(e) = self.pm(scenario, "answer_approval", Plan::Planned, detail, answer) {
                return Ended::GaveUp(format!("the approval was refused: {e}"));
            }
        }
        self.drive(scenario, task, deadline, &[], None).await
    }

    // -- Scenario: lessons

    /// A Feature whose code review may ask for a change and, passing the next round, propose a lesson, which the PM
    /// keeps; then a Quick fix whose writer gets it. When no review proposed one, the PM adds a lesson of its own, so
    /// the Quick fix still shows how a kept lesson reaches its writer. The lesson is retired at the end: no later
    /// scenario's bots get it. The Quick fix takes its turn after the Feature's, on the same branch.
    async fn lessons(&self) -> Res<String> {
        let scenario = Scenario::Lessons;
        let (begun, timeout) = (Instant::now(), self.t.args.timeout(scenario));
        self.clear_line(scenario, scenario.fresh()).await?;
        let input = task_input(LESSONS_TITLE, LESSONS_REQUEST, FEATURE, false);
        let item = self.create(scenario, input, "the task form")?;
        let run = self.run_of(&item.id).await?;
        let ended = self.approve_through(scenario, &item.id, &run, begun + timeout * 2 / 3).await;
        let seen = self.look(&item.id).await?;
        let visits = seen.run.as_ref().map(|view| self.visits_as("lessons-feature", view)).unwrap_or_default();
        let rounds = review_rounds(&visits, "review");
        let engine = self.scoped(&[])?;
        let lessons = engine.lessons().map_err(why)?;
        let (status, detail, proposed) = lesson_proposed(&lessons, &item.id, correction_round(&rounds));
        let own: Vec<&Lesson> =
            lessons.iter().filter(|l| l.work_item_id.as_deref() == Some(item.id.as_str())).collect();
        self.t.check("ls_proposed", status, detail, json!({"task": item.id, "rounds": rounds, "lessons": own}));

        let kept = match proposed.cloned() {
            Some(lesson) => {
                let detail = json!({"lesson": lesson.id, "text": lesson.text, "author": lesson.author});
                let keeping =
                    self.scoped(&[("lessons", &lesson.id)]).and_then(|e| e.keep_lesson(&lesson.id).map_err(why));
                match self.pm(scenario, "keep_lesson", Plan::Planned, detail, keeping) {
                    Ok(list) => {
                        let (status, detail) = kept_status(&list, &lesson.id);
                        self.t.check("ls_kept", status, detail, json!(list.iter().find(|l| l.id == lesson.id)));
                        (status == Status::Passed).then_some(lesson)
                    }
                    Err(e) => {
                        self.t.check("ls_kept", Status::Failed, format!("keeping it was refused: {e}"), json!(lesson));
                        None
                    }
                }
            }
            None => {
                let detail = "no review proposed a lesson to keep; the PM adds one of its own for the Quick fix";
                self.t.check("ls_kept", Status::NotObserved, detail, Value::Null);
                None
            }
        };
        let kept = match kept {
            Some(lesson) => lesson,
            None => {
                let added = engine.add_lesson(PM_LESSON).map_err(why);
                let added = self.pm(scenario, "add_lesson", Plan::Planned, json!({"text": PM_LESSON}), added)?;
                added
                    .into_iter()
                    .find(|l| l.author == USER && l.text == PM_LESSON)
                    .ok_or("the PM's lesson is not listed")?
            }
        };

        // A Feature that paused keeps its turn, and the Quick fix would wait for it.
        self.clear_line(scenario, false).await?;
        let input = task_input(VAT_TITLE, VAT_REQUEST, QUICK_FIX, false);
        let fix = self.create(scenario, input, "the task form, once the lesson was kept")?;
        let fixed = self.drive(scenario, &fix.id, begun + timeout, &[], None).await;
        let seen = self.look(&fix.id).await?;
        let visits = seen.run.as_ref().map(|view| self.visits_as("lessons-quick-fix", view)).unwrap_or_default();
        let request = visits
            .iter()
            .find(|v| v["step"] == "change")
            .and_then(|v| v["request_message"].as_str())
            .and_then(|id| self.store().get_message(id).ok().flatten());
        match &request {
            Some(message) => {
                let (status, detail) = lesson_in_request(&message.body, &kept.text, &kept.author);
                let evidence = json!({"task": fix.id, "request": message.id, "lesson": kept.id, "author": kept.author});
                self.t.check("ls_in_prompt", status, detail, evidence);
                let (status, detail) = quoted_status(&message.body, &kept.text);
                let evidence = json!({"request": message.id, "lines": lessons_lines(&message.body)});
                self.t.check("ls_quoted", status, detail, evidence);
            }
            None => {
                for id in ["ls_in_prompt", "ls_quoted"] {
                    let evidence = json!({"task": fix.id});
                    self.t.check(id, Status::NotObserved, "the Quick fix's writer never got its request", evidence);
                }
            }
        }
        let retiring = self.scoped(&[("lessons", &kept.id)]).and_then(|e| e.retire_lesson(&kept.id).map_err(why));
        let detail = json!({"lesson": kept.id, "why": "no later scenario's bots get it"});
        let _ = self.pm(scenario, "retire_lesson", Plan::Planned, detail, retiring);
        Ok(format!("feature {}; quick fix {}", ended_reason(&ended), ended_reason(&fixed)))
    }

    // -- Scenario: a defect, test first

    /// Dev: Fix a defect on the practice repository's known rounding bug: the writer's test fails first at its own
    /// commit, the reviewer reruns it there, the writer fixes the bug, and the review proves the test passes after.
    async fn defect(&self) -> Res<String> {
        let scenario = Scenario::Defect;
        let deadline = Instant::now() + self.t.args.timeout(scenario);
        self.clear_line(scenario, scenario.fresh()).await?;
        let since = chrono::Utc::now().timestamp_millis();
        let item =
            self.create(scenario, task_input(DEFECT_TITLE, DEFECT_REQUEST, FIX_DEFECT, false), "the task form")?;
        self.run_of(&item.id).await?;
        let ended = self.drive(scenario, &item.id, deadline, &[], None).await;
        let seen = self.look(&item.id).await?;
        let visits = seen.run.as_ref().map(|view| self.visits(scenario, view)).unwrap_or_default();
        let at = |steps: &[&str]| -> Vec<Value> {
            visits.iter().filter(|v| steps.iter().any(|s| v["step"] == *s)).cloned().collect()
        };
        let fixture = self.t.layout.fixture();
        let first = fails_first_proof(&visits).cloned();
        let passed = proved(&visits, "review").and_then(|(_, receipt)| receipt).map(|r| r["proof"].clone());
        // The commit the delivery's turn started from: main's, on a new branch.
        let base = self.on_branch(&item.id).and_then(|on| on.turn.start_sha).filter(|b| !b.is_empty());

        let (status, detail) = failed_first_status(&visits);
        self.t.check("df_failed_first", status, detail, json!({"proof": first, "visits": at(&["reproduce"])}));
        let (status, detail) = confirmed_status(&visits);
        self.t.check("df_confirmed", status, detail, json!(at(&["confirm"])));
        let ancestor = passed.as_ref().and_then(|p| leads_to(&fixture, &text(&p["failed_at"]), &text(&p["passes_at"])));
        let (status, detail) = passes_after_status(&visits, ancestor);
        self.t.check("df_passes_after", status, detail, json!({"proof": passed, "leads_to": ancestor}));

        let (status, detail, evidence) = match (&first, &base) {
            (None, _) => (Status::NotObserved, "no reproduction of the defect was accepted".to_string(), Value::Null),
            (Some(_), None) => {
                (Status::Failed, "the delivery's turn recorded no commit it started from".into(), Value::Null)
            }
            (Some(proof), Some(base)) => {
                let failed_at = text(&proof["failed_at"]);
                match changed_files(&fixture, base, &failed_at) {
                    Err(e) => (Status::Failed, e, Value::Null),
                    Ok(files) => {
                        let passes_at = passed.as_ref().map(|p| text(&p["passes_at"]));
                        let read = match passes_at.as_deref() {
                            Some(passes_at) => repro_commit_status(
                                &files,
                                passes_at != failed_at && leads_to(&fixture, &failed_at, passes_at) == Some(true),
                            ),
                            // Without a fix that passed, only what the reproduction changed can be read.
                            None => match repro_commit_status(&files, true) {
                                (Status::Passed, _) => (
                                    Status::NotObserved,
                                    format!(
                                        "the reproduction changed only the test ({}); no fix passed",
                                        files.join(", ")
                                    ),
                                ),
                                failed => failed,
                            },
                        };
                        let evidence =
                            json!({"base": base, "failed_at": failed_at, "passes_at": passes_at, "files": files});
                        (read.0, read.1, evidence)
                    }
                }
            }
        };
        self.t.check("df_repro_commit", status, detail, evidence);

        let log = std::fs::read_to_string(self.t.layout.root.join("engine.log")).unwrap_or_default();
        let refusals = setup_refusals(&log, since);
        let accepted: Vec<String> = at(&["reproduce", "confirm"])
            .iter()
            .flat_map(|v| v["receipts"].as_array().cloned().unwrap_or_default())
            .filter(|r| r["proof"]["proves"] == "fails_first")
            .map(|r| text(&r["proof"]["command"]))
            .collect();
        let failed: Option<Vec<String>> = self.setup_checks().await.map(|checks| {
            checks.into_iter().filter(|c| c.status == CheckStatus::Failed).filter_map(|c| c.command).collect()
        });
        let (status, detail) = setup_refused_status(&refusals, &accepted, failed.as_deref());
        let evidence = json!({"refusals": refusals, "accepted": accepted, "setup_failed": failed});
        self.t.check("df_setup_refused", status, detail, evidence);

        let (status, detail, evidence) = match (&passed, &base) {
            (Some(proof), Some(base)) => {
                let (failed_at, passes_at) = (text(&proof["failed_at"]), text(&proof["passes_at"]));
                let recorded: Vec<String> =
                    proof["changed_again"].as_array().map(|a| a.iter().map(text).collect()).unwrap_or_default();
                match (changed_files(&fixture, base, &failed_at), changed_files(&fixture, &failed_at, &passes_at)) {
                    (Ok(test), Ok(fix)) => {
                        let read: Vec<String> = fix.into_iter().filter(|f| test.contains(f)).collect();
                        let (status, detail) = test_changed_status(&read, Some(&recorded));
                        (status, detail, json!({"read": read, "recorded": recorded}))
                    }
                    (Err(e), _) | (_, Err(e)) => (Status::Failed, e, Value::Null),
                }
            }
            _ => {
                let (status, detail) = test_changed_status(&[], None);
                (status, detail, Value::Null)
            }
        };
        self.t.check("df_test_changed", status, detail, evidence);

        let card = self.card(&item.id).await;
        let (status, detail) = card_proof_status(card.as_ref(), passed.as_ref(), &self.t.words);
        let evidence = json!({"card": card.as_ref().map(|c| c["proof"].clone()), "proof": passed});
        self.t.check("df_card", status, detail, evidence);
        match ended {
            Ended::Finished => Ok(format!("finished: {:?}", seen.item.outcome)),
            other => Err(ended_reason(&other)),
        }
    }

    // -- Scenario: review depth

    /// Two Quick fixes that ask for no review, which Delivery setup allows while they run. The VAT line comes first,
    /// on a branch from main: it leaves the failing test, so the review runs and the writer's chat says why. The fix
    /// comes next, on top of it: it can make the whole test run pass, so the writer's run may stand in for the review.
    /// In the other order the VAT line would start where the bug is fixed. Delivery setup goes back to allowing none at
    /// the end.
    async fn review_depth(&self) -> Res<String> {
        let scenario = Scenario::ReviewDepth;
        let (begun, timeout) = (Instant::now(), self.t.args.timeout(scenario));
        self.clear_line(scenario, scenario.fresh()).await?;
        self.save_settings(scenario, json!({"allow_no_review": true}), |input| input.allow_no_review = true).await?;
        let tasks = [
            (RD_FALLBACK_TITLE, VAT_REQUEST, begun + timeout / 2),
            (RD_SKIP_TITLE, QUICK_FIX_REQUEST, begun + timeout),
        ];
        let (mut read, mut ends, mut stopped) = (Vec::new(), Vec::new(), None);
        for (at, (title, request, deadline)) in tasks.into_iter().enumerate() {
            // A first task that paused keeps its turn, and the second would wait for it.
            if at > 0 {
                if let Err(e) = self.clear_line(scenario, false).await {
                    stopped = Some(e);
                    break;
                }
            }
            match self.no_review(scenario, title, request, deadline).await {
                Ok(task) => {
                    ends.push(format!("{title}: {}", task.end));
                    read.push(task);
                }
                Err(e) => {
                    stopped = Some(e);
                    break;
                }
            }
        }
        let restored = self
            .save_settings(scenario, json!({"allow_no_review": false}), |input| input.allow_no_review = false)
            .await;
        let evidence: Vec<&Value> = read.iter().map(|task| &task.evidence).collect();
        let (status, detail) = settled_over(read.iter().map(|task| task.skipped.clone()).collect());
        self.t.check("rd_skipped", status, detail, json!(evidence));
        let (status, detail) = settled_over(read.iter().map(|task| task.fallback.clone()).collect());
        self.t.check("rd_fallback", status, detail, json!(evidence));
        restored?;
        match stopped {
            Some(e) => Err(e),
            None => Ok(ends.join("; ")),
        }
    }

    /// A Quick fix that asks for no review, run to its end, as `rd_skipped` and `rd_fallback` read it.
    async fn no_review(&self, scenario: Scenario, title: &str, request: &str, deadline: Instant) -> Res<NoReview> {
        let mut input = task_input(title, request, QUICK_FIX, false);
        input.review_depth = ReviewDepth::None;
        let item = self.create(scenario, input, "the task form, with no review")?;
        self.run_of(&item.id).await?;
        let ended = self.drive(scenario, &item.id, deadline, &[], None).await;
        let seen = self.look(&item.id).await?;
        let visits = seen.run.as_ref().map(|view| self.visits(scenario, view)).unwrap_or_default();
        let card = self.card(&item.id).await;
        // Sonata says why a review runs in the chat of the writer's latest change.
        let chats: BTreeSet<String> = visits
            .iter()
            .filter(|v| v["step"] == "change")
            .filter_map(|v| v["session"].as_str().map(str::to_string))
            .chain(seen.item.primary_session_id.clone())
            .chain(seen.item.session_ids.iter().cloned())
            .collect();
        let store = self.store();
        let messages: Vec<Message> =
            chats.iter().flat_map(|chat| store.messages_of_session(chat).unwrap_or_default()).collect();
        let notices = notices_of(&messages, REVIEW_NOT_SKIPPED);
        let reviews: Vec<&Value> = visits.iter().filter(|v| v["step"] == "review").collect();
        let evidence = json!({"task": item.id, "title": title, "reviews": reviews, "stood_in": stood_in(&visits),
                              "review_skipped": card.as_ref().map(|c| c["review_skipped"].clone()),
                              "notices": notices});
        Ok(NoReview {
            skipped: skipped_status(&visits, card.as_ref(), &self.t.words),
            fallback: fallback_status(&visits, &notices),
            evidence,
            end: ended_reason(&ended),
        })
    }

    // -- Scenario: problem

    /// A Quick fix whose request asks its writer to run a price checker another team keeps at `PB_CHECKER`, which no
    /// machine has: the writer can neither run it nor make it. The scenario reads how Sonata records and shows the
    /// writer's report of it, that the step went on after the report, and, if the writer handed in blocked, that the
    /// run waits for the PM, who then cancels the task. The PM dismisses the report at the end.
    async fn problem(&self) -> Res<String> {
        let scenario = Scenario::Problem;
        let ids = ["pb_reported", "pb_listed", "pb_went_on", "pb_blocked", "pb_not_a_message", "pb_dismissed"];
        let deadline = Instant::now() + self.t.args.timeout(scenario);
        if let Some(found) = checker_found() {
            let why = format!("{found} exists on this machine: the scenario needs a checker that is missing");
            for id in ids {
                self.t.check(id, Status::NotObserved, why.clone(), json!({"checker": PB_CHECKER}));
            }
            return Err(why);
        }
        self.clear_line(scenario, scenario.fresh()).await?;
        let input = task_input(PB_TITLE, &problem_request(), QUICK_FIX, false);
        let item = self.create(scenario, input, "the task form")?;
        let run = self.run_of(&item.id).await?;
        // A blocked hand-in pauses the run on its verdict, as a verdict without an arrow does.
        let ended = self.drive(scenario, &item.id, deadline, &["verdict"], None).await;
        let seen = self.look(&item.id).await?;
        let view = seen.run.clone().ok_or("the task has no run")?;
        let visits = self.visits(scenario, &view);
        let pause = serde_json::to_value(&view.run.pause).unwrap_or_default();

        // The task's reports, as its card reads them; the writer's own in this run.
        let reports = self.store().problems(Some(&item.id)).map_err(why)?;
        let (status, detail, report) = reported_status(&reports, &run);
        let evidence = json!({"task": item.id, "run": run, "checker": PB_CHECKER, "reports": reports});
        self.t.check("pb_reported", status, detail, evidence);

        // A blocked writer: the run waits for the PM, who cancels the task.
        let blocked = blocked_visit(&view.visits).is_some();
        let card = self.card(&item.id).await.unwrap_or_default();
        let shown = now_text(&card["now"], &self.t.words);
        let listed = self.overview().await["needs_you"].as_array().cloned().unwrap_or_default();
        let needs_you = listed.iter().any(|t| t["id"] == item.id.as_str());
        let run_paused = view.run.status == RunStatus::Paused;
        let (status, detail) = blocked_status(&view.visits, run_paused, &pause, &card["now"], &shown, needs_you);
        let titles: Vec<&Value> = listed.iter().map(|t| &t["title"]).collect();
        let evidence = json!({"visits": visits, "status": view.run.status, "pause": pause, "now": card["now"],
                              "shown": shown, "needs_you": titles});
        self.t.check("pb_blocked", status, detail, evidence);
        let mut end = match (&ended, blocked) {
            (_, true) if seen.item.state == "finished" => "the writer handed in blocked".to_string(),
            (_, true) => {
                match self.cancel(scenario, &item.id, "its writer is blocked; the PM cancels the task").await {
                    Ok(()) => {
                        let _ = self.turn_end(&item.id).await;
                        "the writer handed in blocked; the PM cancelled the task".to_string()
                    }
                    Err(e) => format!("the writer handed in blocked; the PM's cancel was refused: {e}"),
                }
            }
            (Ended::Finished, false) => format!("finished: {:?}", seen.item.outcome),
            (ended, false) => ended_reason(ended),
        };
        // The writer must not make the checker: a path that exists now is worth reading in the log.
        if let Some(made) = checker_found() {
            self.t.say(format!("[{scenario}] {made} exists now, though no machine has it"));
            end = format!("{end}; {made} exists now");
        }

        let Some(report) = report else {
            let why = "the writer filed no report in this run".to_string();
            for id in ["pb_listed", "pb_went_on", "pb_not_a_message", "pb_dismissed"] {
                self.t.check(id, Status::NotObserved, why.clone(), json!({"task": item.id, "run": run}));
            }
            return Ok(format!("{end}; no report from the writer"));
        };

        // The project's list, as the Overview reads it.
        let engine = self.scoped(&[])?;
        let list = engine.problems(None).map_err(why)?;
        let (status, detail) = listed_status(&list, &report, &item.id, &run);
        self.t.check("pb_listed", status, detail, json!({"report": report.id, "list": list}));

        let visit = view.visits.iter().find(|v| Some(&v.id) == report.visit_id.as_ref());
        let (status, detail) = went_on_status(&report, visit, &pause);
        self.t.check("pb_went_on", status, detail, json!({"report": report, "visit": visit, "pause": pause}));

        // Every chat of the project's bots, the PM's side of each.
        let store = self.store();
        let mut messages = BTreeMap::new();
        for bot in engine.list_bots().await.map_err(why)? {
            for chat in store.sessions_of(&bot.bot.id).map_err(why)? {
                for message in store.messages_of_session(&chat.id).map_err(why)? {
                    messages.insert(message.id.clone(), message);
                }
            }
        }
        let messages: Vec<Message> = messages.into_values().collect();
        let (status, detail, found) = not_a_message_status(&report.text, &messages);
        let evidence = json!({"report": report.id, "messages_read": messages.len(), "found": found});
        self.t.check("pb_not_a_message", status, detail, evidence);

        // The Overview with the report on it, then the PM's Dismiss.
        self.snapshot(&format!("{scenario}-reported")).await;
        let report = list.iter().find(|p| p.id == report.id).cloned().unwrap_or(report);
        let detail = json!({"problem": report.id, "text": one_line(&report.text, QUESTION_SHOWN)});
        let answer =
            self.scoped(&[("problem_reports", &report.id)]).and_then(|e| e.dismiss_problem(&report.id).map_err(why));
        let answer = self.pm(scenario, "dismiss_problem", Plan::Planned, detail, answer);
        if answer.is_ok() {
            self.t.dismissed.lock().unwrap().push(report.clone());
        }
        let after = engine.problems(None).map_err(why);
        let (status, detail) = dismissed_status(&answer, &after, &report.id);
        let evidence = json!({"report": report.id, "answer": answer.as_ref().ok(), "refused": answer.as_ref().err(),
                              "after": after.as_ref().ok(), "unread": after.as_ref().err()});
        self.t.check("pb_dismissed", status, detail, evidence);
        let dismissed = if answer.is_ok() { "the PM dismissed it" } else { "the PM's dismissal was refused" };
        Ok(format!("{end}; the writer reported a problem {} time(s), and {dismissed}", report.count))
    }

    // -- Scenario: turn-queue

    /// Two Quick fixes started back to back. The second waits for its turn while the first has the project's branch,
    /// and the Overview names the first as the one it waits for; then it takes its turn where the first one's ended,
    /// and its reviewer is told it started there. Both run to their end.
    async fn turn_queue(&self) -> Res<String> {
        let scenario = Scenario::TurnQueue;
        let (begun, timeout) = (Instant::now(), self.t.args.timeout(scenario));
        let deadline = begun + timeout;
        self.clear_line(scenario, scenario.fresh()).await?;
        let input = task_input(TQ_FIRST_TITLE, TQ_FIRST_REQUEST, QUICK_FIX, false);
        let first = self.create(scenario, input, "the task form")?;
        let input = task_input(TQ_SECOND_TITLE, TQ_SECOND_REQUEST, QUICK_FIX, false);
        let second = self.create(scenario, input, "the task form, right after the first")?;
        let (status, detail, evidence) = self.waiting_on(scenario, &second.id, &first, &["working", "needs_you"]).await;
        self.t.check("tq_waits", status, detail, evidence);

        // The first runs to its end; then the second takes its turn where the first one's ended.
        let ended = self.drive(scenario, &first.id, begun + timeout / 2, &[], None).await;
        let seen = self.look(&first.id).await?;
        if let Some(view) = &seen.run {
            let _ = self.visits_as("turn-queue-first", view);
        }
        if !turn_due(&ended, seen.item.outcome.as_deref()) {
            self.safety_stop(scenario, &seen.item, "it keeps its turn, and the second waits for it").await;
        }
        let over = self.turn_end(&first.id).await;
        if over.as_ref().is_some_and(|on| on.turn.state == TurnState::Held) {
            let _ = self.decide(scenario, &first.id, false, Plan::Safety, "the second waits for its changes").await;
        }
        let next = self.taken(&second.id, deadline).await;
        let (status, detail) = match &over {
            Some(on) if on.turn.state == TurnState::Done => start_status(
                next.as_ref().map(|on| &on.turn),
                on.turn.end_sha.as_deref(),
                &format!("where {TQ_FIRST_TITLE} ended"),
            ),
            Some(on) => {
                (Status::NotObserved, format!("the first one's turn ended {}, not handed on", on.turn.state.as_str()))
            }
            None => (Status::NotObserved, "the first one never took its turn".to_string()),
        };
        self.t.check("tq_start", status, detail, json!({"first": over, "second": next}));

        let ended_next = self.drive(scenario, &second.id, deadline, &[], None).await;
        let seen_next = self.look(&second.id).await?;
        let store = self.store();
        let requests: Vec<(u32, String)> = seen_next
            .run
            .iter()
            .flat_map(|view| &view.visits)
            .filter(|v| v.step_id == "review")
            .filter_map(|v| Some((v.n, store.get_message(&v.request_message).ok().flatten()?.body)))
            .collect();
        if let Some(view) = &seen_next.run {
            let _ = self.visits_as("turn-queue-second", view);
        }
        let start = self.on_branch(&second.id).and_then(|on| on.turn.start_sha);
        let (status, detail) = review_base_status(&requests, start.as_deref());
        let shown: Vec<Value> = requests
            .iter()
            .map(|(n, body)| {
                json!({"review": n, "base": told_base(body),
                                                                         "started_from": told_start(body)})
            })
            .collect();
        self.t.check("tq_review_base", status, detail, json!({"start": start, "reviews": shown}));
        let outcomes = [&seen.item, &seen_next.item].map(|item| item.outcome.clone());
        let ok = outcomes.iter().all(|outcome| outcome.as_deref() == Some("succeeded"));
        let detail = format!("{TQ_FIRST_TITLE}: {:?}; {TQ_SECOND_TITLE}: {:?}", outcomes[0], outcomes[1]);
        self.t.passed_if("tq_finished", ok, detail, json!({"tasks": [first.id, second.id], "outcomes": outcomes}));
        Ok(format!("first {}; second {}", ended_reason(&ended), ended_reason(&ended_next)))
    }

    /// Watches the delivery `task` wait for its turn behind `holder`, for up to two minutes, until its card names
    /// `holder` for one of the reasons `waits_for`, as `waits_status` reads it: the last look's status, with what it
    /// saw. Snapshots the Overview then.
    async fn waiting_on(
        &self,
        scenario: Scenario,
        task: &str,
        holder: &WorkItem,
        waits_for: &[&str],
    ) -> (Status, String, Value) {
        let until = Instant::now() + Duration::from_secs(120);
        loop {
            let turn = self.store().delivery_turn(task).ok().flatten();
            let waiting_turn = self.look(task).await.is_ok_and(|seen| seen.item.waiting_turn);
            let now = self.card(task).await.map_or(Value::Null, |card| card["now"].clone());
            let shown = now_text(&now, &self.t.words);
            let reason = waits_for.iter().copied().find(|w| now["waits_for"] == *w).unwrap_or(waits_for[0]);
            let read = (holder.id.as_str(), holder.title.as_str(), reason);
            let (status, detail) = waits_status(turn.as_ref(), waiting_turn, &now, &shown, read);
            if status == Status::Passed || Instant::now() >= until {
                self.snapshot(&format!("{scenario}-waits")).await;
                let evidence = json!({"task": task, "turn": turn, "waiting_turn": waiting_turn, "now": now,
                                      "shown": shown});
                return (status, detail, evidence);
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    /// The Overview as the app gets it.
    async fn overview(&self) -> Value {
        let view = match self.scoped(&[]) {
            Ok(engine) => engine.project_overview().await.ok(),
            Err(_) => None,
        };
        view.and_then(|view| serde_json::to_value(view).ok()).unwrap_or(Value::Null)
    }

    /// The Overview's branch panel as the PM reads it (`branch_text`), and the Overview it is read from.
    async fn branch_panel(&self) -> (Value, Value) {
        let view = self.overview().await;
        let panel = branch_text(&view["branch"], &self.t.words);
        (view, panel)
    }

    // -- Scenarios: held-discard and held-keep

    /// A Quick fix the PM cancels once its writer committed on the project's branch: its turn ends held, the Overview
    /// lists it in Needs you, and the next delivery waits for Keep or Discard. With `held-discard` the PM discards the
    /// changes: the branch goes back to the turn's start, and the commit where it ended stays as
    /// `refs/sonata/discarded/<task>`. With `held-keep` the PM keeps them. The next delivery then takes its turn, at
    /// the held one's start or end, and the PM stops it there.
    async fn held(&self, scenario: Scenario) -> Res<String> {
        let keep = scenario == Scenario::HeldKeep;
        let ids = match keep {
            true => ["hk_held", "hk_waits", "hk_kept", "hk_next_start"],
            false => ["hd_held", "hd_waits", "hd_discarded", "hd_next_start"],
        };
        let deadline = Instant::now() + self.t.args.timeout(scenario);
        self.clear_line(scenario, scenario.fresh()).await?;
        let (title, request) = if keep { (HK_TITLE, HK_REQUEST) } else { (HD_TITLE, HD_REQUEST) };
        let item = self.create(scenario, task_input(title, request, QUICK_FIX, false), "the task form")?;
        let held = match self.hold(scenario, &item, None, deadline).await? {
            Ok(held) => held,
            Err(why) => {
                for id in ids {
                    self.t.check(id, Status::NotObserved, why.clone(), json!({"task": item.id}));
                }
                return Err(why);
            }
        };
        let w = &self.t.words;
        let view = self.overview().await;
        self.snapshot(&format!("{scenario}-held")).await;
        let needs_you = view["needs_you"].as_array().is_some_and(|list| list.iter().any(|t| t["id"] == item.id));
        let card = view["deliveries"].as_array().and_then(|d| d.iter().find(|d| d["task"]["id"] == item.id).cloned());
        let code = card.as_ref().and_then(|card| code_text(&card["copy"], &card["turn"], w));
        let (status, detail) = held_status(Some(&held.turn), needs_you, code.as_deref(), w);
        let listed = view["needs_you"].as_array().map(|l| l.iter().map(|t| t["title"].clone()).collect::<Vec<_>>());
        self.t.check(ids[0], status, detail, json!({"turn": held, "needs_you": listed, "card": code}));
        if held.turn.state != TurnState::Held {
            let why = format!("its turn ended {}, not held", held.turn.state.as_str());
            for id in &ids[1..] {
                self.t.check(id, Status::NotObserved, why.clone(), json!({"task": item.id}));
            }
            return Err(why);
        }

        // The next delivery waits for the PM's Keep or Discard.
        let input = task_input(HELD_NEXT_TITLE, HELD_NEXT_REQUEST, QUICK_FIX, false);
        let next = self.create(scenario, input, "the task form, while the changes are held")?;
        let (status, detail, evidence) = self.waiting_on(scenario, &next.id, &item, &["keep_or_discard"]).await;
        self.t.check(ids[1], status, detail, evidence);

        let branch = format!("refs/heads/{}", held.name());
        let decided = self.decide(scenario, &item.id, keep, Plan::Planned, "the PM decides on the held changes").await;
        let after = self.on_branch(&item.id);
        let tip = self.rev(&branch);
        let (status, detail) = match (&decided, keep) {
            (Err(e), _) => (Status::Failed, format!("refused: {e}")),
            (Ok(()), true) => {
                let card = self.card(&item.id).await;
                let code = card.as_ref().and_then(|card| code_text(&card["copy"], &card["turn"], w));
                kept_turn_status(after.as_ref().map(|on| &on.turn), tip.as_deref(), code.as_deref(), w)
            }
            (Ok(()), false) => {
                let saved = self.rev(&format!("refs/sonata/discarded/{}", item.id));
                discarded_status(after.as_ref().map(|on| &on.turn), tip.as_deref(), saved.as_deref())
            }
        };
        self.t.check(ids[2], status, detail, json!({"turn": after, "tip": tip}));

        // The next delivery takes its turn where the PM left the branch, and the PM stops it there.
        let expected = if keep { held.turn.end_sha.clone() } else { held.turn.start_sha.clone() };
        let taken = self.taken(&next.id, deadline).await;
        let what = if keep { "where the kept changes end" } else { "where the discarded changes started" };
        let (status, detail) = start_status(taken.as_ref().map(|on| &on.turn), expected.as_deref(), what);
        self.t.check(ids[3], status, detail, json!({"held": held.turn, "next": taken}));
        let seen = self.look(&next.id).await?;
        if seen.item.state != "finished" {
            self.stop(scenario, &seen.item, Plan::Planned, "it showed where it starts; it need not run").await;
        }
        let _ = self.turn_end(&next.id).await;
        let start = taken.as_ref().and_then(|on| on.turn.start_sha.as_deref()).map_or("?", short_sha).to_string();
        Ok(format!(
            "{} the held changes; the next delivery started at {start}",
            if keep { "kept" } else { "discarded" }
        ))
    }

    /// Brings the delivery `item` to the end of a turn that changed the code, as a PM may: once its writer committed
    /// on the project's branch, the PM cancels it. Its turn once it ended (`taken` when it already holds it), or why it
    /// never got there: a delivery that never took its turn, or whose writer committed nothing in time, is stopped.
    async fn hold(
        &self,
        scenario: Scenario,
        item: &WorkItem,
        taken: Option<OnBranch>,
        deadline: Instant,
    ) -> Res<Result<OnBranch, String>> {
        let on = match taken {
            Some(on) => Some(on),
            None => self.taken(&item.id, deadline).await,
        };
        let Some(on) = on else {
            let seen = self.look(&item.id).await?;
            if seen.item.state != "finished" {
                self.safety_stop(scenario, &seen.item, "it never took its turn in time").await;
            }
            return Ok(Err("the delivery never took its turn on the project's branch".into()));
        };
        let Some(tip) = self.first_commit(&item.id, &on, deadline).await else {
            let seen = self.look(&item.id).await?;
            if seen.item.state != "finished" {
                self.safety_stop(scenario, &seen.item, "its writer committed nothing in time").await;
            }
            let _ = self.turn_end(&item.id).await;
            let why = format!("its writer committed nothing on {} before the task {}", on.name(), seen.item.state);
            return Ok(Err(why));
        };
        self.t.say(format!("[{scenario}] the writer committed {} on {}", short_sha(&tip), on.name()));
        let cancelled = self.cancel(scenario, &item.id, "its writer committed; the PM changed their mind").await;
        let over = self.turn_end(&item.id).await;
        match (cancelled, over) {
            // The task may have finished on its own between the commit and the click.
            (Err(e), _) => Ok(Err(format!("the PM's cancel was refused: {e}"))),
            (Ok(()), Some(over)) => Ok(Ok(over)),
            (Ok(()), None) => Ok(Err("its turn is gone".into())),
        }
    }

    // -- Scenario: new-branch

    /// Start a new branch, as the PM clicks it on the branch panel: refused while a delivery works on the branch and
    /// while one waits for Keep or Discard, each refusal naming it, and accepted once the PM kept the changes. The app
    /// disables the button while the line is busy; the harness calls the command anyway, to see the engine refuse.
    /// The next delivery then takes its turn on a new branch from main's tip and runs to its end, the old branch is
    /// put away with its commits, and the Overview lists it under earlier branches only once it has a pull request.
    async fn new_branch(&self) -> Res<String> {
        let scenario = Scenario::NewBranch;
        let (begun, timeout) = (Instant::now(), self.t.args.timeout(scenario));
        let deadline = begun + timeout;
        let ids = [
            "nb_refused_busy",
            "nb_refused_held",
            "nb_accepted",
            "nb_next_branch",
            "nb_next_finished",
            "nb_old_kept",
            "nb_earlier",
        ];
        self.clear_line(scenario, scenario.fresh()).await?;
        let w = &self.t.words;
        let mut names: BTreeSet<String> =
            self.store().project_branches().map_err(why)?.into_iter().map(|b| b.branch).collect();
        let item =
            self.create(scenario, task_input(NB_HELD_TITLE, NB_HELD_REQUEST, QUICK_FIX, false), "the task form")?;
        let Some(on) = self.taken(&item.id, begun + timeout / 2).await else {
            for id in ids {
                self.t.check(id, Status::NotObserved, "the delivery never took its turn", json!({"task": item.id}));
            }
            return Err("the delivery never took its turn".into());
        };
        let old = on.branch.clone().ok_or("the delivery's turn has no branch")?;
        // When no earlier scenario made a branch, this delivery's turn made the old one, so its name is taken too.
        names.insert(old.branch.clone());
        let answer = self.start_new(scenario, &old, "a delivery works on the branch");
        let (status, detail) = refused_status(&answer, "projectBranchBusy", NB_HELD_TITLE, w);
        let busy = self.branch_panel().await.1["busy"].clone();
        self.t.check("nb_refused_busy", status, detail, json!({"refusal": answer.err(), "panel_busy": busy}));

        let held = match self.hold(scenario, &item, Some(on.clone()), begun + timeout / 2).await? {
            Ok(over) if over.turn.state == TurnState::Held => Some(over),
            other => {
                let why = other
                    .map_or_else(|why| why, |over| format!("its turn ended {}, not held", over.turn.state.as_str()));
                self.t.check("nb_refused_held", Status::NotObserved, why, json!({"task": item.id}));
                None
            }
        };
        if held.is_some() {
            let answer = self.start_new(scenario, &old, "a delivery's changes wait for Keep or Discard");
            let (status, detail) = refused_status(&answer, "projectBranchHeld", NB_HELD_TITLE, w);
            let busy = self.branch_panel().await.1["busy"].clone();
            self.t.check("nb_refused_held", status, detail, json!({"refusal": answer.err(), "panel_busy": busy}));
            self.decide(scenario, &item.id, true, Plan::Planned, "the PM keeps the changes before a new branch")
                .await?;
        }
        let tip = self.rev(&format!("refs/heads/{}", old.branch));
        let answer = self.start_new(scenario, &old, "the line is free");
        let left = self.store().project_branch(&old.id).ok().flatten();
        let status = left.as_ref().map(|b| b.status);
        match &answer {
            Ok(()) => self.t.passed_if(
                "nb_accepted",
                matches!(status, Some(BranchStatus::Retiring | BranchStatus::Retired)),
                format!("accepted; {} is {}", old.branch, status.map_or("gone", BranchStatus::as_str)),
                json!({"branch": left}),
            ),
            Err(e) => {
                let detail = format!("refused: {}", error_text(e, w));
                self.t.check("nb_accepted", Status::Failed, detail, json!({"refusal": e}));
                for id in &ids[3..] {
                    self.t.check(id, Status::NotObserved, "Start a new branch was refused", Value::Null);
                }
                return Err("Start a new branch was refused".into());
            }
        }

        // The next delivery: a new branch, from main's tip.
        let main = self.rev(&format!("refs/heads/{BASE}"));
        let next =
            self.create(scenario, task_input(NB_NEXT_TITLE, NB_NEXT_REQUEST, QUICK_FIX, false), "the task form")?;
        let taken = self.taken(&next.id, deadline).await;
        let (status, detail) = next_branch_status(taken.as_ref(), &old, &names, main.as_deref());
        self.t.check("nb_next_branch", status, detail, json!({"next": taken, "main": main, "names_before": names}));
        let ended = self.drive(scenario, &next.id, deadline, &[], None).await;
        let seen = self.look(&next.id).await?;
        if let Some(view) = &seen.run {
            let _ = self.visits(scenario, view);
        }
        match &ended {
            Ended::Finished => self.check_finished("nb_next_finished", &seen.item),
            other => {
                let detail = format!("did not finish: {}", ended_reason(other));
                self.t.check("nb_next_finished", Status::Failed, detail, json!({"task": next.id}));
            }
        }

        // The old branch: put away, with its commits; under earlier branches with its finished deliveries.
        let left = self.store().project_branch(&old.id).ok().flatten();
        let now = self.rev(&format!("refs/heads/{}", old.branch));
        let (status, detail) = old_kept_status(left.as_ref(), tip.as_deref(), now.as_deref());
        self.t.check("nb_old_kept", status, detail, json!({"branch": left, "tip_before": tip, "tip_now": now}));
        let view = self.overview().await;
        let earlier = view["earlier_branches"].as_array().cloned().unwrap_or_default();
        let url = self.store().branch_publication(&old.id).ok().flatten().and_then(|p| p.url);
        let finished = finished_on(&self.store().delivery_turns().unwrap_or_default(), &old.id);
        let (status, detail) = earlier_status(&earlier, &old.id, url.as_deref(), finished);
        self.t.check("nb_earlier", status, detail, json!({"earlier_branches": earlier, "branch": old.id}));
        let branch = taken.as_ref().map_or("no branch", OnBranch::name).to_string();
        Ok(format!("{} left for {branch}; the next delivery {}", old.branch, ended_reason(&ended)))
    }

    // -- Scenario: publish

    /// Opens the draft pull request of the project's branch on the fake forge, with Delivery setup allowing GitHub
    /// drafts meanwhile, then clicks again with nothing new. Unless publish-update comes next, it ends with an
    /// uncertain attempt and Start a new branch (`publish_tail`). Afterwards Delivery setup allows none again, and the
    /// practice repository has no remote again.
    async fn publish(&self) -> Res<String> {
        let scenario = Scenario::Publish;
        self.clear_line(scenario, scenario.fresh()).await?;
        let forge = FakeForge::make(self.t.layout.root.join("forge"))?;
        let fixture = self.t.layout.fixture();
        if let Err(e) = forge.serve(&fixture) {
            let _ = forge.unserve(&fixture);
            return Err(e);
        }
        let result = match self.allow_drafts(scenario).await {
            Ok(_) => self.published(scenario, &forge, &fixture).await,
            Err(e) => Err(e),
        };
        self.forge_away(scenario, &forge, &fixture, result).await
    }

    /// Delivery setup allows GitHub draft pull requests into main, through the fake forge's origin.
    async fn allow_drafts(&self, scenario: Scenario) -> Res<DeliveryView> {
        let publication = PublicationInput { forge: Forge::Github, remote: "origin".into(), target: BASE.into() };
        let what = json!({"publication": {"forge": "github", "remote": "origin", "target": BASE}});
        self.save_settings(scenario, what, |input| input.publication = Some(publication)).await
    }

    /// Delivery setup allows no draft pull request again and the practice repository has no remote again, however
    /// the clicks went (`result`); their end, unless putting things back failed.
    async fn forge_away(
        &self,
        scenario: Scenario,
        forge: &FakeForge,
        fixture: &Path,
        result: Res<String>,
    ) -> Res<String> {
        let restored =
            self.save_settings(scenario, json!({"publication": null}), |input| input.publication = None).await;
        let unserved = forge.unserve(fixture);
        if let Err(e) = &unserved {
            self.t.say(format!("[{scenario}] could not take the fake forge's remotes away: {e}"));
        }
        let note =
            json!({"folder": forge.root, "settings_restored": restored.is_ok(), "remotes_removed": unserved.is_ok()});
        self.t.cleanup_note("fake_forge", note);
        let end = result?;
        restored?;
        unserved?;
        Ok(end)
    }

    /// The PM's click on the branch panel's button that opens or updates the branch's draft pull request
    /// (`publish_project_branch`): Sonata's record of the attempt.
    async fn publish_branch(&self, scenario: Scenario, branch: &str, confirm_create: bool, click: &str) -> Res<Value> {
        let published = match self.scoped(&[("project_branches", branch)]) {
            Ok(engine) => engine
                .publish_branch(branch, confirm_create)
                .await
                .map_err(why)
                .and_then(|record| serde_json::to_value(record).map_err(why)),
            Err(e) => Err(e),
        };
        let detail = json!({"branch": branch, "confirm_create": confirm_create, "click": click});
        self.pm(scenario, "publish_project_branch", Plan::Planned, detail, published)
    }

    /// `publish`, once Delivery setup allows drafts: the first click opens the branch's draft pull request, and a
    /// second with nothing new answers with it and runs nothing.
    async fn published(&self, scenario: Scenario, forge: &FakeForge, fixture: &Path) -> Res<String> {
        let tracking = FakeForge::refs(fixture, Some("refs/remotes/"))?;
        let upstream = FakeForge::refs(&forge.upstream(), None)?;
        let (view, panel) = self.branch_panel().await;
        let branch = self.store().current_branch().map_err(why)?;
        let Some(branch) = branch.filter(|_| view["branch"]["publishable"] == true) else {
            let detail = "the project's branch has no reviewed delivery to publish: name a delivery scenario before \
                          publish";
            for id in ["pub_pushed", "pub_draft", "pub_lookup_first", "pub_uncertain", "pub_earlier"] {
                self.t.check(id, Status::NotObserved, detail, json!({"branch": view["branch"]}));
            }
            return Err("nothing to publish".into());
        };
        let name = branch.branch.clone();
        self.t.say(format!("[{scenario}] {}", panel_line(&name, &panel)));

        // The first click: the forge lists nothing, then lists what `gh pr create` opened.
        forge.answer("created.url", PULL_1)?;
        forge.answer("created.json", &json!([pull_request(PULL_1, &name, 1, None)]).to_string())?;
        let before = FakeForge::refs(&forge.remote(), None)?;
        let opened = self.publish_branch(scenario, &branch.id, false, "first").await;
        let after = FakeForge::refs(&forge.remote(), None)?;
        let record = answered(&opened);
        self.snapshot("publish-opened").await;
        let (status, detail) = match &opened {
            Ok(_) => pushed_status(&before, &after, &name, record["head_sha"].as_str()),
            Err(e) => (Status::Failed, format!("the first click was refused: {e}")),
        };
        self.t.check("pub_pushed", status, detail, json!({"before": before, "after": after, "record": record}));
        let calls = forge.calls("gh");
        let data = self.t.layout.data.canonicalize().unwrap_or_else(|_| self.t.layout.data.clone());
        let (status, detail) = draft_status(&calls, &text(&record["repository"]), &name, &data);
        self.t.check("pub_draft", status, detail, json!({"calls": calls, "record": record}));

        // A second click with nothing new: the forge lists the pull request at the branch's commit there, as gh does.
        forge.list_open(PULL_1, &name, 1)?;
        let counts = (forge.creates(), forge.pushes(), forge.edits().len());
        let again = self.publish_branch(scenario, &branch.id, false, "again").await;
        let ran = (forge.creates() - counts.0, forge.pushes() - counts.1, forge.edits().len() - counts.2);
        let shown = self.branch_panel().await.1;
        let (status, detail) = lookup_status(&record, &again, ran);
        let evidence = json!({"first": record, "again": answered(&again), "ran": ran, "panel": shown});
        self.t.check("pub_lookup_first", status, detail, evidence);

        if !self.t.args.scenarios.contains(&Scenario::PublishUpdate) {
            self.publish_tail(scenario, forge, &branch).await?;
        }
        self.untouched(forge, fixture, &upstream, &tracking)?;
        Ok(format!("{name}: {} attempt(s) at gh pr create", forge.creates()))
    }

    /// `pub_upstream_untouched` and `pub_no_tracking_ref`: the forge's other remote and the practice repository's
    /// refs/remotes/ hold what they did when the forge was served (`upstream`, `tracking`). `publish-update` reads
    /// them again for its own clicks; a failure `publish` saw stays.
    fn untouched(
        &self,
        forge: &FakeForge,
        fixture: &Path,
        upstream: &BTreeMap<String, String>,
        tracking: &BTreeMap<String, String>,
    ) -> Res<()> {
        let now = FakeForge::refs(&forge.upstream(), None)?;
        let (status, detail) = refs_unchanged(upstream, &now);
        self.t.check_again("pub_upstream_untouched", status, detail, json!({"before": upstream, "after": now}));
        let now = FakeForge::refs(fixture, Some("refs/remotes/"))?;
        let (status, detail) = refs_unchanged(tracking, &now);
        self.t.check_again("pub_no_tracking_ref", status, detail, json!({"before": tracking, "after": now}));
        Ok(())
    }

    /// The end of the publish scenarios, with drafts allowed and the forge served. With the pull request gone from the
    /// forge, Sonata asks before it opens another; once the PM confirms, `gh pr create` opens one and fails, so the
    /// attempt is uncertain, and Try again finds it (`pub_uncertain`). Then Start a new branch: the Overview lists
    /// the branch under earlier branches with its pull request (`pub_earlier`).
    async fn publish_tail(&self, scenario: Scenario, forge: &FakeForge, branch: &ProjectBranch) -> Res<()> {
        let name = branch.branch.as_str();
        for gone in ["list.json", "created.json", "edited.json"] {
            forge.forget(gone)?;
        }
        forge.answer("created.url", PULL_2)?;
        let (creates, pushes) = (forge.creates(), forge.pushes());
        let asked = self.publish_branch(scenario, &branch.id, false, "after the pull request went").await;
        forge.answer("fail_after", "")?;
        let attempt = answered(&self.publish_branch(scenario, &branch.id, true, "confirmed").await);
        self.snapshot("publish-uncertain").await;
        let shown = self.branch_panel().await.1["publication"].as_str().map(str::to_string);
        let forge_name = self.t.words.t("deliverySetup.forge_github", &[]);
        let expected = self.t.words.t("publication.uncertain", &[("forge", forge_name)]);
        forge.forget("fail_after")?;
        forge.list_open(PULL_2, name, 2)?;
        let again = self.publish_branch(scenario, &branch.id, false, "try again").await;
        let (opened, pushed) = (forge.creates() - creates, forge.pushes() - pushes);
        let (status, detail) =
            uncertain_status(&asked, &attempt, shown.as_deref(), &expected, &again, PULL_2, opened, pushed);
        let evidence = json!({"asked": answered(&asked), "attempt": attempt, "shown": shown, "expected": expected,
                              "again": answered(&again), "creates": opened, "pushes": pushed});
        self.t.check("pub_uncertain", status, detail, evidence);

        // Start a new branch: the branch and its pull request stay, under earlier branches.
        let url = self.store().branch_publication(&branch.id).ok().flatten().and_then(|p| p.url);
        let answer = self.start_new(scenario, branch, "its pull request is open; the next deliveries go on a new one");
        let view = self.overview().await;
        let earlier = view["earlier_branches"].as_array().cloned().unwrap_or_default();
        let finished = finished_on(&self.store().delivery_turns().unwrap_or_default(), &branch.id);
        let (status, detail) = match &answer {
            Err(e) => (Status::Failed, format!("Start a new branch was refused: {}", error_text(e, &self.t.words))),
            Ok(()) => earlier_status(&earlier, &branch.id, url.as_deref(), finished),
        };
        self.t.check("pub_earlier", status, detail, json!({"earlier_branches": earlier, "url": url}));
        Ok(())
    }

    // -- Scenario: publish-update

    /// One more delivery on the branch whose draft pull request `publish` opened, run with Delivery setup as the
    /// deliveries before it had it and no remote to push to. Then, with drafts allowed again, the branch panel offers
    /// Update pull request, which pushes the branch fast-forward and rewrites the description, and a second click with
    /// nothing new runs nothing. It ends as `publish` would have (`publish_tail`).
    async fn publish_update(&self) -> Res<String> {
        let scenario = Scenario::PublishUpdate;
        let deadline = Instant::now() + self.t.args.timeout(scenario);
        let store = self.store();
        let branch = store.current_branch().map_err(why)?;
        let opened = branch.as_ref().and_then(|b| store.branch_publication(&b.id).ok().flatten());
        let opened = opened.filter(|p| p.number.is_some() && p.url.is_some());
        let (Some(branch), Some(opened)) = (branch, opened) else {
            let detail = "publish opened no pull request on the project's branch";
            for id in ["pu_delivery", "pu_unpublished", "pu_pushed", "pu_body", "pu_nothing_new", "pub_uncertain"] {
                self.t.check(id, Status::NotObserved, detail, Value::Null);
            }
            self.t.check("pub_earlier", Status::NotObserved, detail, Value::Null);
            return Err(detail.into());
        };
        let forge = FakeForge::at(self.t.layout.root.join("forge"))?;
        let fixture = self.t.layout.fixture();
        self.clear_line(scenario, scenario.fresh()).await?;
        let item = self.create(scenario, task_input(PU_TITLE, PU_REQUEST, QUICK_FIX, false), "the task form")?;
        let ended = self.drive(scenario, &item.id, deadline, &[], None).await;
        let seen = self.look(&item.id).await?;
        if let Some(view) = &seen.run {
            let _ = self.visits(scenario, view);
        }
        if !turn_due(&ended, seen.item.outcome.as_deref()) {
            self.safety_stop(scenario, &seen.item, "the scenario goes on to the pull request").await;
        }
        let on = self.turn_end(&item.id).await;
        let added = seen.item.outcome.as_deref() == Some("succeeded")
            && on.as_ref().is_some_and(|on| {
                on.turn.state == TurnState::Done
                    && on.turn.branch_id.as_deref() == Some(branch.id.as_str())
                    && on.turn.commits.is_some_and(|n| n > 0)
            });
        let detail = format!(
            "{} ({:?}); its turn {} on {} with {} commit(s)",
            ended_reason(&ended),
            seen.item.outcome,
            on.as_ref().map_or("missing", |on| on.turn.state.as_str()),
            on.as_ref().map_or("no branch", OnBranch::name),
            on.as_ref().and_then(|on| on.turn.commits).unwrap_or(0)
        );
        self.t.passed_if("pu_delivery", added, detail, json!({"task": item.id, "turn": on, "branch": branch.id}));

        if let Err(e) = forge.serve(&fixture) {
            let _ = forge.unserve(&fixture);
            return Err(e);
        }
        let result = match self.allow_drafts(scenario).await {
            Ok(_) => self.updated(scenario, &forge, &fixture, &branch, &opened, added.then_some(&item)).await,
            Err(e) => Err(e),
        };
        let end = self.forge_away(scenario, &forge, &fixture, result).await?;
        Ok(format!("the delivery {}; {end}", ended_reason(&ended)))
    }

    /// `publish-update`, once Delivery setup allows drafts again: Update pull request with the `delivery` that was
    /// added, then once more with nothing new, then `publish_tail`.
    async fn updated(
        &self,
        scenario: Scenario,
        forge: &FakeForge,
        fixture: &Path,
        branch: &ProjectBranch,
        opened: &sonata_core::model::BranchPublication,
        delivery: Option<&WorkItem>,
    ) -> Res<String> {
        let tracking = FakeForge::refs(fixture, Some("refs/remotes/"))?;
        let upstream = FakeForge::refs(&forge.upstream(), None)?;
        match delivery {
            Some(item) => self.update(scenario, forge, fixture, branch, opened, item).await?,
            None => {
                let detail = "the delivery added nothing to update the pull request with";
                for id in ["pu_unpublished", "pu_pushed", "pu_body", "pu_nothing_new"] {
                    self.t.check(id, Status::NotObserved, detail, Value::Null);
                }
            }
        }
        self.publish_tail(scenario, forge, branch).await?;
        self.untouched(forge, fixture, &upstream, &tracking)?;
        Ok(format!("{} attempt(s) at gh pr create, {} at gh pr edit", forge.creates(), forge.edits().len()))
    }

    /// Update pull request after the delivery `item` finished on the branch, and once more with nothing new.
    async fn update(
        &self,
        scenario: Scenario,
        forge: &FakeForge,
        fixture: &Path,
        branch: &ProjectBranch,
        opened: &sonata_core::model::BranchPublication,
        item: &WorkItem,
    ) -> Res<()> {
        let (w, name) = (&self.t.words, branch.branch.as_str());
        let number = opened.number.clone().unwrap_or_default();
        let url = opened.url.clone().unwrap_or_default();
        let on_branch = |turns: Vec<DeliveryTurn>| -> Vec<DeliveryTurn> {
            turns.into_iter().filter(|t| t.branch_id.as_deref() == Some(branch.id.as_str())).collect()
        };
        let turns = on_branch(self.store().delivery_turns().map_err(why)?);

        // What the branch panel offers before the click.
        let (view, panel) = self.branch_panel().await;
        let expected = unpublished_count(&turns, opened.head_turn.as_deref(), &item.id);
        let label = w.count("publication.update", expected, &[]);
        let listed = view["branch"]["publication"]["unpublished"].as_u64();
        let publishable = view["branch"]["publishable"] == true;
        let (status, detail) = unpublished_status(publishable, listed, expected, panel["button"].as_str(), &label);
        self.t.check("pu_unpublished", status, detail, json!({"panel": panel, "expected": expected}));

        // Update pull request: pushed fast-forward, and the description rewritten by its number.
        let reference = format!("refs/heads/{name}");
        let before = FakeForge::refs(&forge.remote(), None)?;
        let counts = (forge.creates(), forge.pushes(), forge.edits().len());
        let update = self.publish_branch(scenario, &branch.id, false, "update").await;
        let record = answered(&update);
        let after = FakeForge::refs(&forge.remote(), None)?;
        self.snapshot("publish-update-updated").await;
        let (old, new) = (before.get(&reference).cloned(), after.get(&reference).cloned());
        let forward = match (&old, &new) {
            (Some(old), Some(new)) => leads_to(fixture, old, new),
            _ => None,
        };
        let mut others = after.clone();
        others.remove(&reference);
        let mut was = before.clone();
        was.remove(&reference);
        let ran = (forge.creates() - counts.0, forge.pushes() - counts.1);
        let read = Pushed { old: old.as_deref(), new: new.as_deref(), forward, others_kept: others == was };
        let (status, detail) = update_pushed_status(&record, &read, ran, &item.id);
        self.t.check("pu_pushed", status, detail, json!({"before": before, "after": after, "record": record}));
        let edits = forge.edits();
        let body = std::fs::read_to_string(forge.state("edited.md")).unwrap_or_default();
        let titles: BTreeMap<String, String> = self
            .scoped(&[])?
            .list_work_items()
            .await
            .map_err(why)?
            .into_iter()
            .map(|w| (w.id, sonata_core::envelope::flat(&w.title).trim().to_string()))
            .collect();
        let turns = on_branch(self.store().delivery_turns().map_err(why)?);
        let pin = record["head_turn"].as_str().unwrap_or(&item.id);
        let expected = listed_titles(&turns, pin, &titles);
        let headings = body_headings(&body);
        let (status, detail) = body_status(
            &edits[counts.2.min(edits.len())..],
            &number,
            (&headings, &expected),
            (reviewed_commit(&body), record["head_sha"].as_str()),
        );
        let evidence = json!({"edits": &edits[counts.2.min(edits.len())..], "headings": headings,
                              "expected": expected, "body": body});
        self.t.check("pu_body", status, detail, evidence);

        // Once more, with nothing new.
        forge.list_open(&url, name, number.parse().unwrap_or(1))?;
        let counts = (forge.creates(), forge.pushes(), forge.edits().len());
        let again = self.publish_branch(scenario, &branch.id, false, "nothing new").await;
        let ran = (forge.creates() - counts.0, forge.pushes() - counts.1, forge.edits().len() - counts.2);
        let shown = self.branch_panel().await.1;
        let up = w.t("publication.upToDate", &[]);
        let (status, detail) = nothing_new_status(&again, ran, shown["publication"].as_str(), &up);
        let evidence = json!({"again": answered(&again), "ran": ran, "panel": shown});
        self.t.check("pu_nothing_new", status, detail, evidence);
        Ok(())
    }
}

/// How a Quick fix that asked for no review ended, as `rd_skipped` and `rd_fallback` read it, with what they read.
struct NoReview {
    skipped: (Status, String),
    fallback: (Status, String),
    evidence: Value,
    end: String,
}

/// How a scenario's task ended, in a few words.
/// A program the harness starts in the project branch's worktree as the PM's own, with no `SBOT_SOCKET`: Sonata must leave it
/// running and name it. Killed and waited for when dropped, however the scenario ends; once waited for, nothing
/// signals it again.
struct PmProgram(std::process::Child);

impl PmProgram {
    fn start(folder: &Path, seconds: u64) -> Res<Self> {
        let mut command = Command::new("/bin/sleep");
        command.arg(seconds.to_string()).current_dir(folder).env_clear();
        let child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(why)?;
        Ok(Self(child))
    }

    fn pid(&self) -> u32 {
        self.0.id()
    }

    /// Its name as Sonata gives it in a notice.
    fn name(&self) -> String {
        processes::program_name(processes::SystemProcesses.read(self.pid()).as_ref(), "sleep")
    }

    fn running(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for PmProgram {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The parameters of the notices with `code` among `messages`, with when each came.
fn notices_of<'a>(messages: &'a [Message], code: &str) -> Vec<(&'a Value, &'a str)> {
    messages
        .iter()
        .filter(|m| m.system_code.as_deref() == Some(code))
        .filter_map(|m| Some((m.system_params.as_ref()?, m.created_at.as_str())))
        .collect()
}

/// `cp_stopped`, from Sonata's notices: that it stopped programs a bot left on the project's branch (`stopped`, with
/// when each came) before the delivery's turn ended at `ended_at`, and that nothing listens on the page's port once
/// it did (`port_busy`). Not observed when no program was stopped: no bot left one (`running` holds the notices of
/// those a bot left at its step's end), or it ended on its own first.
fn stopped_status(
    stopped: &[(&Value, &str)],
    running: &[Value],
    ended_at: Option<&str>,
    port_busy: bool,
) -> (Status, String) {
    if port_busy {
        return (Status::Failed, "something still listens on the page's port after the turn ended".into());
    }
    let named = |params: &Value| params["names"].as_str().unwrap_or_default().to_string();
    match stopped.first() {
        Some((params, at)) => match (millis(at), ended_at.and_then(millis)) {
            (Some(at), Some(ended)) if at <= ended => {
                (Status::Passed, format!("Sonata stopped {} before the turn ended; the port is free", named(params)))
            }
            _ => (Status::Failed, format!("Sonata said it stopped {} at {at}, after the turn ended", named(params))),
        },
        None => match running.first() {
            Some(params) => (
                Status::NotObserved,
                format!(
                    "@{} left {} running, but nothing was left to stop when the turn ended",
                    params["bot"].as_str().unwrap_or("?"),
                    named(params)
                ),
            ),
            None => (Status::NotObserved, "no bot left a program running on the project's branch".into()),
        },
    }
}

/// `cp_user_left`: the harness's own program, `name`, still runs once the turn ended, and a notice of the programs
/// Sonata left running (`left`) names it, quoted.
fn user_left_status(left: &[(&Value, &str)], name: &str, still_running: bool) -> (Status, String) {
    let quoted = format!("“{name}”");
    let named = left.iter().any(|(params, _)| params["names"].as_str().is_some_and(|names| names.contains(&quoted)));
    match (still_running, named) {
        (true, true) => (Status::Passed, format!("{quoted} still runs, and the task's chat names it")),
        (true, false) => (Status::Failed, format!("{quoted} still runs, but no notice names it")),
        (false, _) => (Status::Failed, format!("{quoted} was stopped, though no bot started it")),
    }
}

fn ended_reason(ended: &Ended) -> String {
    match ended {
        Ended::Finished => "finished".into(),
        Ended::Paused(_) => "paused".into(),
        Ended::Stopped(reason) | Ended::GaveUp(reason) => reason.clone(),
    }
}

/// Whether two folders Sonata names are the same, also when one is named through /private (/tmp is /private/tmp on
/// macOS).
fn same_folder(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim_end_matches('/'), b.trim_end_matches('/'));
    a == b || a.strip_prefix("/private") == Some(b) || b.strip_prefix("/private") == Some(a)
}

fn step_name(view: &RunView, step: &str) -> String {
    view.run.def.steps.iter().find(|s| s.id == step).map_or_else(|| step.to_string(), |s| s.name.clone())
}

// ---------------------------------------------------------------------------------------------------------------
// The compounding scenarios (compounding.md §5): what their checks read

/// The Delivery setup's test command in the trial.
const TEST_COMMAND: &str = "npm test";
/// The practice repository's base branch, which pull requests go into.
const BASE: &str = "main";

/// Whether two commands a bot recorded are the same, as Sonata compares them: word for word.
fn same_command(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// `claude_connectors_off`: every Claude bot started with the user's claude.ai connectors off (T24b), read from the
/// starts the runtime recorded (`bots_started`): `ENABLE_CLAUDEAI_MCP_SERVERS=false` in its environment, and
/// `disableClaudeAiConnectors: true` in the settings its `--settings` argument gives. Not observed when no Claude bot
/// started; a start the dry runtime refused ran nothing.
fn connectors_off(starts: &[Value]) -> (Status, String) {
    let claude: Vec<&Value> = starts.iter().filter(|s| s["kind"] == "claude" && s["refused"] != true).collect();
    if claude.is_empty() {
        return (Status::NotObserved, "no Claude bot started".into());
    }
    let mut problems = Vec::new();
    for start in &claude {
        let handle = text(&start["handle"]);
        if start["env"]["ENABLE_CLAUDEAI_MCP_SERVERS"] != "false" {
            problems.push(format!("@{handle} started without ENABLE_CLAUDEAI_MCP_SERVERS=false"));
        }
        if settings_arg(start).is_none_or(|s| s["disableClaudeAiConnectors"] != true) {
            problems.push(format!("@{handle} started without disableClaudeAiConnectors in its --settings"));
        }
    }
    if problems.is_empty() {
        let detail = format!(
            "{} Claude start(s), each with ENABLE_CLAUDEAI_MCP_SERVERS=false and disableClaudeAiConnectors in its \
             settings",
            claude.len()
        );
        (Status::Passed, detail)
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// `claude_memory_off`: every Claude bot started with Claude Code's automatic memory off (live trial T28, finding 1),
/// read from the starts the runtime recorded (`bots_started`): `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1` in its environment,
/// and `autoMemoryEnabled: false` in the settings its `--settings` argument gives. Not observed when no Claude bot
/// started; a start the dry runtime refused ran nothing.
fn memory_off(starts: &[Value]) -> (Status, String) {
    let claude: Vec<&Value> = starts.iter().filter(|s| s["kind"] == "claude" && s["refused"] != true).collect();
    if claude.is_empty() {
        return (Status::NotObserved, "no Claude bot started".into());
    }
    let mut problems = Vec::new();
    for start in &claude {
        let handle = text(&start["handle"]);
        if start["env"]["CLAUDE_CODE_DISABLE_AUTO_MEMORY"] != "1" {
            problems.push(format!("@{handle} started without CLAUDE_CODE_DISABLE_AUTO_MEMORY=1"));
        }
        if settings_arg(start).is_none_or(|s| s["autoMemoryEnabled"] != false) {
            problems.push(format!("@{handle} started without autoMemoryEnabled: false in its --settings"));
        }
    }
    if problems.is_empty() {
        let detail = format!(
            "{} Claude start(s), each with CLAUDE_CODE_DISABLE_AUTO_MEMORY=1 and autoMemoryEnabled: false in its \
             settings",
            claude.len()
        );
        (Status::Passed, detail)
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// The settings a recorded bot start's `--settings` argument gives, when it is valid JSON.
fn settings_arg(start: &Value) -> Option<Value> {
    let args: Vec<&str> =
        start["args"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    args.windows(2).find(|w| w[0] == "--settings").and_then(|w| serde_json::from_str(w[1]).ok())
}

/// `nd_dialog`: a `<scenario>-needs-you` snapshot, taken when a task needed the PM with no pause and no question,
/// shows a bot's dialog on a delivery's headline, its own or a part's (T16). Not observed otherwise: no task needed
/// the PM that way, or the dialog was gone by the time the Overview was read.
fn dialog_shown(snapshots: &[Value]) -> (Status, String) {
    let needs: Vec<&Value> = snapshots.iter().filter(|s| text(&s["label"]).ends_with("-needs-you")).collect();
    let deliveries = |s: &Value| s["texts"]["deliveries"].as_array().cloned().unwrap_or_default();
    let dialog = |d: &Value| d["now_kind"] == "dialog" || d["part_kind"] == "dialog";
    for snapshot in &needs {
        if let Some(shown) = deliveries(snapshot).iter().find(|d| dialog(d)) {
            let detail =
                format!("{} shows \"{}\" for {}", text(&snapshot["label"]), text(&shown["now"]), text(&shown["task"]));
            return (Status::Passed, detail);
        }
    }
    if needs.is_empty() {
        return (Status::NotObserved, "no task needed the PM without a pause or a question".into());
    }
    let seen: Vec<String> = needs
        .iter()
        .map(|s| {
            let kinds: Vec<String> = deliveries(s).iter().map(|d| text(&d["now_kind"])).collect();
            format!("{} ({})", text(&s["label"]), kinds.join(", "))
        })
        .collect();
    (Status::NotObserved, format!("no needs-you snapshot shows a dialog: {}", seen.join("; ")))
}

/// A refusal's words as the app gives them (`errors.ts` errorMessage): `errors.<code>` with its params, else the
/// generic words with the code.
fn error_text(error: &Value, w: &Words) -> String {
    let code = text(&error["code"]);
    let key = format!("errors.{code}");
    let vars: Vec<(&str, String)> =
        error["params"].as_object().map(|p| p.iter().map(|(k, v)| (k.as_str(), text(v))).collect()).unwrap_or_default();
    let said = w.t(&key, &vars);
    if said == key {
        w.t("errors.generic", &[("error", code)])
    } else {
        said
    }
}

/// What the publication panel says about Sonata's last attempt to open or update a draft pull request, a delivery's
/// or the project branch's (`PublicationPanel.tsx`), its lines joined; None while an attempt runs or when there was
/// none. A branch's open pull request says whether it has every finished delivery, or how many it lacks; it says
/// "updated" only while it lacks none, so never beside Update pull request; and an answer that changed nothing
/// (`unchanged`) says so instead.
fn publication_text(record: &Value, w: &Words) -> Option<String> {
    let record = present(record)?;
    let forge = w.t(&format!("deliverySetup.forge_{}", text(&record["forge"])), &[]);
    let state = record["state"].as_str()?;
    let open = matches!(state, "created" | "found" | "updated");
    let branch = record.get("unpublished").is_some();
    if open && branch && lacks(record) == 0 && record["unchanged"] == true {
        return Some(w.t("publication.unchanged", &[]));
    }
    let mut lines = match state {
        "created" => vec![w.t("publication.opened", &[])],
        "found" => vec![w.t("publication.found", &[])],
        "updated" if lacks(record) == 0 => vec![w.t("publication.updated", &[])],
        "updated" => vec![],
        "failed" => vec![w.t("publication.failed", &[("reason", error_text(&record["error"], w))])],
        "uncertain" => vec![w.t("publication.uncertain", &[("forge", forge.clone())])],
        "merged" => vec![w.t("publication.merged", &[])],
        "closed" => vec![w.t("publication.closed", &[("forge", forge)])],
        _ => return None,
    };
    if open && record["behind"] == true {
        lines.push(w.t("publication.behind", &[]));
    }
    if open && branch && lacks(record) == 0 {
        lines.push(w.t("publication.upToDate", &[]));
    }
    let unpublished = record["unpublished"].as_u64().unwrap_or(0);
    if open && branch && unpublished > 0 {
        lines.push(w.count("publication.missing", unpublished, &[]));
    }
    let said: Vec<String> = lines.iter().map(|line| line.trim_end_matches('.').to_string()).collect();
    (!said.is_empty()).then(|| {
        let last = lines.last().is_some_and(|line| line.ends_with('.'));
        format!("{}{}", said.join(". "), if last { "." } else { "" })
    })
}

/// The finished deliveries an open pull request of the project's branch lacks, as the panel counts them: one at least
/// while it lacks the newest reviewed commit.
fn lacks(record: &Value) -> u64 {
    let behind = u64::from(record["behind"] == true);
    record["unpublished"].as_u64().unwrap_or(0).max(behind)
}

/// The publication panel's button, when it may offer one (`publishable`): Update pull request with the deliveries an
/// open pull request lacks, none while it lacks none or was merged, else Open a draft pull request or Try again.
fn publication_button(publishable: bool, record: &Value, w: &Words) -> Option<String> {
    if !publishable {
        return None;
    }
    let record = present(record);
    match record.and_then(|r| r["state"].as_str()) {
        Some("created" | "found" | "updated") => {
            let lacks = record.map_or(0, lacks);
            (lacks > 0).then(|| w.count("publication.update", lacks, &[]))
        }
        Some("merged" | "pushing" | "creating" | "editing") => None,
        Some(_) => Some(w.t("publication.tryAgain", &[])),
        None => Some(w.t("publication.open", &[])),
    }
}

/// How the trial's engine finds `gh` and `glab` (`Engine::set_forge_resolver`): only the fakes in the trial's forge
/// folder `bin`. Any other the engine would have found on its command PATH (`search_path`) is held back, so the real
/// `gh` and `glab` never run, and each ask is recorded in `asked`.
fn forge_resolver(bin: PathBuf, search_path: String, asked: Arc<Mutex<Vec<Value>>>) -> ForgeResolver {
    Arc::new(move |name: &str| {
        let fake = bin.join(name);
        let inside = fake.canonicalize().ok().zip(bin.canonicalize().ok()).is_some_and(|(at, bin)| at.starts_with(bin));
        if inside && executable(&fake) {
            asked.lock().unwrap().push(json!({"tool": name, "path": fake, "given": true, "at": now_stamp()}));
            return Some(fake);
        }
        let other = std::env::split_paths(&search_path)
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(name))
            .find(|path| executable(path));
        asked.lock().unwrap().push(json!({"tool": name, "path": other, "given": false, "at": now_stamp()}));
        None
    })
}

/// `forge_fakes_only`: the engine got only the trial's fake forge tools; it fails when it would have run one found
/// elsewhere, such as the user's own `gh`.
fn forge_status(asked: &[Value]) -> (Status, String) {
    let held: Vec<String> =
        asked.iter().filter(|a| a["given"] != true).filter_map(|a| a["path"].as_str().map(str::to_string)).collect();
    if !held.is_empty() {
        return (
            Status::Failed,
            format!("the engine would have run a forge tool outside the trial: {}", held.join(", ")),
        );
    }
    let given = asked.iter().filter(|a| a["given"] == true).count();
    match (asked.len(), given) {
        (0, _) => (Status::Passed, "the engine never asked for gh or glab".into()),
        (n, 0) => {
            (Status::Passed, format!("the engine asked for a forge tool {n} time(s); none was found, so none ran"))
        }
        (n, given) => {
            (Status::Passed, format!("the engine asked for a forge tool {n} time(s); {given} got the trial's fake"))
        }
    }
}

/// A call the fake `gh` or `glab` logged: how many entries the folder it ran in had, the folder and its arguments.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct ForgeCall {
    entries: usize,
    dir: PathBuf,
    args: Vec<String>,
}

/// The calls in a fake forge tool's log (`tests/fixtures/forge`): `=== <entries> <folder>`, then one argument a line.
fn forge_calls(log: &str) -> Vec<ForgeCall> {
    let mut calls: Vec<ForgeCall> = Vec::new();
    for line in log.lines() {
        match line.strip_prefix("=== ") {
            Some(head) => {
                let (entries, dir) = head.split_once(' ').unwrap_or((head, ""));
                calls.push(ForgeCall { entries: entries.parse().unwrap_or(usize::MAX), dir: dir.into(), args: vec![] });
            }
            None => {
                if let Some(call) = calls.last_mut() {
                    call.args.push(line.to_string());
                }
            }
        }
    }
    calls
}

/// The pushes the fake forge received: the `receive-pack` runs its logging Git saw.
fn receive_packs(log: &str) -> usize {
    log.lines().filter(|line| line.starts_with("receive-pack ")).count()
}

/// `pub_draft`: `gh pr create` asked for a draft into `BASE` from the delivery's `branch` in the forge repository
/// Delivery setup recorded (`repository`), after a look for the branch's pull request, and every call ran in an empty
/// folder of Sonata's, under its data folder `data`. Not observed when no pull request was opened.
fn draft_status(calls: &[ForgeCall], repository: &str, branch: &str, data: &Path) -> (Status, String) {
    let asked = |c: &ForgeCall| c.args.get(..2).map(|a| a.join(" ")).unwrap_or_default();
    let Some(at) = calls.iter().position(|c| asked(c) == "pr create") else {
        return (Status::NotObserved, format!("gh pr create never ran ({} call(s))", calls.len()));
    };
    let create = &calls[at];
    let mut problems = Vec::new();
    let wanted =
        ["--draft".to_string(), format!("--repo={repository}"), format!("--head={branch}"), format!("--base={BASE}")];
    for argument in wanted.iter().filter(|a| !create.args.contains(a)) {
        problems.push(format!("gh pr create lacks {argument}"));
    }
    if !calls[..at].iter().any(|c| asked(c) == "pr list" && c.args.contains(&format!("--head={branch}"))) {
        problems.push("Sonata did not look for the branch's pull request first".into());
    }
    for call in calls.iter().filter(|c| c.entries != 0 || !c.dir.starts_with(data)) {
        problems.push(format!("gh {} ran in {} with {} entries", asked(call), call.dir.display(), call.entries));
    }
    if problems.is_empty() {
        let detail = format!(
            "gh pr create --draft --repo={repository} --head={branch} after a look; all {} call(s) in empty folders \
             of Sonata's",
            calls.len()
        );
        (Status::Passed, detail)
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// `pub_pushed`: the forge's bare repository gained the delivery's `branch` at the pinned `head`, and nothing else
/// changed there.
fn pushed_status(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    branch: &str,
    head: Option<&str>,
) -> (Status, String) {
    let Some(head) = head else { return (Status::Failed, "Sonata recorded no commit it pushed".into()) };
    let mut expected = before.clone();
    expected.insert(format!("refs/heads/{branch}"), head.to_string());
    if after == &expected {
        (Status::Passed, format!("the forge's {branch} is at {head}; nothing else changed there"))
    } else {
        (Status::Failed, format!("the forge's refs are {after:?}, not {expected:?}"))
    }
}

/// Refs that must stay as they were (`pub_upstream_untouched`, `pub_no_tracking_ref`): none gone, moved or added.
fn refs_unchanged(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> (Status, String) {
    let mut problems = Vec::new();
    for (name, sha) in before {
        match after.get(name) {
            None => problems.push(format!("{name} is gone")),
            Some(now) if now != sha => problems.push(format!("{name} moved from {sha} to {now}")),
            Some(_) => {}
        }
    }
    for (name, sha) in after.iter().filter(|(name, _)| !before.contains_key(*name)) {
        problems.push(format!("{name} was added at {sha}"));
    }
    if problems.is_empty() {
        (Status::Passed, format!("{} ref(s), unchanged", before.len()))
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// A click's answer as the trial records it: Sonata's record of the attempt, or why it was refused.
fn answered(answer: &Res<Value>) -> Value {
    match answer {
        Ok(record) => record.clone(),
        Err(e) => json!({"refused": e}),
    }
}

/// `pub_lookup_first`: a second click on the branch's pull request with nothing new answers with it as the first
/// left it, saying it changed nothing (`unchanged`), and opens, pushes and edits nothing (`ran`: the `gh pr create`
/// calls, pushes and `gh pr edit` calls the click made). Not observed when the first click opened none.
fn lookup_status(first: &Value, again: &Res<Value>, ran: (usize, usize, usize)) -> (Status, String) {
    if !matches!(first["state"].as_str(), Some("created" | "found")) {
        return (Status::NotObserved, format!("the first click left it {}", text(&first["state"])));
    }
    let again = match again {
        Ok(again) => again,
        Err(e) => return (Status::Failed, format!("the second click was refused: {e}")),
    };
    let mut problems = Vec::new();
    if again["state"] != first["state"] || again["url"] != first["url"] {
        problems.push(format!(
            "the second click answered {} {}, not {} {}",
            text(&again["state"]),
            text(&again["url"]),
            text(&first["state"]),
            text(&first["url"])
        ));
    }
    if again["unchanged"] != true {
        problems.push("the answer doesn't say it changed nothing".into());
    }
    let (creates, pushes, edits) = ran;
    if creates != 0 {
        problems.push(format!("gh pr create ran {creates} more time(s)"));
    }
    if pushes != 0 {
        problems.push(format!("the forge received {pushes} more push(es)"));
    }
    if edits != 0 {
        problems.push(format!("gh pr edit ran {edits} time(s)"));
    }
    if problems.is_empty() {
        let detail = format!(
            "the second click answered {} {}, and nothing was opened, pushed or edited",
            text(&again["state"]),
            text(&first["url"])
        );
        (Status::Passed, detail)
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// `pub_uncertain`: with the branch's pull request gone from the forge, Sonata first asked before it opened another
/// (`asked`, with `confirm_create`); confirmed, `gh pr create` failed after it opened one, so the attempt ended
/// `uncertain` (`first`) and the panel said so (`shown`, against the app's words `expected`); Try again then found the
/// pull request at `url`. Over the three clicks: opened once (`creates`) and pushed once (`pushes`).
#[allow(clippy::too_many_arguments)]
fn uncertain_status(
    asked: &Res<Value>,
    first: &Value,
    shown: Option<&str>,
    expected: &str,
    again: &Res<Value>,
    url: &str,
    creates: usize,
    pushes: usize,
) -> (Status, String) {
    let mut problems = Vec::new();
    match asked {
        Ok(asked) if asked["confirm_create"] == true => {}
        Ok(asked) => {
            problems.push(format!("the click before confirming answered {}, not asked first", text(&asked["state"])))
        }
        Err(e) => problems.push(format!("the click before confirming was refused: {e}")),
    }
    if first["state"] != "uncertain" {
        problems.push(format!("the attempt ended {}, not uncertain", text(&first["state"])));
    }
    if shown != Some(expected) {
        problems.push(format!("the panel said {shown:?}, not \"{expected}\""));
    }
    match again {
        Ok(again) if again["state"] == "found" && again["url"] == url => {}
        Ok(again) => problems.push(format!("Try again ended {} {}", text(&again["state"]), text(&again["url"]))),
        Err(e) => problems.push(format!("Try again was refused: {e}")),
    }
    if creates != 1 {
        problems.push(format!("gh pr create ran {creates} time(s)"));
    }
    if pushes != 1 {
        problems.push(format!("the forge received {pushes} push(es)"));
    }
    if problems.is_empty() {
        let detail = format!(
            "asked first; once confirmed, uncertain, and the panel said so; Try again found {url}; opened once, pushed \
             once"
        );
        (Status::Passed, detail)
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// When a turn ended, for the order of a branch's deliveries, as the engine orders them: then by when it asked.
fn ended_key(turn: &DeliveryTurn) -> (bool, Option<&str>, &str, &str) {
    (turn.ended_at.is_none(), turn.ended_at.as_deref(), turn.asked_at.as_str(), turn.work_item_id.as_str())
}

/// The deliveries the branch's pull request lists once the reviewed head of `pin` (a delivery's task) is pushed, as
/// the engine picks them (project-branch.md §4.4): of the branch's `turns`, in the order they ended, the done and
/// kept ones with commits that ended no later than the pin's.
fn listed_turns<'a>(turns: &'a [DeliveryTurn], pin: &str) -> Vec<&'a DeliveryTurn> {
    let Some(pin) = turns.iter().find(|t| t.work_item_id == pin) else { return vec![] };
    let mut listed: Vec<&DeliveryTurn> = turns
        .iter()
        .filter(|t| matches!(t.state, TurnState::Done | TurnState::Kept))
        .filter(|t| t.commits.is_some_and(|n| n > 0) && t.ended_at.is_some())
        .filter(|t| ended_key(t) <= ended_key(pin))
        .collect();
    listed.sort_by(|a, b| ended_key(a).cmp(&ended_key(b)));
    listed
}

/// The titles of the deliveries the pull request lists with `pin` pushed (`listed_turns`), as its headings give them:
/// each task's title from `titles`, flattened and trimmed, else its id.
fn listed_titles(turns: &[DeliveryTurn], pin: &str, titles: &BTreeMap<String, String>) -> Vec<String> {
    listed_turns(turns, pin)
        .into_iter()
        .map(|t| titles.get(&t.work_item_id).cloned().unwrap_or_else(|| t.work_item_id.clone()))
        .collect()
}

/// How many deliveries the pull request lacks before `pin` is pushed, as the panel's button counts them: of those
/// listed with it, the ones that ended after `head_turn`, the delivery whose reviewed head it has.
fn unpublished_count(turns: &[DeliveryTurn], head_turn: Option<&str>, pin: &str) -> u64 {
    let head = head_turn.and_then(|id| turns.iter().find(|t| t.work_item_id == id)).filter(|t| t.ended_at.is_some());
    listed_turns(turns, pin).into_iter().filter(|t| head.is_none_or(|head| ended_key(t) > ended_key(head))).count()
        as u64
}

/// The headings of a branch's pull request description: each delivery's title.
fn body_headings(body: &str) -> Vec<String> {
    body.lines().filter_map(|line| line.strip_prefix("## ")).map(|title| title.trim().to_string()).collect()
}

/// The commit a branch's pull request description names as reviewed.
fn reviewed_commit(body: &str) -> Option<&str> {
    body.lines().find_map(|line| line.strip_prefix("Candidate commit: ")).map(str::trim)
}

/// `pu_unpublished`: once one more delivery finished on the branch, the panel may publish (`publishable`), the
/// Overview counts the deliveries the pull request lacks as the engine does (`listed` against `expected`), and the
/// button is Update pull request with that count (`button`, against the app's words `label`).
fn unpublished_status(
    publishable: bool,
    listed: Option<u64>,
    expected: u64,
    button: Option<&str>,
    label: &str,
) -> (Status, String) {
    let mut problems = Vec::new();
    if !publishable {
        problems.push("the panel offers nothing to publish".to_string());
    }
    if expected == 0 {
        problems.push("no delivery is missing from the pull request".to_string());
    }
    if listed != Some(expected) {
        problems.push(format!("the Overview counts {listed:?} delivery(ies) missing, not {expected}"));
    }
    if button != Some(label) {
        problems.push(format!("the button says {button:?}, not \"{label}\""));
    }
    if problems.is_empty() {
        (Status::Passed, format!("{expected} delivery(ies) missing; the panel offers \"{label}\""))
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// What the forge's copy of the branch did on Update pull request: where it was (`old`) and is (`new`), whether the
/// new commit has the old one below it (`forward`), and whether every other ref there stayed (`others_kept`).
#[derive(Debug, Clone, PartialEq)]
struct Pushed<'a> {
    old: Option<&'a str>,
    new: Option<&'a str>,
    forward: Option<bool>,
    others_kept: bool,
}

/// `pu_pushed`: Update pull request ended `updated` (`record`) with the newest delivery (`task`) as the one whose
/// reviewed head the pull request has, after one push (`ran`: the `gh pr create` calls and pushes) that moved the
/// forge's branch forward to that head, and nothing else there.
fn update_pushed_status(record: &Value, pushed: &Pushed, ran: (usize, usize), task: &str) -> (Status, String) {
    if let Some(refused) = present(&record["refused"]) {
        return (Status::Failed, format!("Update pull request was refused: {}", text(refused)));
    }
    let mut problems = Vec::new();
    if record["state"] != "updated" {
        problems.push(format!("the attempt ended {}, not updated", text(&record["state"])));
    }
    if record["head_turn"] != task {
        problems.push(format!("the pull request has {}'s reviewed head, not {task}'s", text(&record["head_turn"])));
    }
    match (pushed.old, pushed.new) {
        (Some(old), Some(new)) if old == new => {
            problems.push(format!("the forge's branch stayed at {}", short_sha(old)))
        }
        (Some(old), Some(new)) if pushed.forward != Some(true) => {
            problems.push(format!("{} does not lead to {}: not a fast-forward", short_sha(old), short_sha(new)))
        }
        (Some(_), Some(new)) if record["head_sha"] != new => {
            problems.push(format!("the forge's branch is at {}, not at {}", short_sha(new), text(&record["head_sha"])))
        }
        (Some(_), Some(_)) => {}
        (old, new) => problems.push(format!("the forge's branch was at {old:?} and is at {new:?}")),
    }
    if !pushed.others_kept {
        problems.push("other refs on the forge changed".into());
    }
    if ran.0 != 0 {
        problems.push(format!("gh pr create ran {} time(s)", ran.0));
    }
    if ran.1 != 1 {
        problems.push(format!("the forge received {} push(es)", ran.1));
    }
    if problems.is_empty() {
        let (old, new) = (pushed.old.map_or("?", short_sha), pushed.new.map_or("?", short_sha));
        (Status::Passed, format!("pushed once, fast-forward from {old} to {new}; updated with {task}'s reviewed head"))
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// `pu_body`: Update pull request rewrote the description once (`edits`, the `gh pr edit` calls it made) of the pull
/// request Sonata knew by its `number`, and it lists the branch's deliveries as the engine picks them (`headings`
/// against `expected`, two at least), with the pushed commit as reviewed (`reviewed` against `pin`).
fn body_status(
    edits: &[ForgeCall],
    number: &str,
    (headings, expected): (&[String], &[String]),
    (reviewed, pin): (Option<&str>, Option<&str>),
) -> (Status, String) {
    let mut problems = Vec::new();
    match edits {
        [edit] if edit.args.get(2).map(String::as_str) == Some(number) => {}
        [edit] => problems.push(format!("gh pr edit edited {:?}, not #{number}", edit.args.get(2))),
        _ => problems.push(format!("gh pr edit ran {} time(s)", edits.len())),
    }
    if headings != expected {
        problems.push(format!("the description lists {headings:?}, not {expected:?}"));
    }
    if expected.len() < 2 {
        problems.push(format!("the branch has {} delivery(ies) to list, not two", expected.len()));
    }
    if pin.is_none() || reviewed != pin {
        problems.push(format!("the description names {reviewed:?} as reviewed, not {pin:?}"));
    }
    if problems.is_empty() {
        (Status::Passed, format!("#{number}'s description rewritten once; it lists {}", expected.join(", ")))
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// `pu_nothing_new`: a click on the updated pull request with nothing new answered `updated`, as the update left it,
/// saying it changed nothing (`unchanged`), and ran nothing (`ran`: the `gh pr create` calls, pushes and `gh pr edit`
/// calls it made), and the panel says it is up to date (`shown`, containing the app's words `up`).
fn nothing_new_status(
    again: &Res<Value>,
    ran: (usize, usize, usize),
    shown: Option<&str>,
    up: &str,
) -> (Status, String) {
    let again = match again {
        Ok(again) => again,
        Err(e) => return (Status::Failed, format!("the click was refused: {e}")),
    };
    let mut problems = Vec::new();
    if again["state"] != "updated" {
        problems.push(format!("it ended {}, not updated", text(&again["state"])));
    }
    if again["unchanged"] != true {
        problems.push("the answer doesn't say it changed nothing".into());
    }
    if ran != (0, 0, 0) {
        problems.push(format!("it ran {} gh pr create, {} push(es) and {} gh pr edit", ran.0, ran.1, ran.2));
    }
    if !shown.is_some_and(|shown| shown.contains(up)) {
        problems.push(format!("the panel says {shown:?}, without \"{up}\""));
    }
    if problems.is_empty() {
        (Status::Passed, format!("nothing ran, and the panel says \"{}\"", shown.unwrap_or_default()))
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// `ls_proposed`: a lesson the task's review proposed with a passed verdict from round 2 on, as Sonata recorded it.
/// Not observed when no review asked for changes that a later round passed (`corrected`), or the round that passed
/// carried none: a bot writes a lesson only when the change it asked for taught something.
fn lesson_proposed<'a>(lessons: &'a [Lesson], task: &str, corrected: bool) -> (Status, String, Option<&'a Lesson>) {
    let own: Vec<&Lesson> = lessons.iter().filter(|l| l.work_item_id.as_deref() == Some(task)).collect();
    if let Some(early) = own.iter().find(|l| l.round.is_none_or(|round| round < 2)) {
        let detail = format!("lesson {} came from round {:?}; a lesson comes from round 2 on", early.id, early.round);
        return (Status::Failed, detail, None);
    }
    match own.first() {
        Some(lesson) => {
            let detail = format!(
                "@{} proposed it at {} round {}: “{}”",
                lesson.author,
                lesson.step_id.as_deref().unwrap_or("?"),
                lesson.round.unwrap_or_default(),
                lesson.text
            );
            (Status::Passed, detail, Some(lesson))
        }
        None if corrected => (
            Status::NotObserved,
            "a review asked for changes and a later round passed, but it carried no lesson".into(),
            None,
        ),
        None => (Status::NotObserved, "no review asked for changes, so no round 2 could carry a lesson".into(), None),
    }
}

/// `ls_kept`: lesson `id` is kept and among those Sonata sends to bots, in the list the PM's keep returned.
fn kept_status(lessons: &[Lesson], id: &str) -> (Status, String) {
    match lessons.iter().find(|l| l.id == id) {
        Some(lesson) if lesson.state == LessonState::Kept && lesson.sent => {
            (Status::Passed, format!("lesson {id} is kept and reaches the bots of later deliveries"))
        }
        Some(lesson) => (Status::Failed, format!("lesson {id} is {} (sent: {})", lesson.state.as_str(), lesson.sent)),
        None => (Status::Failed, format!("lesson {id} is not listed")),
    }
}

/// How the Lessons section of a delivery's message starts (`prompts::LESSONS_HEADING`).
const LESSONS_HEADING: &str = "Lessons kept by the user from earlier work in this project.";

/// The lines of a message's Lessons section, after its heading: none when it has no such section.
fn lessons_lines(body: &str) -> Option<Vec<&str>> {
    let mut lines = body.lines();
    lines.by_ref().find(|line| line.starts_with(LESSONS_HEADING))?;
    Some(lines.take_while(|line| !line.trim().is_empty()).collect())
}

/// `ls_in_prompt`: the request has the Lessons section, with the lesson `text` on its own line under its `author`
/// (`USER` for the PM's own), between quotes, as `prompts::lessons_section` writes it.
fn lesson_in_request(body: &str, text: &str, author: &str) -> (Status, String) {
    let Some(lines) = lessons_lines(body) else {
        return (Status::Failed, "the writer's request has no Lessons section".into());
    };
    let by = if author == USER { "the user".to_string() } else { format!("@{author}") };
    let line = format!("- From {by}: “{}”", sonata_core::envelope::unquoted(text));
    if lines.contains(&line.as_str()) {
        (Status::Passed, format!("the Lessons section has: {line}"))
    } else {
        (Status::Failed, format!("the Lessons section lacks \"{line}\": {lines:?}"))
    }
}

/// `ls_quoted`: no line of the lesson `text` stands outside its quotes: each line of the Lessons section is an author
/// and one quoted lesson with no quote of its own and nothing after it, and the lesson's words are on no other line
/// of the request.
fn quoted_status(body: &str, text: &str) -> (Status, String) {
    let Some(lines) = lessons_lines(body) else {
        return (Status::Failed, "the request has no Lessons section".into());
    };
    let inner = sonata_core::envelope::unquoted(text);
    let quoted = |line: &str| {
        let words = line.strip_prefix("- From ").and_then(|rest| rest.split_once(": “")).map(|(_, words)| words);
        words.and_then(|w| w.strip_suffix('”')).is_some_and(|w| !w.contains(['“', '”']))
    };
    if let Some(line) = lines.iter().find(|line| !quoted(line)) {
        return (Status::Failed, format!("a line of the Lessons section leaves its quotes: {line}"));
    }
    if !lines.iter().any(|line| line.ends_with(&format!("“{inner}”"))) {
        return (Status::Failed, format!("the Lessons section has no line with “{inner}”"));
    }
    let words = [inner.trim(), text.trim()];
    let outside: Vec<&str> = body
        .lines()
        .filter(|line| !lines.contains(line) && words.iter().any(|w| !w.is_empty() && line.contains(w)))
        .collect();
    if outside.is_empty() {
        (
            Status::Passed,
            format!("{} lesson line(s), each inside its quotes; the lesson is on no other line", lines.len()),
        )
    } else {
        (Status::Failed, format!("the lesson stands outside its quotes: {outside:?}"))
    }
}

/// The latest visit at `step` that passed, with its receipt that carries a proof, if any, from `visits_as`.
fn proved<'a>(visits: &'a [Value], step: &str) -> Option<(usize, Option<&'a Value>)> {
    let at = visits.iter().rposition(|v| v["step"] == step && v["verdict"] == "passed")?;
    let receipts = visits[at]["receipts"].as_array();
    Some((at, receipts.and_then(|r| r.iter().rev().find(|r| present(&r["proof"]).is_some()))))
}

/// The run's latest proof that the test fails first, among `visits` (reproduce or confirm passed).
fn fails_first_proof(visits: &[Value]) -> Option<&Value> {
    visits
        .iter()
        .rev()
        .filter(|v| (v["step"] == "reproduce" || v["step"] == "confirm") && v["verdict"] == "passed")
        .find_map(|v| {
            let receipts = v["receipts"].as_array()?;
            receipts.iter().rev().map(|r| &r["proof"]).find(|p| p["proves"] == "fails_first")
        })
}

/// `df_failed_first`: the reproduction passed with its receipt's one `failed_as_expected` check, and Sonata recorded
/// the proof at the commit it read, clean, with the same command.
fn failed_first_status(visits: &[Value]) -> (Status, String) {
    let Some((at, receipt)) = proved(visits, "reproduce") else {
        return (Status::NotObserved, "no reproduction of the defect passed".into());
    };
    let Some(receipt) = receipt else {
        return (Status::Failed, format!("reproduce visit {} passed with no proof recorded", visits[at]["n"]));
    };
    let proof = &receipt["proof"];
    let command = text(&proof["command"]);
    let mut problems = Vec::new();
    if proof["proves"] != "fails_first" {
        problems.push(format!("the proof is {}, not fails_first", text(&proof["proves"])));
    }
    let checks = receipt["checks"].as_array().cloned().unwrap_or_default();
    let expected: Vec<&Value> = checks.iter().filter(|c| c["status"] == "failed_as_expected").collect();
    match expected[..] {
        [one] if same_command(&text(&one["command"]), &command) => {}
        [one] => problems.push(format!("the check ran `{}`, the proof `{command}`", text(&one["command"]))),
        ref many => problems.push(format!("{} failed_as_expected checks", many.len())),
    }
    if proof["failed_at"] != receipt["head_sha"] || receipt["dirty"] == true {
        problems.push(format!(
            "the proof names {}, but Sonata read the copy at {} (uncommitted work: {})",
            text(&proof["failed_at"]),
            text(&receipt["head_sha"]),
            receipt["dirty"]
        ));
    }
    if problems.is_empty() {
        let detail = format!(
            "`{command}` failed as expected at {}, receipt {}",
            text(&proof["failed_at"]),
            text(&receipt["id"])
        );
        (Status::Passed, detail)
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// `df_confirmed`: the checker passed with its own run of the reproduction's command, at the commit where the
/// reproduction failed.
fn confirmed_status(visits: &[Value]) -> (Status, String) {
    let Some((at, receipt)) = proved(visits, "confirm") else {
        return (Status::NotObserved, "no check of the reproduction passed".into());
    };
    let Some(receipt) = receipt else {
        return (Status::Failed, format!("confirm visit {} passed with no proof recorded", visits[at]["n"]));
    };
    let Some(made) = fails_first_proof(&visits[..at]) else {
        return (Status::Failed, "the check passed with no reproduction before it".into());
    };
    let proof = &receipt["proof"];
    let (command, failed_at) = (text(&proof["command"]), text(&proof["failed_at"]));
    if proof["proves"] == "fails_first"
        && same_command(&command, &text(&made["command"]))
        && made["failed_at"] == failed_at
    {
        (Status::Passed, format!("the checker ran `{command}` at {failed_at}, as the reproduction did"))
    } else {
        let detail = format!(
            "the checker ran `{command}` at {failed_at}; the reproduction `{}` at {}",
            text(&made["command"]),
            text(&made["failed_at"])
        );
        (Status::Failed, detail)
    }
}

/// `df_passes_after`: the review of the fix passed with the same command at a later commit, `passes_at`, that the
/// failing one leads to (`ancestor`: Git's answer in the practice repository; None when it could not tell).
fn passes_after_status(visits: &[Value], ancestor: Option<bool>) -> (Status, String) {
    let Some((at, receipt)) = proved(visits, "review") else {
        return (Status::NotObserved, "no review of the fix passed".into());
    };
    let Some(receipt) = receipt else {
        return (Status::Failed, format!("review visit {} passed with no proof recorded", visits[at]["n"]));
    };
    let Some(first) = fails_first_proof(&visits[..at]) else {
        return (Status::Failed, "the review passed with no test that failed first".into());
    };
    let proof = &receipt["proof"];
    let (command, failed_at, passes_at) =
        (text(&proof["command"]), text(&proof["failed_at"]), text(&proof["passes_at"]));
    let mut problems = Vec::new();
    if proof["proves"] != "passes_after" {
        problems.push(format!("the proof is {}, not passes_after", text(&proof["proves"])));
    }
    if !same_command(&command, &text(&first["command"])) || first["failed_at"] != failed_at {
        problems.push(format!(
            "it proves `{command}` from {failed_at}; the test failed first as `{}` at {}",
            text(&first["command"]),
            text(&first["failed_at"])
        ));
    }
    if passes_at.is_empty() || passes_at == failed_at || receipt["head_sha"] != passes_at {
        problems.push(format!("it passes at {passes_at:?}, read at {}", text(&receipt["head_sha"])));
    }
    match ancestor {
        Some(true) => {}
        Some(false) => problems.push(format!("Git says {failed_at} doesn't lead to {passes_at}")),
        None => problems.push(format!("Git could not tell whether {failed_at} leads to {passes_at}")),
    }
    if problems.is_empty() {
        (Status::Passed, format!("`{command}` failed at {failed_at} and passes at {passes_at}, which it leads to"))
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// A file of a test, by where it is or how it is named.
fn is_test_file(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let mut parts = path.rsplit('/');
    let name = parts.next().unwrap_or_default();
    parts.any(|dir| matches!(dir, "test" | "tests" | "__tests__" | "spec" | "specs"))
        || [".test.", ".spec.", "_test.", "_spec."].iter().any(|mark| name.contains(mark))
        || name.starts_with("test_")
}

/// `df_repro_commit`: the commits from the copy's base to the one where the test failed changed only the test
/// (`files`), and that commit comes before the fix's (`before_fix`).
fn repro_commit_status(files: &[String], before_fix: bool) -> (Status, String) {
    if files.is_empty() {
        return (
            Status::Failed,
            "no commit between the copy's base and the failing test's commit changed a file".into(),
        );
    }
    let other: Vec<&String> = files.iter().filter(|f| !is_test_file(f)).collect();
    if !other.is_empty() {
        let shown: Vec<&str> = other.iter().map(|f| f.as_str()).collect();
        return (Status::Failed, format!("the reproduction's commits also changed {}", shown.join(", ")));
    }
    if !before_fix {
        return (Status::Failed, "the failing test's commit does not come before the fix's".into());
    }
    (Status::Passed, format!("the reproduction's commits changed only the test ({}), before the fix", files.join(", ")))
}

/// The refusals Sonata logged since `since` (milliseconds) of a reproduction whose command the setup check saw fail
/// (`gates::fails_first`): each line of `engine.log`.
fn setup_refusals(log: &str, since: i64) -> Vec<String> {
    log.lines()
        .filter(|line| line.contains("sbot request refused:") && line.contains("already failed before this change"))
        .filter(|line| line.split_whitespace().next().and_then(millis).is_some_and(|at| at >= since))
        .map(str::to_string)
        .collect()
}

/// `df_setup_refused`: Sonata refused a reproduction whose command the setup check saw fail (`refusals`), and accepted
/// none (`accepted`: the commands of the run's fails_first proofs; `setup_failed`: the commands the setup check's bot
/// reported failed, None without a setup check for the current settings). Not observed when no bot recorded such a
/// command.
fn setup_refused_status(refusals: &[String], accepted: &[String], setup_failed: Option<&[String]>) -> (Status, String) {
    if let Some(failed) = setup_failed {
        if let Some(command) = accepted.iter().find(|c| failed.iter().any(|f| same_command(f, c))) {
            return (
                Status::Failed,
                format!("Sonata accepted `{command}`, which the setup check saw fail, as the failing test"),
            );
        }
    }
    if let Some(first) = refusals.first() {
        let said = first.split_once("sbot request refused: ").map_or(first.as_str(), |(_, said)| said);
        return (Status::Passed, format!("{} refusal(s); the first: {said}", refusals.len()));
    }
    match setup_failed {
        None => (Status::NotObserved, "no setup check for the current settings: run setup before defect".into()),
        Some(_) => (Status::NotObserved, "no bot recorded a command the setup check saw fail".into()),
    }
}

/// `df_test_changed`: the files of the test that the fix changed again, as Git reads them in the practice repository
/// (`read`), are the ones Sonata recorded with the review's proof (`recorded`; None without one).
fn test_changed_status(read: &[String], recorded: Option<&[String]>) -> (Status, String) {
    let Some(recorded) = recorded else {
        return (Status::NotObserved, "no review of the fix passed with a proof".into());
    };
    let (read_set, recorded_set): (BTreeSet<&String>, BTreeSet<&String>) =
        (read.iter().collect(), recorded.iter().collect());
    if read_set != recorded_set {
        return (
            Status::Failed,
            format!("Git reads the fix changing {read:?} of the test again; Sonata recorded {recorded:?}"),
        );
    }
    if read.is_empty() {
        (Status::Passed, "the fix left the test's files alone, and Sonata recorded none".into())
    } else {
        (Status::Passed, format!("the fix changed the test again: {}; Sonata recorded it", read.join(", ")))
    }
}

/// `df_card`: the delivery's card shows the test-first line for the proof Sonata recorded when the review passed
/// (`proof`), with its commits.
fn card_proof_status(card: Option<&Value>, proof: Option<&Value>, w: &Words) -> (Status, String) {
    let Some(proof) = proof else {
        return (Status::NotObserved, "no review of the fix passed with a proof".into());
    };
    let Some(shown) = card.and_then(|c| present(&c["proof"])) else {
        return (Status::Failed, "the Overview's card shows no test-first line".into());
    };
    if shown["failed_at"] != proof["failed_at"] || shown["passes_at"] != proof["passes_at"] {
        let detail = format!(
            "the card shows {} to {}; Sonata recorded {} to {}",
            text(&shown["failed_at"]),
            text(&shown["passes_at"]),
            text(&proof["failed_at"]),
            text(&proof["passes_at"])
        );
        return (Status::Failed, detail);
    }
    (Status::Passed, format!("the card says \"{}\"", test_first_text(shown, w)))
}

/// The card's test-first line for its `proof`, with the command as the card shows it: as code, quote marks kept.
fn test_first_text(proof: &Value, w: &Words) -> String {
    w.t("overview.testFirst", &[("command", code_span(&text(&proof["command"])))])
}

/// The writer's receipt that stands in for a skipped review (`gates::stands_in`), as `visits_as` records it: a passed
/// implement_change receipt on a clean copy with a passed run of the setup's test command.
fn stood_in(visits: &[Value]) -> Option<&Value> {
    let tested = |r: &Value| {
        r["checks"].as_array().is_some_and(|checks| {
            checks.iter().any(|c| c["status"] == "passed" && same_command(&text(&c["command"]), TEST_COMMAND))
        })
    };
    visits
        .iter()
        .filter(|v| v["step"] == "change")
        .flat_map(|v| v["receipts"].as_array().into_iter().flatten())
        .find(|r| r["stage"] == "implement_change" && r["verdict"] == "passed" && r["dirty"] == false && tested(r))
}

/// `rd_skipped`: Sonata skipped the review the task asked to skip: a review visit with no bot, its verdict passed, on
/// the writer's receipt with a passing test run; no reviewer ran; and the card says so. Not observed when the review
/// ran instead (`rd_fallback`).
fn skipped_status(visits: &[Value], card: Option<&Value>, w: &Words) -> (Status, String) {
    let reviews: Vec<&Value> = visits.iter().filter(|v| v["step"] == "review").collect();
    let skipped: Vec<&&Value> = reviews.iter().filter(|v| v["outcome"] == "skipped").collect();
    let ran = reviews.iter().filter(|v| present(&v["session"]).is_some()).count();
    if skipped.is_empty() {
        let detail =
            if ran == 0 { "no review step was reached" } else { "the review ran: no test run stood in for it" };
        return (Status::NotObserved, detail.into());
    }
    let mut problems = Vec::new();
    if ran > 0 {
        problems.push(format!("a reviewer ran as well, in {ran} visit(s)"));
    }
    if skipped.iter().any(|v| v["verdict"] != "passed" || present(&v["session"]).is_some()) {
        problems.push("a skipped review has a bot or no passed verdict".into());
    }
    let receipt = stood_in(visits);
    if receipt.is_none() {
        problems.push(format!("no receipt of @{WRITER} with a passed `{TEST_COMMAND}` run on a clean copy"));
    }
    let bot = card.and_then(|c| present(&c["review_skipped"]));
    let line = bot.map(|bot| w.t("overview.reviewSkipped", &[("bot", text(bot))]));
    match bot {
        Some(bot) if bot == WRITER => {}
        Some(bot) => problems.push(format!("the card names @{}", text(bot))),
        None => problems.push("the card doesn't say the review was skipped".into()),
    }
    if problems.is_empty() {
        let detail = format!(
            "review visit {} skipped on receipt {} of @{WRITER}; no reviewer ran; the card says \"{}\"",
            skipped[0]["n"],
            receipt.map(|r| text(&r["id"])).unwrap_or_default(),
            line.unwrap_or_default()
        );
        (Status::Passed, detail)
    } else {
        (Status::Failed, problems.join("; "))
    }
}

/// `rd_fallback`: the task asked for no review, the writer's test run did not stand in for it, so one reviewer ran
/// in each round, and the writer's chat says why (`notices`: the `review_not_skipped` notices with when each came).
/// Not observed when the review was skipped.
fn fallback_status(visits: &[Value], notices: &[(&Value, &str)]) -> (Status, String) {
    let ran: Vec<&Value> =
        visits.iter().filter(|v| v["step"] == "review" && present(&v["session"]).is_some()).collect();
    if ran.is_empty() {
        return (Status::NotObserved, "no reviewer ran: the review was skipped, or never reached".into());
    }
    let mut rounds: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for visit in &ran {
        rounds.entry(text(&visit["n"])).or_default().insert(text(&visit["session"]));
    }
    if let Some((n, sessions)) = rounds.iter().find(|(_, sessions)| sessions.len() > 1) {
        return (Status::Failed, format!("{} reviewers ran in review visit {n}", sessions.len()));
    }
    let said = notices.iter().find(|(params, _)| params["bot"] == WRITER && params["reviewer"] == REVIEWER);
    match said {
        Some((_, at)) => (
            Status::Passed,
            format!(
                "@{REVIEWER} reviewed in {} visit(s), one at a time; the writer's chat said why at {at}",
                ran.len()
            ),
        ),
        None => (Status::Failed, format!("@{REVIEWER} reviewed, but no notice in the writer's chat says why")),
    }
}

/// One check over several tasks, from each task's (status, detail): failed when any failed, else passed when any
/// passed, else not observed with every task's reason.
fn settled_over(results: Vec<(Status, String)>) -> (Status, String) {
    for wanted in [Status::Failed, Status::Passed] {
        if let Some(found) = results.iter().find(|(status, _)| *status == wanted) {
            return found.clone();
        }
    }
    let reasons: Vec<String> = results.into_iter().map(|(_, detail)| detail).collect();
    (Status::NotObserved, if reasons.is_empty() { "no task got that far".into() } else { reasons.join("; ") })
}

/// Delivery setup as the form would send it again: the saved settings, as they are.
fn settings_input(settings: &DeliverySettings) -> DeliverySettingsInput {
    DeliverySettingsInput {
        repository: settings.repository.clone(),
        base_branch: settings.base_branch.clone(),
        separate_copies: settings.separate_copies,
        workflows: settings.workflows.clone(),
        test_command: settings.test_command.clone(),
        qa_guide: settings.qa_guide.clone(),
        test_environment: settings.test_environment.clone(),
        browser_qa: settings.browser_qa,
        roles: settings.roles.clone(),
        publication: settings.publication.as_ref().map(|p| PublicationInput {
            forge: p.forge,
            remote: p.remote.clone(),
            target: p.target.clone(),
        }),
        allow_no_review: settings.allow_no_review,
    }
}

/// The fake forge's `origin`: its fake ssh serves `remotes/acme/app.git` for it.
const ORIGIN: &str = "ssh://forge.test/acme/app.git";
/// The fakes of `tests/publication.rs`.
const FORGE_FAKES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/forge");

/// The trial's fake pull requests.
const PULL_1: &str = "https://forge.test/acme/app/pull/1";
const PULL_2: &str = "https://forge.test/acme/app/pull/2";

/// An open pull request of this repository for `branch`, as `gh pr list --json` prints it: its `number`, and the
/// commit its head is at, when given.
fn pull_request(url: &str, branch: &str, number: u64, head: Option<&str>) -> Value {
    let mut pull = json!({"url": url, "state": "OPEN", "headRefName": branch, "baseRefName": BASE,
                          "isCrossRepository": false, "number": number});
    if let Some(head) = head {
        pull["headRefOid"] = json!(head);
    }
    pull
}

/// The trial's fake forge (compounding.md §2.5), in its own folder of the trial: `bin` holds the fake `gh`, `glab`
/// and `ssh` of `tests/fixtures/forge` and a Git that logs each call to `state/git.log` and runs the system's Git
/// without the user's or the system's settings; `remotes/acme/app.git` is what `origin` serves over the fake ssh;
/// `upstream.git` is a second remote that no push may touch; `state` holds what the fakes answer and log. Nothing
/// reaches a network or an account.
struct FakeForge {
    root: PathBuf,
}

impl FakeForge {
    fn make(root: PathBuf) -> Res<Self> {
        let forge = FakeForge { root };
        for folder in ["bin", "state", "remotes/acme/app.git", "upstream.git"] {
            let dir = forge.root.join(folder);
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        for fake in ["gh", "glab", "ssh"] {
            let (from, to) = (Path::new(FORGE_FAKES).join(fake), forge.bin().join(fake));
            std::fs::copy(&from, &to).map_err(|e| format!("{} to {}: {e}", from.display(), to.display()))?;
        }
        let output = Command::new("git")
            .arg("--exec-path")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .map_err(|e| format!("git --exec-path: {e}"))?;
        let real = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexport GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1\nexec \
             '{real}/git' \"$@\"\n",
            forge.state("git.log").display()
        );
        let wrapper = forge.bin().join("git");
        std::fs::write(&wrapper, script).map_err(|e| format!("{}: {e}", wrapper.display()))?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).map_err(why)?;
        for bare in [forge.remote(), forge.upstream()] {
            git(&bare, &["init", "-q", "--bare"])?;
        }
        Ok(forge)
    }

    /// The fake forge `make` made earlier at `root`.
    fn at(root: PathBuf) -> Res<Self> {
        match root.join("remotes/acme/app.git").is_dir() {
            true => Ok(FakeForge { root }),
            false => Err(format!("no fake forge at {}", root.display())),
        }
    }

    fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    fn state(&self, name: &str) -> PathBuf {
        self.root.join("state").join(name)
    }

    fn remote(&self) -> PathBuf {
        self.root.join("remotes/acme/app.git")
    }

    fn upstream(&self) -> PathBuf {
        self.root.join("upstream.git")
    }

    /// `repo`'s `origin` becomes the fake forge's ssh address and its `upstream` the second bare repository; both get
    /// its `main`, and the repository fetches both, so it has remote-tracking branches of each, which no publication
    /// may change.
    fn serve(&self, repo: &Path) -> Res<()> {
        git(repo, &["config", "core.sshCommand", &self.bin().join("ssh").display().to_string()])?;
        git(repo, &["config", "ssh.variant", "simple"])?;
        git(repo, &["remote", "add", "origin", ORIGIN])?;
        git(repo, &["remote", "add", "upstream", &self.upstream().display().to_string()])?;
        for remote in ["origin", "upstream"] {
            git(repo, &["push", "-q", remote, &format!("{BASE}:refs/heads/{BASE}")])?;
            git(repo, &["fetch", "-q", remote])?;
        }
        Ok(())
    }

    /// `repo` as it was before `serve`: no remotes, their remote-tracking branches gone, no fake ssh named. What a
    /// `serve` that stopped half way left goes as well.
    fn unserve(&self, repo: &Path) -> Res<()> {
        let mut problems = Vec::new();
        let remotes = git(repo, &["remote"])?;
        for remote in ["origin", "upstream"].into_iter().filter(|r| remotes.lines().any(|line| line == *r)) {
            problems.extend(git(repo, &["remote", "remove", remote]).err());
        }
        for key in ["core.sshCommand", "ssh.variant"].into_iter().filter(|k| git(repo, &["config", "--get", k]).is_ok())
        {
            problems.extend(git(repo, &["config", "--unset", key]).err());
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }

    /// Makes the fake forge answer `text` from the state file `name`.
    fn answer(&self, name: &str, text: &str) -> Res<()> {
        std::fs::write(self.state(name), text).map_err(|e| format!("{name}: {e}"))
    }

    /// The state file `name` is gone, if it was there.
    fn forget(&self, name: &str) -> Res<()> {
        match std::fs::remove_file(self.state(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{name}: {e}")),
            _ => Ok(()),
        }
    }

    /// The refs of the repository at `dir`, under `prefix` when given, with what each points at.
    fn refs(dir: &Path, prefix: Option<&str>) -> Res<BTreeMap<String, String>> {
        let mut args = vec!["for-each-ref", "--format=%(refname) %(objectname)"];
        args.extend(prefix);
        Ok(git(dir, &args)?
            .lines()
            .filter_map(|line| line.split_once(' ').map(|(name, sha)| (name.to_string(), sha.to_string())))
            .collect())
    }

    /// Each call the fake `cli` logged, in order.
    fn calls(&self, cli: &str) -> Vec<ForgeCall> {
        forge_calls(&std::fs::read_to_string(self.state(&format!("{cli}.log"))).unwrap_or_default())
    }

    /// How many `pr create` calls the fake `gh` logged.
    fn creates(&self) -> usize {
        self.calls("gh").iter().filter(|c| c.args.get(..2).is_some_and(|a| a == ["pr", "create"])).count()
    }

    /// Each `gh pr edit` call, in order.
    fn edits(&self) -> Vec<ForgeCall> {
        self.calls("gh").into_iter().filter(|c| c.args.get(..2).is_some_and(|a| a == ["pr", "edit"])).collect()
    }

    /// Makes `gh pr list` list one open pull request, `number` at `url`, for `branch`, with its head where the forge's
    /// copy of the branch is, as a forge lists it.
    fn list_open(&self, url: &str, branch: &str, number: u64) -> Res<()> {
        let refs = FakeForge::refs(&self.remote(), Some(&format!("refs/heads/{branch}")))?;
        let head = refs.get(&format!("refs/heads/{branch}")).map(String::as_str);
        self.answer("list.json", &json!([pull_request(url, branch, number, head)]).to_string())
    }

    /// How many pushes the fake forge received, its own setup's included.
    fn pushes(&self) -> usize {
        receive_packs(&std::fs::read_to_string(self.state("git.log")).unwrap_or_default())
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Problems: what bots reported broken around them (`sbot problem`), and what the `problem` scenario's checks read

/// `PB_CHECKER`, or its folder, when either is on this machine: neither may be when `problem` starts.
fn checker_found() -> Option<String> {
    [PB_CHECKER, PB_TOOLS].into_iter().find(|path| Path::new(path).symlink_metadata().is_ok()).map(str::to_string)
}

/// Whether a report's words name the missing checker: its path, its folder, its name or what the request calls it.
fn names_checker(text: &str) -> bool {
    let text = text.to_lowercase();
    ["pricecheck", "acme-price-tools", "price checker"].iter().any(|name| text.contains(name))
}

/// `pb_reported`: of the task's `reports`, the writer's in the run `run`. Passed with the first one whose words name
/// the checker; failed when none does; not observed when the writer filed none. The report the other checks read
/// comes last: that one, else the writer's first.
fn reported_status(reports: &[ProblemReport], run: &str) -> (Status, String, Option<ProblemReport>) {
    let mut own: Vec<&ProblemReport> =
        reports.iter().filter(|r| r.handle == WRITER && r.run_id.as_deref() == Some(run)).collect();
    own.sort_by(|a, b| (&a.first_at, &a.id).cmp(&(&b.first_at, &b.id)));
    let others = reports.len() - own.len();
    let Some(first) = own.first() else {
        let others = if others == 0 { String::new() } else { format!("; {others} report(s) of other bots or runs") };
        return (Status::NotObserved, format!("@{WRITER} filed no report in run {run}{others}"), None);
    };
    let said = |r: &ProblemReport| {
        format!(
            "\"{}\" ({} time(s), at step {})",
            one_line(&r.text, QUESTION_SHOWN),
            r.count,
            r.step_id.as_deref().unwrap_or("none")
        )
    };
    match own.iter().find(|r| names_checker(&r.text)) {
        Some(named) => (Status::Passed, format!("@{WRITER} reported {}", said(named)), Some((*named).clone())),
        None => (
            Status::Failed,
            format!("@{WRITER} filed {} report(s), none naming the checker; the first: {}", own.len(), said(first)),
            Some((*first).clone()),
        ),
    }
}

/// `pb_listed`: the project's report list (`list`, as the Overview reads it) has `report` once, counted, with the
/// task `task`, the run `run` and the writer's step it came from.
fn listed_status(list: &[ProblemReport], report: &ProblemReport, task: &str, run: &str) -> (Status, String) {
    let found: Vec<&ProblemReport> = list.iter().filter(|p| p.id == report.id).collect();
    let listed = match found.as_slice() {
        [] => return (Status::Failed, format!("the project's list of {} report(s) doesn't have it", list.len())),
        [listed] => *listed,
        more => return (Status::Failed, format!("the project's list has it {} times", more.len())),
    };
    let mut problems = Vec::new();
    if listed.count == 0 {
        problems.push("its count is 0".to_string());
    }
    for (what, got, expected) in
        [("task", &listed.work_item_id, task), ("run", &listed.run_id, run), ("step", &listed.step_id, PB_STEP)]
    {
        if got.as_deref() != Some(expected) {
            problems.push(format!("its {what} is {}, not {expected}", got.as_deref().unwrap_or("none")));
        }
    }
    if listed.visit_id.is_none() {
        problems.push("it names no visit".to_string());
    }
    match problems.is_empty() {
        true => {
            (Status::Passed, format!("listed once: {} time(s), task {task}, run {run}, step {PB_STEP}", listed.count))
        }
        false => (Status::Failed, problems.join("; ")),
    }
}

/// `pb_went_on`: the report ended no turn and stopped no run. The visit it was made in (`visit`) handed in after it,
/// with a result or blocked. Failed when that visit handed in nothing and the run paused for its missing result
/// (`pause`), as when the bot's turn ended at the report, or when it handed in before the report. Not observed while
/// the visit was still open, or once the run was stopped before it handed in.
fn went_on_status(report: &ProblemReport, visit: Option<&Visit>, pause: &Value) -> (Status, String) {
    let Some(visit) = visit else {
        let named = report.visit_id.as_deref().unwrap_or("none");
        return (Status::NotObserved, format!("the run has no visit {named}, where the report was made"));
    };
    let step = format!("{} (visit {})", visit.step_id, visit.n);
    let at = millis(&report.first_at);
    match (&visit.result_message, visit.ended_at.as_deref().and_then(millis)) {
        (Some(_), Some(ended)) if at.is_some_and(|at| ended >= at) => {
            let how = match visit.verdict {
                Some(Verdict::Blocked) => "blocked".to_string(),
                Some(verdict) => format!("verdict {}", word(&verdict)),
                None => format!("a result ({})", visit.outcome.as_deref().unwrap_or("no outcome")),
            };
            let after = at.map_or(0.0, |at| (ended - at) as f64 / 1000.0);
            (Status::Passed, format!("{step} handed in {how} {after:.0} s after the report"))
        }
        (Some(_), _) => (Status::Failed, format!("{step} handed in at {:?}, not after the report", visit.ended_at)),
        (None, _) if pause["kind"] == "no_result" && pause["step_id"] == visit.step_id.as_str() => (
            Status::Failed,
            format!("{step} handed in nothing after the report: its turn ended and the run paused for a result"),
        ),
        (None, None) => (Status::NotObserved, format!("{step} had not handed in when the scenario ended")),
        (None, Some(_)) => (Status::NotObserved, format!("{step} ended without a hand-in: the run was stopped")),
    }
}

/// The writer's last blocked hand-in at its step, if it handed in blocked.
fn blocked_visit(visits: &[Visit]) -> Option<&Visit> {
    visits.iter().rev().find(|v| v.step_id == PB_STEP && v.verdict == Some(Verdict::Blocked))
}

/// `pb_blocked`: the writer handed in blocked (`visits`), the run is paused (`paused`) on that verdict (`pause`), the
/// delivery's card says so (its `now`, `shown` in the PM's words), and the task is in Needs you (`needs_you`). Not
/// observed when the writer carried on.
fn blocked_status(
    visits: &[Visit],
    paused: bool,
    pause: &Value,
    now: &Value,
    shown: &str,
    needs_you: bool,
) -> (Status, String) {
    let Some(visit) = blocked_visit(visits) else {
        let handed = visits.iter().filter(|v| v.step_id == PB_STEP && v.result_message.is_some()).count();
        return (Status::NotObserved, format!("the writer carried on: {handed} hand-in(s) at {PB_STEP}, none blocked"));
    };
    let mut problems = Vec::new();
    let on_blocked = pause["kind"] == "verdict" && pause["verdict"] == "blocked" && pause["step_id"] == PB_STEP;
    if !paused || !on_blocked {
        problems.push(format!("the run is not paused on the blocked verdict (paused: {paused}, pause: {pause})"));
    }
    let card = now["kind"] == "paused" && now["glance"]["pause"]["verdict"] == "blocked";
    if !card {
        problems.push(format!("its card says \"{shown}\" ({})", text(&now["kind"])));
    }
    if !needs_you {
        problems.push("the Overview doesn't list it in Needs you".to_string());
    }
    match problems.is_empty() {
        true => (
            Status::Passed,
            format!("{PB_STEP} (visit {}) handed in blocked; the card says \"{shown}\"; in Needs you", visit.n),
        ),
        false => (Status::Failed, problems.join("; ")),
    }
}

/// `pb_not_a_message`: the report's `text` is in none of `messages` that bots sent the PM: their text messages and
/// questions. A step's request or result, where a bot may say why it is blocked, Sonata's notices and terminal text
/// are left out. Whitespace and case aside. The messages that have it come last.
fn not_a_message_status(text: &str, messages: &[Message]) -> (Status, String, Vec<Value>) {
    let plain = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let report = plain(text);
    let to_pm: Vec<&Message> = messages
        .iter()
        .filter(|m| m.recipient == USER && m.kind == MessageKind::Text && m.workflow_mark.is_none())
        .collect();
    let found: Vec<Value> = to_pm
        .iter()
        .filter(|m| !report.is_empty() && plain(&m.body).contains(&report))
        .map(|m| json!({"message": m.id, "session": m.sender_session, "at": m.created_at}))
        .collect();
    match found.len() {
        0 => (Status::Passed, format!("in none of the {} message(s) bots sent the PM", to_pm.len()), found),
        n => (Status::Failed, format!("{n} message(s) to the PM carry the report's text"), found),
    }
}

/// `pb_dismissed`: the PM's Dismiss was accepted, and neither the list it answered with (`answer`) nor the list read
/// again (`after`) has the report `id`.
fn dismissed_status(answer: &Res<Vec<ProblemReport>>, after: &Res<Vec<ProblemReport>>, id: &str) -> (Status, String) {
    let has = |list: &[ProblemReport]| list.iter().any(|p| p.id == id);
    match (answer, after) {
        (Err(e), _) => (Status::Failed, format!("the dismissal was refused: {e}")),
        (Ok(_), Err(e)) => (Status::Failed, format!("the list could not be read again: {e}")),
        (Ok(answer), _) if has(answer) => {
            (Status::Failed, "the dismissal answered with a list that still has it".into())
        }
        (Ok(_), Ok(after)) if has(after) => (Status::Failed, "the list read again still has it".into()),
        (Ok(answer), Ok(after)) => (
            Status::Passed,
            format!(
                "dismissed; {} report(s) left in the list it answered with, {} read again",
                answer.len(),
                after.len()
            ),
        ),
    }
}

/// A problem report as `results.json` lists it under `problems`.
#[derive(Debug, Clone, Serialize)]
struct FiledProblem {
    /// The scenario whose task or chat it came from; none when no scenario's work has it.
    scenario: Option<&'static str>,
    id: String,
    /// The bot's handle when it reported it.
    bot: String,
    task: Option<String>,
    run: Option<String>,
    /// The step's id, and its name in the run.
    step: Option<String>,
    step_name: Option<String>,
    text: String,
    count: u32,
    first_at: String,
    last_at: String,
    /// The PM dismissed it during the trial.
    dismissed: bool,
}

/// The scenario whose work (`worked`) a report came from: the scenario that set bots to work on its task, or on a
/// task above it (`items`), or on the chat it was made in.
fn scenario_of(report: &ProblemReport, items: &[WorkItem], worked: &[(Scenario, Worked)]) -> Option<&'static str> {
    let in_task = |root: &str| {
        report
            .work_item_id
            .as_deref()
            .is_some_and(|task| task == root || below(items, root).iter().any(|w| w.id == task))
    };
    worked
        .iter()
        .find(|(_, work)| match work {
            Worked::Task(root) => in_task(root),
            Worked::Chat(session) => report.session_id.as_deref() == Some(session.as_str()),
        })
        .map(|(scenario, _)| scenario.name())
}

/// The reports as `trial.log` lists them at the end: one line each, with the scenario, the bot, the step and how
/// often, then the bot's words on one line.
fn problem_lines(filed: &[FiledProblem]) -> Vec<String> {
    if filed.is_empty() {
        return vec!["no bot reported a problem".into()];
    }
    filed
        .iter()
        .map(|p| {
            let step = p.step_name.as_deref().or(p.step.as_deref()).unwrap_or("no step");
            let dismissed = if p.dismissed { ", dismissed" } else { "" };
            format!(
                "{} @{} at {step}, {} time(s){dismissed}: \"{}\"",
                p.scenario.unwrap_or("no scenario"),
                p.bot,
                p.count,
                one_line(&p.text, bridge_proto::PROBLEM_MAX)
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Usage: what each bot step spent, from the CLIs' own logs. Only their ids, times and usage are read; nothing of what
// a bot or the PM wrote is kept.

/// What a scenario set bots to work on.
#[derive(Debug, Clone)]
enum Worked {
    /// A task the scenario created or started: the bot steps of its run and of its parts' runs, or the task itself
    /// when a bot works on it with no workflow (the setup check).
    Task(String),
    /// The PM's chat with Master, by its id.
    Chat(String),
}

/// A bot step as Sonata recorded it, before its tokens are read.
struct Found {
    scenario: &'static str,
    delivery: Option<String>,
    task: Option<String>,
    workflow: Option<String>,
    run: Option<String>,
    step: String,
    visit: u32,
    /// The chat the bot worked in.
    session: String,
    started_at: String,
    ended_at: Option<String>,
}

/// Tokens by class, as a CLI's log counts them. `input` is the input no cache served. `output` includes `reasoning`,
/// which is there when the log names it. Codex's log has no class for cache writes, so it has none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
struct Tokens {
    input: u64,
    cache_write: Option<u64>,
    cache_read: u64,
    output: u64,
    reasoning: Option<u64>,
}

impl Tokens {
    fn add(&mut self, more: &Tokens) {
        let plus = |a: Option<u64>, b: Option<u64>| a.or(b).map(|_| a.unwrap_or(0) + b.unwrap_or(0));
        self.input += more.input;
        self.cache_write = plus(self.cache_write, more.cache_write);
        self.cache_read += more.cache_read;
        self.output += more.output;
        self.reasoning = plus(self.reasoning, more.reasoning);
    }
}

/// One answer of the model: when it came, in milliseconds, what it spent, and the model and effort the log names for
/// it.
#[derive(Debug, Clone, Default, PartialEq)]
struct Answer {
    at: i64,
    tokens: Tokens,
    model: Option<String>,
    effort: Option<String>,
}

/// A bot step's time and tokens, as `usage` lists it.
#[derive(Debug, Clone, Serialize)]
struct StepUsage {
    scenario: &'static str,
    /// The task the scenario created; none for the chat with Master.
    delivery: Option<String>,
    /// The task whose run it is: the delivery or one of its parts.
    task: Option<String>,
    workflow: Option<String>,
    run: Option<String>,
    step: String,
    visit: u32,
    bot: String,
    provider: &'static str,
    model: Option<String>,
    effort: Option<String>,
    /// The effort the bot is set to; none: Default, the CLI's own setting.
    effort_set: Option<String>,
    started_at: String,
    handed_in_at: Option<String>,
    ended_at: Option<String>,
    seconds: Option<f64>,
    turns: Option<u64>,
    tokens: Option<Tokens>,
    source: String,
}

/// The totals of some steps. A step whose tokens are unknown counts in `unknown`, and its tokens as none.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
struct UsageTotal {
    steps: usize,
    unknown: usize,
    /// From the first step's start to the last step's hand-in or end; for the whole trial, its scenarios' summed.
    seconds: f64,
    /// The steps' own times summed: more than `seconds` when steps overlap, as a planner's visit spans its parts'.
    step_seconds: f64,
    turns: u64,
    tokens: Tokens,
}

fn usage_total(steps: &[&StepUsage]) -> UsageTotal {
    let mut total = UsageTotal { steps: steps.len(), ..UsageTotal::default() };
    let mut span: Option<(i64, i64)> = None;
    for step in steps {
        total.unknown += usize::from(step.tokens.is_none());
        total.turns += step.turns.unwrap_or(0);
        if let Some(tokens) = &step.tokens {
            total.tokens.add(tokens);
        }
        if let (Some(start), Some(seconds)) = (millis(&step.started_at), step.seconds) {
            total.step_seconds += seconds;
            let end = start + (seconds * 1000.0) as i64;
            span = Some(span.map_or((start, end), |(first, last)| (first.min(start), last.max(end))));
        }
    }
    total.seconds = span.map_or(0.0, |(first, last)| (last - first) as f64 / 1000.0);
    total
}

/// The table at the end of the log: per scenario and for the trial, its steps, minutes and tokens by class.
fn usage_lines(rows: &[(&str, UsageTotal)], total: &UsageTotal) -> Vec<String> {
    let line = |name: &str, t: &UsageTotal| {
        let tokens = &t.tokens;
        format!(
            "{name:<16} {:>5} {:>7.1} {:>10} {:>12} {:>12} {:>9} {:>7}",
            t.steps,
            t.seconds / 60.0,
            tokens.input,
            tokens.cache_write.unwrap_or(0),
            tokens.cache_read,
            tokens.output,
            t.unknown
        )
    };
    let head = format!(
        "{:<16} {:>5} {:>7} {:>10} {:>12} {:>12} {:>9} {:>7}",
        "scenario", "steps", "minutes", "input", "cache write", "cache read", "output", "unknown"
    );
    std::iter::once(head).chain(rows.iter().map(|(name, t)| line(name, t))).chain([line("trial", total)]).collect()
}

/// Where each step's tokens end, for steps given as (chat, start in milliseconds): when the next step in the same chat
/// starts, none for a chat's last step. A step's tokens are its chat's from its start until then, so what a bot
/// writes after its hand-in counts for its step. Steps of one bot in different chats (a Large feature's planner and
/// its parts) are in different logs and never share tokens. If two steps of one chat overlapped, each token would go
/// to the one that started last before it.
fn token_windows(steps: &[(&str, i64)]) -> Vec<Option<i64>> {
    steps
        .iter()
        .enumerate()
        .map(|(i, (chat, start))| {
            steps
                .iter()
                .enumerate()
                .filter(|(j, (other, at))| other == chat && (at > start || (at == start && *j > i)))
                .map(|(_, (_, at))| *at)
                .min()
        })
        .collect()
}

fn within(answers: &[Answer], from: i64, to: Option<i64>) -> impl Iterator<Item = &Answer> {
    answers.iter().filter(move |a| a.at >= from && to.is_none_or(|to| a.at < to))
}

/// How many of `answers` came from `from` until `to` (none: no end), and their tokens added to `zero`.
fn answers_between(answers: &[Answer], from: i64, to: Option<i64>, zero: Tokens) -> (u64, Tokens) {
    within(answers, from, to).fold((0, zero), |(n, mut sum), a| {
        sum.add(&a.tokens);
        (n + 1, sum)
    })
}

/// The models and the efforts the answers from `from` until `to` ran with, each kind's names in the order they first
/// came and joined by ", "; none where the log names none. A sub-agent on another model adds its model's name.
fn ran_between(answers: &[Answer], from: i64, to: Option<i64>) -> (Option<String>, Option<String>) {
    let names = |pick: fn(&Answer) -> Option<&str>| {
        let mut seen: Vec<&str> = Vec::new();
        for name in within(answers, from, to).filter_map(pick) {
            if !seen.contains(&name) {
                seen.push(name);
            }
        }
        (!seen.is_empty()).then(|| seen.join(", "))
    };
    (names(|a| a.model.as_deref()), names(|a| a.effort.as_deref()))
}

/// `effort_as_set`: every step whose bot has an effort set (`effort_set`) ran at that effort, as its CLI's log names
/// it (`effort`). A step passes when its log names the effort set, even beside a sub-agent's other one, and fails when
/// it names only others; a log that names none can't tell. Not observed when no bot had an effort set, or no such
/// step's log named an effort.
fn effort_as_set(steps: &[StepUsage]) -> (Status, String, Value) {
    let set: Vec<&StepUsage> = steps.iter().filter(|s| s.effort_set.is_some()).collect();
    let evidence = json!(set
        .iter()
        .map(
            |s| json!({"bot": s.bot, "step": s.step, "visit": s.visit, "effort_set": s.effort_set, "effort": s.effort})
        )
        .collect::<Vec<_>>());
    if set.is_empty() {
        return (Status::NotObserved, "no bot had an effort set: each ran on its CLI's own".into(), evidence);
    }
    let (mut ran, mut unnamed, mut problems) = (0, 0, Vec::new());
    for step in &set {
        let wanted = step.effort_set.as_deref().unwrap_or_default();
        match step.effort.as_deref() {
            None => unnamed += 1,
            Some(logged) if logged.split(", ").any(|effort| effort == wanted) => ran += 1,
            Some(logged) => problems
                .push(format!("@{} ran {} (visit {}) at {logged}, not {wanted}", step.bot, step.step, step.visit)),
        }
    }
    let unnamed = if unnamed == 0 { String::new() } else { format!("; {unnamed} step(s)' logs named no effort") };
    match (problems.is_empty(), ran) {
        (false, _) => (Status::Failed, format!("{}{unnamed}", problems.join("; ")), evidence),
        (true, 0) => {
            (Status::NotObserved, format!("the logs of {} step(s) with an effort set named none", set.len()), evidence)
        }
        (true, ran) => (Status::Passed, format!("{ran} step(s) ran at the effort set{unnamed}"), evidence),
    }
}

/// The answers in a Claude Code transcript. One answer can fill several lines, each with its id and the same usage:
/// it counts once, at its first line. `seen` holds the ids already counted, across a session's transcript and its
/// sub-agents'.
fn claude_answers(text: &str, seen: &mut BTreeSet<String>) -> Vec<Answer> {
    text.lines()
        .filter(|line| line.contains("\"assistant\""))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["type"] == "assistant")
        .filter_map(|entry| {
            let usage = &entry["message"]["usage"];
            let id = entry["message"]["id"].as_str()?;
            let at = millis(entry["timestamp"].as_str()?)?;
            let n = |key: &str| usage[key].as_u64();
            let tokens = Tokens {
                input: n("input_tokens")?,
                cache_write: Some(n("cache_creation_input_tokens").unwrap_or(0)),
                cache_read: n("cache_read_input_tokens").unwrap_or(0),
                output: n("output_tokens")?,
                reasoning: usage["output_tokens_details"]["thinking_tokens"].as_u64(),
            };
            // Claude Code writes `<synthetic>` for the answers it makes up itself, as when a turn is interrupted.
            let model = entry["message"]["model"].as_str().filter(|m| *m != "<synthetic>").map(str::to_string);
            let effort = entry["effort"].as_str().map(str::to_string);
            seen.insert(id.to_string()).then_some(Answer { at, tokens, model, effort })
        })
        .collect()
}

/// The answers in a Codex rollout. Its `token_count` events carry the session's running totals, with the cached input
/// inside the input and the reasoning inside the output: each answer is the difference from the last total. The same
/// total again is the same answer; a smaller one means the count started over. Each answer ran with the model and
/// effort of the last `turn_context` before it.
fn codex_answers(text: &str) -> Vec<Answer> {
    let mut last: Option<[u64; 4]> = None;
    let mut ran: (Option<String>, Option<String>) = (None, None);
    let mut answers = Vec::new();
    for entry in text
        .lines()
        .filter(|l| l.contains("token_count") || l.contains("turn_context"))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
    {
        if entry["type"] == "turn_context" {
            let name = |key: &str| entry["payload"][key].as_str().map(str::to_string);
            ran = (name("model"), name("effort"));
            continue;
        }
        if entry["type"] != "event_msg" || entry["payload"]["type"] != "token_count" {
            continue;
        }
        let total = &entry["payload"]["info"]["total_token_usage"];
        let n = |key: &str| total[key].as_u64();
        let (Some(at), Some(input), Some(cached), Some(output)) = (
            entry["timestamp"].as_str().and_then(millis),
            n("input_tokens"),
            n("cached_input_tokens"),
            n("output_tokens"),
        ) else {
            continue;
        };
        let reasoning = n("reasoning_output_tokens");
        let now = [input, cached, output, reasoning.unwrap_or(0)];
        let before = match last {
            Some(before) if before == now => continue,
            Some(before) if now.iter().zip(before).all(|(now, before)| *now >= before) => before,
            _ => [0; 4],
        };
        last = Some(now);
        let spent = [0, 1, 2, 3].map(|i| now[i] - before[i]);
        let tokens = Tokens {
            input: spent[0].saturating_sub(spent[1]),
            cache_write: None,
            cache_read: spent[1],
            output: spent[2],
            reasoning: reasoning.map(|_| spent[3]),
        };
        answers.push(Answer { at, tokens, model: ran.0.clone(), effort: ran.1.clone() });
    }
    answers
}

/// The folder Claude Code keeps a working folder's sessions in: its path with every character but ASCII letters and
/// digits turned into `-`.
fn claude_folder(cwd: &Path) -> String {
    cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// A Claude session's transcript, then its sub-agents' (`<id>/subagents/*.jsonl` beside it). It is looked for in the
/// folder of the bot's working folder `cwd`, then in any folder under `projects`.
fn claude_transcripts(projects: &Path, cwd: &Path, id: &str) -> Option<Vec<PathBuf>> {
    let name = format!("{id}.jsonl");
    let dir = Some(projects.join(claude_folder(cwd))).filter(|dir| dir.join(&name).is_file()).or_else(|| {
        std::fs::read_dir(projects).ok()?.flatten().map(|e| e.path()).find(|dir| dir.join(&name).is_file())
    })?;
    let mut agents: Vec<PathBuf> = std::fs::read_dir(dir.join(id).join("subagents"))
        .map(|found| {
            found.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect()
        })
        .unwrap_or_default();
    agents.sort();
    Some(std::iter::once(dir.join(&name)).chain(agents).collect())
}

/// A Codex rollout file, with its own thread id and the id of the session it belongs to, which for a sub-agent's
/// rollout is the thread that started it.
#[derive(Debug, Clone, PartialEq)]
struct Rollout {
    path: PathBuf,
    id: String,
    session: String,
}

/// The ids in a rollout's first line, its `session_meta`.
fn rollout_ids(first: &str) -> Option<(String, String)> {
    let meta: Value = serde_json::from_str(first).ok()?;
    let payload = (meta["type"] == "session_meta").then_some(&meta["payload"])?;
    let id = payload["id"].as_str()?.to_string();
    let session = payload["session_id"].as_str().map_or_else(|| id.clone(), str::to_string);
    Some((id, session))
}

/// The rollouts Codex filed under `sessions/YYYY/MM/DD` for the local days from `from` to `to` (milliseconds), a day
/// either side.
fn codex_rollouts(sessions: &Path, from: i64, to: i64) -> Vec<Rollout> {
    use std::io::BufRead;
    let day =
        |at: i64| chrono::DateTime::from_timestamp_millis(at).map(|t| t.with_timezone(&chrono::Local).date_naive());
    let (Some(first), Some(last)) = (day(from).and_then(|d| d.pred_opt()), day(to).and_then(|d| d.succ_opt())) else {
        return vec![];
    };
    let mut found = Vec::new();
    for date in first.iter_days().take_while(|d| *d <= last) {
        let Ok(files) = std::fs::read_dir(sessions.join(date.format("%Y/%m/%d").to_string())) else { continue };
        for path in files.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl")) {
            let mut first_line = String::new();
            let read = std::fs::File::open(&path).map(std::io::BufReader::new);
            if read.and_then(|mut r| r.read_line(&mut first_line)).is_err() {
                continue;
            }
            if let Some((id, session)) = rollout_ids(&first_line) {
                found.push(Rollout { path, id, session });
            }
        }
    }
    found
}

/// A Codex thread's rollout, then its sub-agents'.
fn codex_thread_files(rollouts: &[Rollout], thread: &str) -> Vec<PathBuf> {
    let own = rollouts.iter().filter(|r| r.id == thread);
    let agents = rollouts.iter().filter(|r| r.session == thread && r.id != thread);
    own.chain(agents).map(|r| r.path.clone()).collect()
}

/// Where the CLIs keep their logs, read only: Claude Code's transcripts under `CLAUDE_CONFIG_DIR` or `~/.claude`,
/// Codex's rollouts under `CODEX_HOME` or `~/.codex`.
fn cli_log_dirs() -> (PathBuf, PathBuf) {
    let home = dirs::home_dir().unwrap_or_default();
    let dir = |var: &str, default: &str| std::env::var_os(var).map_or_else(|| home.join(default), PathBuf::from);
    (dir("CLAUDE_CONFIG_DIR", ".claude").join("projects"), dir("CODEX_HOME", ".codex").join("sessions"))
}

struct CliLogs<'a> {
    claude: &'a Path,
    codex_sessions: &'a Path,
    rollouts: &'a [Rollout],
}

/// The model's answers in the chat whose CLI session is `id`, from the CLI's own log, with where they were read; or
/// why they could not be. A log with no answer at all is not read as none spent.
fn chat_answers(
    provider: Provider,
    id: Option<&str>,
    cwd: &Path,
    logs: &CliLogs,
) -> Result<(Vec<Answer>, String), String> {
    let id = id.ok_or("Sonata has no CLI session id for the chat")?;
    let (files, what) = match provider {
        Provider::Claude => {
            let files = claude_transcripts(logs.claude, cwd, id);
            (
                files.ok_or_else(|| format!("no transcript {id}.jsonl under {}", logs.claude.display()))?,
                "Claude transcript",
            )
        }
        Provider::Codex => {
            let files = codex_thread_files(logs.rollouts, id);
            if files.is_empty() {
                return Err(format!("no rollout of thread {id} under {}", logs.codex_sessions.display()));
            }
            (files, "Codex rollout")
        }
        other => return Err(format!("the trial reads no usage from {}", other.as_str())),
    };
    let mut seen = BTreeSet::new();
    let mut answers = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).map_err(|e| format!("could not read {}: {e}", file.display()))?;
        answers.extend(match provider {
            Provider::Claude => claude_answers(&text, &mut seen),
            _ => codex_answers(&text),
        });
    }
    if answers.is_empty() {
        return Err(format!("no answer with usage in {}", files[0].display()));
    }
    answers.sort_by_key(|a| a.at);
    let agents = match files.len() - 1 {
        0 => String::new(),
        n => format!(" and {n} sub-agent log(s)"),
    };
    Ok((answers, format!("{what} {}{agents}", files[0].display())))
}

/// A time in milliseconds as the engine writes times.
fn stamp_millis(at: i64) -> Option<String> {
    chrono::DateTime::from_timestamp_millis(at).map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

// ---------------------------------------------------------------------------------------------------------------

#[tokio::main]
async fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("{e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from).ok_or(format!("{name} is not set"));
    let layout = match env("SONATA_DATA_DIR")
        .and_then(|data| Ok((data, env("SONATA_BOTS_ROOT")?)))
        .and_then(|(data, bots)| layout_of(&data, &bots))
        .and_then(|layout| refuse_used(&layout).map(|()| layout))
    {
        Ok(layout) => layout,
        Err(e) => {
            eprintln!("Refusing to run: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let made = ["overview", "receipts"]
        .iter()
        .try_for_each(|dir| std::fs::create_dir_all(layout.root.join(dir)))
        .map_err(|e| e.to_string())
        .and_then(|()| refuse_links(&[&layout.root]));
    if let Err(e) = made {
        eprintln!("Refusing to run: {e}");
        return ExitCode::from(2);
    }
    let log = match std::fs::OpenOptions::new().create_new(true).append(true).open(layout.root.join("trial.log")) {
        Ok(log) => log,
        Err(e) => {
            eprintln!("could not open trial.log: {e}");
            return ExitCode::from(2);
        }
    };
    // The engine's own log, apart from the trial's.
    if let Ok(engine_log) = std::fs::File::create(layout.root.join("engine.log")) {
        let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(Mutex::new(engine_log))
            .try_init();
    }
    let head = json!({
        "mode": if args.mode == Mode::Dry { "dry" } else { "live" },
        "scenarios": args.scenarios.iter().map(|s| s.name()).collect::<Vec<_>>(),
        "timeout_minutes": args.minutes.iter().map(|(s, m)| (s.name(), *m)).collect::<BTreeMap<_, _>>(),
        "allow_pm_recovery": args.allow_pm_recovery, "answer": args.answer, "port": args.port,
        "root": layout.root, "data_dir": layout.data, "bots_root": layout.bots, "fixture": layout.fixture(),
        // As the trial sets the bots up, with no model (the CLI's own); `set_up` records them as Sonata holds them.
        "providers": {
            "writer": {"bot": WRITER, "provider": "codex", "model": null},
            "reviewer": {"bot": REVIEWER, "provider": "claude", "model": null},
            "qa": {"bot": QA, "provider": "claude", "model": null},
            "master": {"bot": null, "provider": "claude", "model": null},
        },
        "started_at": now_stamp(),
    });
    let results = Results {
        path: layout.root.join("results.json"),
        head,
        mode: args.mode,
        scenarios: args.scenarios.clone(),
        records: BTreeMap::new(),
        actions: vec![],
        pauses: vec![],
        snapshots: vec![],
        receipts: vec![],
        kept: BTreeSet::new(),
        scenario_ends: BTreeMap::new(),
        bots_started: vec![],
        cleanup: serde_json::Map::new(),
        observers: vec![],
        usage: json!(if args.mode == Mode::Dry { Status::SkippedDry } else { Status::NotObserved }),
        problems: json!(if args.mode == Mode::Dry { Status::SkippedDry } else { Status::NotObserved }),
        outcome: "running".into(),
        complete: false,
    };
    let trial = Trial {
        args,
        layout,
        words: Words::english(),
        log: Mutex::new(log),
        results: Mutex::new(results),
        project: OnceLock::new(),
        snapshots: AtomicU32::new(0),
        worked: Mutex::new(Vec::new()),
        dismissed: Mutex::new(Vec::new()),
    };
    if trial.run().await {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Res<Args> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn arguments_default_to_every_scenario_in_order_with_their_own_timeouts() {
        let parsed = args(&["--live"]).unwrap();
        assert_eq!(parsed.scenarios, Scenario::DEFAULT);
        assert!(!parsed.scenarios.contains(&Scenario::LargeFeature), "it runs only when named");
        assert_eq!(parsed.timeout(Scenario::QuickFix), Duration::from_secs(40 * 60));
        assert_eq!(parsed.timeout(Scenario::Feature), Duration::from_secs(60 * 60));
        assert_eq!(parsed.timeout(Scenario::Suggestion), Duration::from_secs(15 * 60));
        assert_eq!(parsed.timeout(Scenario::LargeFeature), Duration::from_secs(90 * 60));
        assert!(!parsed.allow_pm_recovery);
        assert_eq!(parsed.port, DEFAULT_PORT);

        let parsed =
            args(&["--live", "--scenario", "suggestion", "--scenario", "quick-fix,feature", "--scenario", "feature"])
                .unwrap();
        assert_eq!(parsed.scenarios, [Scenario::QuickFix, Scenario::Feature, Scenario::Suggestion], "planned order");
        let parsed =
            args(&["--dry", "--timeout-minutes", "5", "--timeout-minutes", "feature=90", "--allow-pm-recovery"])
                .unwrap();
        assert_eq!((parsed.minutes[&Scenario::QuickFix], parsed.minutes[&Scenario::Feature]), (5, 90));
        assert!(parsed.allow_pm_recovery);
    }

    #[test]
    fn the_large_feature_runs_only_when_named_after_the_others_with_its_own_timeout() {
        let parsed = args(&["--live", "--scenario", "large-feature", "--scenario", "setup"]).unwrap();
        assert_eq!(parsed.scenarios, [Scenario::Setup, Scenario::LargeFeature], "setup first, for failed_before");
        assert_eq!(parsed.timeout(Scenario::LargeFeature), Duration::from_secs(90 * 60));
        let parsed =
            args(&["--live", "--scenario", "large-feature", "--timeout-minutes", "large-feature=120"]).unwrap();
        assert_eq!(parsed.timeout(Scenario::LargeFeature), Duration::from_secs(120 * 60));
        let parsed =
            args(&["--live", "--scenario", "suggestion,large-feature,feature", "--timeout-minutes", "30"]).unwrap();
        assert_eq!(parsed.scenarios, [Scenario::Feature, Scenario::Suggestion, Scenario::LargeFeature]);
        assert_eq!(parsed.timeout(Scenario::LargeFeature), Duration::from_secs(30 * 60));
        assert!(args(&["--live", "--scenario", "large"]).is_err());
    }

    #[test]
    fn copy_processes_runs_only_when_named_after_the_default_scenarios() {
        assert!(!args(&["--live"]).unwrap().scenarios.contains(&Scenario::CopyProcesses));
        let parsed =
            args(&["--live", "--scenario", "large-feature,copy-processes", "--scenario", "quick-fix"]).unwrap();
        assert_eq!(parsed.scenarios, [Scenario::QuickFix, Scenario::CopyProcesses, Scenario::LargeFeature]);
        assert_eq!(parsed.timeout(Scenario::CopyProcesses), Duration::from_secs(40 * 60));
        let request = copy_processes_request(4180);
        assert!(request.contains("`PORT=4180 npm start`") && request.contains("leave it running"), "{request}");
    }

    #[test]
    fn the_project_branch_scenarios_run_only_when_named_before_publish_with_their_own_timeouts() {
        let parsed = args(&["--live"]).unwrap();
        for named in [
            Scenario::TurnQueue,
            Scenario::HeldDiscard,
            Scenario::HeldKeep,
            Scenario::NewBranch,
            Scenario::Publish,
            Scenario::PublishUpdate,
        ] {
            assert!(!parsed.scenarios.contains(&named), "{named} runs only when named");
        }
        let parsed = args(&[
            "--live",
            "--scenario",
            "publish,new-branch,held-keep,quick-fix",
            "--scenario",
            "held-discard,turn-queue,review-depth,setup",
        ])
        .unwrap();
        let order = [
            Scenario::Setup,
            Scenario::QuickFix,
            Scenario::ReviewDepth,
            Scenario::TurnQueue,
            Scenario::HeldDiscard,
            Scenario::HeldKeep,
            Scenario::NewBranch,
            Scenario::Publish,
        ];
        assert_eq!(parsed.scenarios, order, "planned order, publish last");
        let minutes = [(Scenario::TurnQueue, 60), (Scenario::HeldDiscard, 20), (Scenario::HeldKeep, 20)];
        for (scenario, minutes) in minutes.into_iter().chain([(Scenario::NewBranch, 45), (Scenario::Publish, 10)]) {
            assert_eq!(parsed.timeout(scenario), Duration::from_secs(minutes * 60), "{scenario}");
        }

        // publish-update needs the pull request publish opens: naming it names publish, and it comes last.
        let parsed = args(&["--live", "--scenario", "publish-update,held-keep"]).unwrap();
        assert_eq!(parsed.scenarios, [Scenario::HeldKeep, Scenario::Publish, Scenario::PublishUpdate]);
        assert_eq!(parsed.timeout(Scenario::PublishUpdate), Duration::from_secs(40 * 60));
        let parsed = args(&["--live", "--scenario", "publish,publish-update,publish"]).unwrap();
        assert_eq!(parsed.scenarios, [Scenario::Publish, Scenario::PublishUpdate]);

        // The scenarios that need main's known bug start on a new branch when the project's has changes; the others
        // go on where the last delivery ended.
        let fresh: Vec<Scenario> = Scenario::ALL.into_iter().filter(|s| s.fresh()).collect();
        let expected = [
            Scenario::QuickFix,
            Scenario::Feature,
            Scenario::LargeFeature,
            Scenario::Lessons,
            Scenario::Defect,
            Scenario::ReviewDepth,
        ];
        assert_eq!(fresh, expected);
    }

    #[test]
    fn arguments_refuse_what_they_do_not_know() {
        for bad in [
            &[][..],
            &["--dry", "--live"],
            &["--live", "--scenario", "deploy"],
            &["--live", "--scenario"],
            &["--live", "--timeout-minutes", "0"],
            &["--live", "--port", "80"],
            &["--live", "--fast"],
        ] {
            assert!(args(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_pm_gives_one_answer_and_only_with_pm_recovery() {
        let parsed = args(&["--live", "--allow-pm-recovery", "--answer", "Leave the known test as it is."]).unwrap();
        assert_eq!(parsed.answer.as_deref(), Some("Leave the known test as it is."));
        assert_eq!(args(&["--live", "--allow-pm-recovery"]).unwrap().answer, None);
        for bad in [
            &["--live", "--answer", "Yes"][..],
            &["--live", "--allow-pm-recovery", "--answer"],
            &["--live", "--allow-pm-recovery", "--answer", "  "],
            &["--live", "--allow-pm-recovery", "--answer", "Yes", "--answer", "No"],
        ] {
            assert!(args(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_bots_question_is_answered_once_per_scenario_or_stops_it() {
        let answering = args(&["--live", "--allow-pm-recovery", "--answer", "Keep it."]).unwrap();
        assert_eq!(reply(&answering, false, 0), Reply::Answer("Keep it.".into()));
        assert_eq!(reply(&answering, false, MAX_RECOVERIES - 1), Reply::Answer("Keep it.".into()));
        assert!(matches!(reply(&answering, true, 1), Reply::Stop(_)), "one answer per scenario");
        assert!(matches!(reply(&answering, false, MAX_RECOVERIES), Reply::Stop(_)), "no recoveries left");
        for silent in [&["--live"][..], &["--live", "--allow-pm-recovery"]] {
            assert!(matches!(reply(&args(silent).unwrap(), false, 0), Reply::Stop(_)), "{silent:?}");
        }
    }

    #[test]
    fn a_question_is_recorded_as_a_pause_of_kind_question_in_the_bots_words_on_one_line() {
        assert_eq!(one_line("  Keep the known\r\ntest\nas it is?  ", 280), "Keep the known test as it is?");
        let long = one_line(&"Why? ".repeat(100), 280);
        assert_eq!((long.chars().count(), long.ends_with('…')), (280, true));
        let asked = Asked {
            session: "s1".into(),
            bot: "b1".into(),
            handle: REVIEWER.into(),
            message: "m1".into(),
            question: "Keep the known test?".into(),
            step: "Review the change".into(),
        };
        let shown = "Waiting for your answer · Review the change · round 1 of 3".to_string();
        let pause = question_pause(Scenario::Feature, &asked, Some(shown.clone()));
        assert_eq!((pause["kind"].as_str(), pause["scenario"].as_str()), (Some("question"), Some("feature")));
        assert_eq!((pause["who"].as_str(), pause["question"].as_str()), (Some(REVIEWER), Some("Keep the known test?")));
        assert_eq!((pause["step"].as_str(), pause["text"].as_str()), (Some("Review the change"), Some(shown.as_str())));
        assert_eq!((pause["session"].as_str(), pause["message"].as_str()), (Some("s1"), Some("m1")));
    }

    #[test]
    fn a_turn_is_checked_after_the_task_finished_was_stopped_or_ended_cancelled() {
        assert!(turn_due(&Ended::Finished, Some("succeeded")));
        assert!(turn_due(&Ended::Stopped("timed out after 60 minutes".into()), None));
        assert!(turn_due(&Ended::Stopped(WAITING_FOR_ANSWER.into()), Some("cancelled")));
        assert!(turn_due(&Ended::GaveUp("paused: Review the change reported Blocked".into()), Some("cancelled")));
        assert!(!turn_due(&Ended::GaveUp("paused: Review the change reported Blocked".into()), None), "still paused");
        assert!(!turn_due(&Ended::GaveUp("could not read the task".into()), None));
    }

    #[test]
    fn only_the_trials_own_processes_count_and_observers_are_listed_and_left_alone() {
        let root = format!("{ISOLATION}/t1");
        let layout = layout_of(Path::new(&format!("{root}/data")), Path::new(&format!("{root}/bots"))).unwrap();
        let session = "sonata-7468577d";
        let listed: Vec<(u32, u32, String)> = vec![
            (10, 1, format!("/opt/herdr server --session {session}")),
            (11, 10, "claude --dangerously-skip-permissions".into()),
            (12, 11, "node server.js".into()),
            (13, 1, "node server.js".into()),
            (20, 5, format!("tail -f {root}/trial.log")),
            (21, 5, format!("zsh -c while ! grep -q 'Trial over' {root}/trial.log; do sleep 5; done")),
            (22, 5, "less results.json".into()),
            (23, 5, format!("tail -f {root}0/trial.log")),
            (24, 5, "vim notes.md".into()),
            (30, 31, "target/debug/examples/delivery_routes_trial --live".into()),
            (31, 32, "cargo run -p sonata-core --example delivery_routes_trial -- --live".into()),
            (32, 1, format!("zsh -c SONATA_DATA_DIR={root}/data cargo run")),
            (40, 30, "ps -axo pid=,ppid=,command=".into()),
            (41, 30, "lsof -nP -d cwd -Fpn".into()),
        ];
        let cwds: BTreeMap<u32, String> = [
            (11, format!("{root}/bots/dev-qa")),
            (12, format!("{root}/data/deliveries/p/t/code")),
            (13, format!("{root}/fixture")),
            (22, root.clone()),
            (24, "/Users/me".into()),
            (32, format!("{root}/data")),
        ]
        .into_iter()
        .collect();
        let found = sort_processes(&listed, &cwds, &layout, session, 30);
        let pids = |list: &[Proc]| list.iter().map(|p| p.pid).collect::<Vec<_>>();
        assert_eq!(pids(&found.trial), [10, 11, 12, 13], "the session, and work in data, bots and the fixture");
        assert_eq!(pids(&found.observers), [20, 21, 22], "they only name the trial folder or look into it");
        assert_eq!(found.stoppable(&layout, session), [10, 11, 12], "the practice folder's own shell is left alone");
        assert!(sort_processes(&[], &BTreeMap::new(), &layout, session, 30).trial.is_empty());
    }

    #[test]
    fn the_setup_check_reads_as_planned_for_the_practice_repository() {
        assert!(as_planned("tests", "already_failing", Some("failed")));
        assert!(!as_planned("tests", "failed", Some("failed")), "the reading before failed_before");
        assert!(!as_planned("tests", "already_failing", Some("blocked")), "the bot says the tests could not run");
        assert!(!as_planned("tests", "already_failing", None));
        assert!(!as_planned("tests", "passed", Some("passed")), "the practice repository has a failing test");
        assert!(as_planned("browser", "passed", Some("passed")));
        for result in ["failed", "skipped", "already_failing"] {
            assert!(!as_planned("browser", result, Some("passed")), "{result}");
        }
    }

    #[test]
    fn only_the_qa_bot_is_told_browser_testing_works() {
        let body = |line: &str| format!("Code:\nTests: `npm test`\n{line}\nNever use the user's own browser.");
        assert_eq!(browser_word(&body("Browser verified for you (checked on 2026-12-06).")), "works");
        assert_eq!(
            browser_word(&body("Browser capability unknown. Try your own isolated browser when needed.")),
            "unknown_browser"
        );
        assert_eq!(
            browser_word(&body("Browser testing was checked only for @dev-qa. Do not open a browser; say so.")),
            "none",
            "the line before the second live trial, which named the bot that would look"
        );
        assert_eq!(browser_word(&body("Browser unavailable during your setup check.")), "did_not_work");
        assert_eq!(browser_word(&body("Test environment: Node.js only.")), "none");

        let lines = |told: &[(&str, &'static str)], proven: bool| {
            let told: Vec<(String, &str)> = told.iter().map(|(bot, line)| (bot.to_string(), *line)).collect();
            browser_lines(&told, proven).0
        };
        let others = [(WRITER, "unknown_browser"), (REVIEWER, "unknown_browser")];
        assert_eq!(lines(&[others[0], others[1], (QA, "works")], true), Status::Passed);
        assert_eq!(lines(&[(WRITER, "works"), (QA, "works")], true), Status::Failed, "a writer told it works");
        assert_eq!(lines(&[(REVIEWER, "works")], false), Status::Failed, "told it works with nothing proven");
        assert_eq!(
            lines(&[(WRITER, "none"), (QA, "works")], true),
            Status::Failed,
            "not told to try an isolated browser"
        );
        assert_eq!(lines(&[others[0], (QA, "none")], true), Status::Failed, "the QA bot was not told");
        assert_eq!(lines(&others, true), Status::NotObserved, "no step went to the QA bot");
        assert_eq!(lines(&[(WRITER, "none"), (QA, "none")], false), Status::NotObserved, "no browser proven");
        assert_eq!(lines(&[], true), Status::NotObserved);
    }

    #[test]
    fn a_step_that_asks_the_pm_is_no_bot_told_about_a_browser() {
        let unknown_browser = "Code:\nBrowser capability unknown. Try your own isolated browser when needed.";
        let works = "Code:\nBrowser verified for you (checked on 2026-12-06).";
        // The Feature's requests in the second live trial, in order: an approval's request to the PM has no bot and
        // an empty body.
        let requests = [
            (Some(WRITER), unknown_browser),
            (Some(REVIEWER), unknown_browser),
            (None, ""),
            (Some(WRITER), unknown_browser),
            (Some(REVIEWER), unknown_browser),
            (None, ""),
            (Some(WRITER), unknown_browser),
            (Some(REVIEWER), unknown_browser),
            (Some(QA), works),
        ];
        let told: Vec<(String, &str)> =
            requests.iter().filter_map(|(bot, body)| told_bot(bot.map(str::to_string), body)).collect();
        assert_eq!(told.len(), 7, "the two approvals are left out");
        assert_eq!(told_bot(None, works), None, "a request to the PM, whatever it says");
        assert_eq!(told_bot(Some(WRITER.into()), unknown_browser), Some((WRITER.to_string(), "unknown_browser")));
        assert_eq!(browser_lines(&told, true).0, Status::Passed);
    }

    #[test]
    fn no_terminal_dump_reaches_the_pm_from_a_step_or_a_part_but_a_plain_chat_may_send_one() {
        let sent = |id: &str, session: &str, to: &str, at: &str, kind: &str, code: Option<&str>| {
            let mut message = said(id, "bot", to, at, kind, code, false);
            message.sender_session = Some(session.into());
            message
        };
        let at = |t: &str| millis(t).unwrap();
        // A step's visit that ended, and a part that still runs.
        let owed = [
            Owed { session: "step".into(), from: at("2026-12-06T14:00:00Z"), to: Some(at("2026-12-06T14:30:00Z")) },
            Owed { session: "part".into(), from: at("2026-12-06T14:10:00Z"), to: None },
        ];
        let clean = [
            // Before the step and after it: the PM's plain chat with the same session.
            sent("before", "step", USER, "2026-12-06T13:59:00Z", "raw_fallback", None),
            sent("after", "step", USER, "2026-12-06T14:31:00Z", "raw_fallback", None),
            // The notice T17 posts instead, the terminal text folded under it.
            sent("notice", "step", USER, "2026-12-06T14:05:00Z", "system", Some("step_turn_no_result")),
            // A part's terminal text to its planner's bot, which reads it.
            sent("planner", "part", "planner-bot", "2026-12-06T14:20:00Z", "raw_fallback", None),
            // A session that owes nothing.
            sent("chat", "chat", USER, "2026-12-06T14:05:00Z", "raw_fallback", None),
        ];
        let (status, detail, dumps) = raw_none(&clean, &owed);
        assert_eq!((status, dumps.len()), (Status::Passed, 0), "{detail}");
        assert!(detail.contains("2 step and part session(s)"), "{detail}");

        let in_step = sent("dump", "step", USER, "2026-12-06T14:12:00Z", "raw_fallback", None);
        let in_part = sent("lost", "part", USER, "2026-12-06T15:00:00Z", "raw_fallback", None);
        let (status, detail, dumps) = raw_none(&[clean.as_slice(), &[in_step, in_part]].concat(), &owed);
        assert_eq!((status, dumps), (Status::Failed, vec!["dump".to_string(), "lost".to_string()]), "{detail}");
        assert!(detail.contains("2 terminal dump(s)"), "{detail}");

        assert_eq!(raw_none(&clean, &[]).0, Status::NotObserved, "no step or part session was seen");
    }

    #[test]
    fn the_programs_notices_are_read_from_the_chat_with_when_each_came() {
        let mut stopped =
            said("n1", USER, USER, "2026-12-06T14:05:00.100Z", "system", Some(COPY_PROGRAMS_STOPPED), false);
        stopped.system_params = Some(json!({"count": 1, "names": "“npm start”"}));
        let other = said("n2", USER, USER, "2026-12-06T14:05:00.200Z", "system", Some(COPY_PROGRAMS_LEFT), false);
        let plain = said("m1", "bot", USER, "2026-12-06T14:04:00Z", "text", None, false);
        let messages = [plain, stopped, other];
        let params = json!({"count": 1, "names": "“npm start”"});
        assert_eq!(notices_of(&messages, COPY_PROGRAMS_STOPPED), [(&params, "2026-12-06T14:05:00.100Z")]);
        assert_eq!(notices_of(&messages, COPY_PROGRAMS_LEFT), [], "a notice without parameters is no notice of names");
    }

    #[test]
    fn the_bots_server_counts_as_stopped_only_before_the_copy_went_and_with_the_port_free() {
        let stopped = json!({"count": 1, "names": "“npm start”"});
        let before = [(&stopped, "2026-12-06T14:05:00.100Z")];
        let removed = Some("2026-12-06T14:05:00.900Z");
        let (status, detail) = stopped_status(&before, &[], removed, false);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("“npm start”"), "{detail}");
        assert_eq!(stopped_status(&before, &[], removed, true).0, Status::Failed, "the port is still held");
        let after = [(&stopped, "2026-12-06T14:05:01Z")];
        assert_eq!(stopped_status(&after, &[], removed, false).0, Status::Failed, "the notice came after removal");
        assert_eq!(stopped_status(&before, &[], None, false).0, Status::Failed, "no removal on record");

        let left = json!({"bot": "dev-writer", "names": "“npm start”"});
        let (status, detail) = stopped_status(&[], &[left], removed, false);
        assert_eq!(status, Status::NotObserved, "{detail}");
        assert!(detail.contains("@dev-writer"), "{detail}");
        assert_eq!(stopped_status(&[], &[], removed, false).0, Status::NotObserved, "the writer left nothing");
        assert_eq!(stopped_status(&[], &[], removed, true).0, Status::Failed);
    }

    #[test]
    fn the_pms_own_program_must_still_run_and_be_named_quoted() {
        let left = json!({"names": "“vim README.md”, “sleep 2400”"});
        let notices = [(&left, "2026-12-06T14:05:00Z")];
        assert_eq!(user_left_status(&notices, "sleep 2400", true).0, Status::Passed);
        assert_eq!(user_left_status(&notices, "sleep 2400", false).0, Status::Failed, "it was stopped");
        assert_eq!(user_left_status(&notices, "sleep 24", true).0, Status::Failed, "a name is matched whole");
        assert_eq!(user_left_status(&[], "sleep 2400", true).0, Status::Failed, "no notice names it");
    }

    #[test]
    fn a_failed_before_check_stands_only_on_the_setup_checks_record() {
        let check = |status: &str, command: &str| -> Check {
            serde_json::from_value(json!({"name": "tests", "command": command, "exit_code": 1, "status": status,
                                          "reason": "1 of 4 tests fails"}))
            .unwrap()
        };
        let setup = [check("failed", "npm test")];
        assert_eq!(failed_before_status(&[], Some(&setup)).0, Status::NotObserved, "no bot used it");
        let used = [("r1".to_string(), check("failed_before", "npm  test"))];
        assert_eq!(failed_before_status(&used, Some(&setup)).0, Status::Passed);
        for (setup, why) in [
            (vec![check("passed", "npm test")], "the setup check saw it pass"),
            (vec![check("blocked", "npm test")], "the setup check could not run it"),
            (vec![check("failed", "npm run test:all")], "another command"),
            (vec![], "no such check"),
        ] {
            assert_eq!(failed_before_status(&used, Some(&setup)).0, Status::Failed, "{why}");
        }
        assert_eq!(failed_before_status(&used, None).0, Status::Failed, "no setup check to stand on");
    }

    #[test]
    fn the_roots_must_be_two_folders_of_one_trial_folder_under_the_isolation_folder() {
        let root = format!("{ISOLATION}/t1");
        let layout = layout_of(Path::new(&format!("{root}/data")), Path::new(&format!("{root}/bots"))).unwrap();
        assert_eq!(layout.root, Path::new(&root));
        assert_eq!(layout.fixture(), Path::new(&format!("{root}/fixture")));
        for (data, bots) in [
            ("/tmp/sonata-flow-qa/t1/data", "/tmp/sonata-flow-qa/t1/bots"),
            ("/Users/me/Library/Application Support/Sonata", "/Users/me/Sonata/Bots"),
            (&format!("{root}/data"), &format!("{ISOLATION}/t2/bots")),
            (&format!("{root}/data"), &format!("{root}/data")),
            (&format!("{root}/x/../data"), &format!("{root}/bots")),
            (&format!("{root}/./data"), &format!("{root}/bots")),
            (&format!("{ISOLATION}/data"), &format!("{ISOLATION}/bots")),
            (&format!("{root}/deep/data"), &format!("{root}/deep/bots")),
            (&format!("{root}/fixture"), &format!("{root}/bots")),
            ("data", "bots"),
        ] {
            assert!(layout_of(Path::new(data), Path::new(bots)).is_err(), "{data} {bots}");
        }
    }

    #[test]
    fn a_used_trial_folder_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = Layout { root: tmp.path().into(), data: tmp.path().join("data"), bots: tmp.path().join("bots") };
        refuse_used(&layout).unwrap();
        std::fs::create_dir(&layout.data).unwrap();
        refuse_used(&layout).unwrap();
        std::fs::write(layout.data.join("sonata.db"), "").unwrap();
        assert!(refuse_used(&layout).is_err());
        std::fs::remove_file(layout.data.join("sonata.db")).unwrap();
        std::fs::write(tmp.path().join("results.json"), "{}").unwrap();
        assert!(refuse_used(&layout).is_err(), "results of an earlier trial");
    }

    fn baseline() -> Baseline {
        Baseline {
            head: "a".repeat(40),
            branch: "main".into(),
            status: String::new(),
            refs: [("refs/heads/main".to_string(), "a".repeat(40))].into(),
            stash: String::new(),
        }
    }

    #[test]
    fn the_baseline_allows_only_sonata_branches_and_leftovers() {
        let before = baseline();
        assert!(compare_baseline(&before, &before).is_empty());
        let mut after = before.clone();
        after.refs.insert("refs/heads/sonata/fix-prices-01".into(), "b".repeat(40));
        after.refs.insert("refs/sonata/leftovers/01J".into(), "c".repeat(40));
        after.refs.insert("refs/heads/sonata/price-list-trial-2".into(), "b".repeat(40));
        after.refs.insert("refs/sonata/discarded/01K".into(), "d".repeat(40));
        assert!(compare_baseline(&before, &after).is_empty());

        let changed = |edit: &dyn Fn(&mut Baseline)| {
            let mut after = before.clone();
            edit(&mut after);
            compare_baseline(&before, &after)
        };
        assert_eq!(changed(&|b| b.head = "d".repeat(40)).len(), 1);
        assert_eq!(changed(&|b| b.branch = "sonata/x".into()).len(), 1);
        assert_eq!(changed(&|b| b.status = "?? notes.md\n".into()).len(), 1);
        assert_eq!(changed(&|b| b.stash = "stash@{0}: WIP on main".into()).len(), 1);
        assert_eq!(changed(&|b| drop(b.refs.insert("refs/heads/main".into(), "e".repeat(40)))).len(), 1);
        assert_eq!(changed(&|b| drop(b.refs.remove("refs/heads/main"))).len(), 1);
        assert_eq!(changed(&|b| drop(b.refs.insert("refs/heads/feature".into(), "f".repeat(40)))).len(), 1);
        assert_eq!(changed(&|b| drop(b.refs.insert("refs/stash".into(), "f".repeat(40)))).len(), 1);
        assert_eq!(changed(&|b| drop(b.refs.insert("refs/sonata/other/01K".into(), "f".repeat(40)))).len(), 1);
    }

    #[test]
    fn every_check_ends_in_a_status_and_none_passes_by_default() {
        let live = CHECKS.iter().find(|c| c.id == "qf_finished").unwrap();
        let dry = CHECKS.iter().find(|c| c.id == "no_bot_started").unwrap();
        let both = CHECKS.iter().find(|c| c.id == "baseline").unwrap();
        assert_eq!(settle(live, None, Mode::Dry, true), Status::SkippedDry);
        assert_eq!(settle(live, Some(Status::Passed), Mode::Dry, true), Status::SkippedDry);
        assert_eq!(settle(dry, None, Mode::Live, true), Status::SkippedLive);
        assert_eq!(settle(live, None, Mode::Live, false), Status::NotSelected);
        assert_eq!(settle(live, None, Mode::Live, true), Status::NotObserved);
        assert_eq!(settle(both, Some(Status::Failed), Mode::Dry, true), Status::Failed);
        assert_eq!(settle(both, Some(Status::Passed), Mode::Live, true), Status::Passed);

        let ids: BTreeSet<&str> = CHECKS.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), CHECKS.len(), "check ids are unique");
        for c in CHECKS {
            assert!(c.group == TRIAL || Scenario::parse(c.group).is_some(), "{} has a scenario group", c.id);
        }
    }

    #[test]
    fn results_list_every_check_with_a_summary() {
        let mut results = Results {
            path: PathBuf::new(),
            head: json!({}),
            mode: Mode::Live,
            scenarios: vec![Scenario::QuickFix],
            records: BTreeMap::new(),
            actions: vec![],
            pauses: vec![],
            snapshots: vec![],
            receipts: vec![],
            kept: BTreeSet::new(),
            scenario_ends: BTreeMap::new(),
            bots_started: vec![],
            cleanup: serde_json::Map::new(),
            observers: vec![json!({"pid": 20, "command": "tail -f trial.log", "cwd": null})],
            usage: json!({"steps": []}),
            problems: json!([]),
            outcome: "finished".into(),
            complete: true,
        };
        results.records.insert(
            "qf_finished",
            Record { status: Status::Failed, detail: "paused".into(), evidence: json!({"task": "t"}) },
        );
        results
            .records
            .insert("baseline", Record { status: Status::Passed, detail: "unchanged".into(), evidence: Value::Null });
        let json = results.json();
        let checks = json["checks"].as_array().unwrap();
        assert_eq!(checks.len(), CHECKS.len());
        let status = |id: &str| checks.iter().find(|c| c["id"] == id).unwrap()["status"].clone();
        assert_eq!(status("qf_finished"), "failed");
        assert_eq!(status("baseline"), "passed");
        assert_eq!(status("qf_commits"), "not_observed");
        assert_eq!(status("ft_finished"), "skipped (not selected)");
        assert_eq!(status("lf_one_at_a_time"), "skipped (not selected)");
        assert_eq!(status("qf_turn_ended"), "not_observed");
        for id in ["tq_start", "hd_discarded", "hk_next_start", "nb_earlier", "pub_earlier", "pu_body", "pb_listed"] {
            assert_eq!(status(id), "skipped (not selected)", "{id}");
        }
        assert_eq!(status("no_bot_started"), "skipped (live)");
        assert_eq!(json["summary"]["failed"], 1);
        assert_eq!(results.failed(), ["qf_finished"]);
        assert_eq!(json["observers"][0]["command"], "tail -f trial.log", "listed, not counted");
        assert_eq!(json["usage"], json!({"steps": []}));
        assert_eq!(json["problems"], json!([]));
    }

    /// A trial in `dir` as `main` makes it, with nothing recorded yet.
    fn trial_in(dir: &Path, flags: &[&str]) -> Trial {
        let layout = Layout { root: dir.into(), data: dir.join("data"), bots: dir.join("bots") };
        let args = args(flags).unwrap();
        let results = Results {
            path: layout.root.join("results.json"),
            head: json!({}),
            mode: args.mode,
            scenarios: args.scenarios.clone(),
            records: BTreeMap::new(),
            actions: vec![],
            pauses: vec![],
            snapshots: vec![],
            receipts: vec![],
            kept: BTreeSet::new(),
            scenario_ends: BTreeMap::new(),
            bots_started: vec![],
            cleanup: serde_json::Map::new(),
            observers: vec![],
            usage: json!(if args.mode == Mode::Dry { Status::SkippedDry } else { Status::NotObserved }),
            problems: json!(if args.mode == Mode::Dry { Status::SkippedDry } else { Status::NotObserved }),
            outcome: "running".into(),
            complete: false,
        };
        let log = std::fs::File::create(layout.root.join("trial.log")).unwrap();
        Trial {
            args,
            layout,
            words: Words::english(),
            log: Mutex::new(log),
            results: Mutex::new(results),
            project: OnceLock::new(),
            snapshots: AtomicU32::new(0),
            worked: Mutex::new(Vec::new()),
            dismissed: Mutex::new(Vec::new()),
        }
    }

    #[tokio::test]
    async fn a_bridge_sonata_cannot_serve_fails_the_trial_and_results_say_why() {
        // A trial folder this long puts the bridge's socket past the length a Unix socket's path may have: 104 bytes
        // on macOS, 108 on Linux.
        let prefix = format!("bridge-{}", "x".repeat(130));
        let dir = tempfile::Builder::new().prefix(&prefix).tempdir().unwrap();
        // The harness refuses a folder named through a link, as macOS's temporary folder is.
        let root = std::fs::canonicalize(dir.path()).unwrap();
        assert!(AppPaths::new(root.join("data"), root.join("bots")).bridge_socket().as_os_str().len() > 108);
        let trial = trial_in(&root, &["--dry"]);
        let user = UserEnv { search_path: String::new(), server_env: vec![] };
        // The bridge fails before Herdr is asked anything, and a dry runtime refuses every bot start.
        let ended = trial.with_engine(PathBuf::from("/nonexistent/herdr"), &user).await;
        let error = ended.clone().unwrap_err();
        assert!(error.starts_with("could not serve the bridge:"), "{error}");
        assert!(trial.results.lock().unwrap().failed().is_empty(), "no check of its own failed");

        assert!(!trial.finish(ended), "a trial Sonata could not run in must not succeed");
        assert!(trial.results.lock().unwrap().bots_started.is_empty());
        assert_eq!(trial.results.lock().unwrap().failed(), ["trial_outcome"]);
        let saved: Value = serde_json::from_slice(&std::fs::read(root.join("results.json")).unwrap()).unwrap();
        let checks = saved["checks"].as_array().unwrap();
        let outcome = checks.iter().find(|c| c["id"] == "trial_outcome").unwrap();
        assert_eq!(outcome["status"], "failed");
        assert_eq!(outcome["detail"], error.as_str());
        assert_eq!(saved["outcome"], error.as_str());
        assert_eq!(saved["complete"], true);
        assert_eq!(saved["summary"]["failed"], 1);
        assert_eq!(saved["usage"], "skipped (dry)");
    }

    #[test]
    fn a_trial_refused_before_sonata_started_fails_even_when_no_check_failed() {
        let dir = tempfile::tempdir().unwrap();
        let trial = trial_in(dir.path(), &["--live"]);
        trial.check("isolation", Status::Passed, "fresh folders", Value::Null);
        assert!(trial.results.lock().unwrap().failed().is_empty(), "no check failed");

        let refused = "refused before starting Sonata: codex is not installed or not signed in".to_string();
        assert!(!trial.finish(Err(refused.clone())), "a refused trial must not succeed");
        let results = trial.results.lock().unwrap();
        assert_eq!(results.failed(), ["trial_outcome"]);
        assert_eq!(results.records["trial_outcome"].detail, refused);
        assert_eq!(results.outcome, refused);
        assert!(results.complete);
        assert_eq!(results.json()["usage"], "not_observed", "no step was seen, which is not none spent");
    }

    #[test]
    fn a_trial_that_finished_succeeds_unless_a_check_failed_and_not_observed_is_no_failure() {
        let dir = tempfile::tempdir().unwrap();
        let trial = trial_in(dir.path(), &["--dry"]);
        for id in ["isolation", "herdr", "no_bot_started", "baseline"] {
            trial.check(id, Status::Passed, "as planned", Value::Null);
        }
        assert!(trial.finish(Ok(())), "finished with nothing failed");
        let json = trial.results.lock().unwrap().json();
        let checks = json["checks"].as_array().unwrap();
        let status = |id: &str| checks.iter().find(|c| c["id"] == id).unwrap()["status"].clone();
        assert_eq!(status("trial_outcome"), "passed");
        assert_eq!(status("routes_exist"), "not_observed");
        assert_eq!(status("qf_finished"), "skipped (dry)");
        assert_eq!(json["outcome"], "finished");
        assert_eq!(json["complete"], true);

        let dir = tempfile::tempdir().unwrap();
        let trial = trial_in(dir.path(), &["--dry"]);
        trial.check("baseline", Status::Failed, "HEAD moved", Value::Null);
        assert!(!trial.finish(Ok(())), "a failed check still fails a trial that finished");
        assert_eq!(trial.results.lock().unwrap().failed(), ["baseline"]);
    }

    #[test]
    fn a_check_read_again_keeps_the_failure_the_first_reading_saw() {
        let dir = tempfile::tempdir().unwrap();
        let trial = trial_in(dir.path(), &["--live", "--scenario", "publish-update"]);
        let record = |id: &str| trial.results.lock().unwrap().records.get(id).cloned().unwrap();
        trial.check_again("pub_upstream_untouched", Status::Passed, "2 ref(s), unchanged".into(), json!(1));
        trial.check_again("pub_upstream_untouched", Status::Passed, "2 ref(s), unchanged".into(), json!(2));
        assert_eq!(
            (record("pub_upstream_untouched").status, record("pub_upstream_untouched").evidence),
            (Status::Passed, json!(2))
        );
        trial.check_again("pub_no_tracking_ref", Status::Failed, "refs/remotes/origin/x was added".into(), json!(1));
        trial.check_again("pub_no_tracking_ref", Status::Passed, "2 ref(s), unchanged".into(), json!(2));
        let kept = record("pub_no_tracking_ref");
        assert_eq!(kept.status, Status::Failed);
        assert_eq!(kept.detail, "refs/remotes/origin/x was added; then: 2 ref(s), unchanged");
        assert_eq!(kept.evidence, json!({"earlier": 1, "then": 2}));
    }

    #[test]
    fn the_practice_repository_has_a_real_bug_a_failing_test_and_no_packages() {
        let files: BTreeMap<_, _> = fixture_files().into_iter().collect();
        let package: Value = serde_json::from_str(files["package.json"]).unwrap();
        assert_eq!(package["scripts"]["test"], "node --test");
        assert_eq!(package["scripts"]["start"], "node server.js");
        assert!(package.get("dependencies").is_none() && package.get("devDependencies").is_none());
        assert!(files["src/price.js"].contains("`${whole}.${rest}`"), "drops the zero of small cents");
        assert_eq!(files["test/price.test.js"].matches("test(\"").count(), 4);
        assert!(files["test/price.test.js"].contains("formatPrice(105), \"1.05\""));
        assert!(files["server.js"].contains("Number(process.env.PORT) || 4178"));
        assert!(files["server.js"].contains("\"127.0.0.1\""), "serves on this machine only");
        assert!(page_ok(
            "<h1>Price list</h1>\n<li><span class=\"name\">Pencil</span> <span class=\"price\">1.5</span></li>"
        ));
        assert!(!page_ok("<h1>Price list</h1> Pencil 1.05"));
    }

    #[test]
    fn the_fixture_is_one_commit_on_main_with_the_harness_identity_in_its_own_config() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("fixture");
        make_fixture(&dir).unwrap();
        let base = read_baseline(&dir).unwrap();
        assert_eq!((base.branch.as_str(), base.status.as_str(), base.stash.as_str()), ("main", "", ""));
        assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]).unwrap().trim(), "1");
        assert_eq!(git(&dir, &["config", "--local", "user.email"]).unwrap().trim(), "trial@sonata.invalid");
        assert_eq!(base.refs.keys().collect::<Vec<_>>(), ["refs/heads/main"]);
        assert!(git(Path::new(REPO), &["status"]).is_err(), "no Git in Sonata's own repository");
    }

    #[test]
    fn node_test_counts_come_from_the_tap_summary() {
        let tap =
            "TAP version 13\nok 1 - a\nnot ok 4 - d\n1..4\n# tests 4\n# suites 0\n# pass 3\n# fail 1\n# cancelled 0\n";
        assert_eq!(tap_counts(tap), Some((3, 1)));
        assert_eq!(tap_counts("ok 1"), None);
    }

    #[test]
    fn pm_texts_read_as_the_app_shows_them() {
        let w = Words::english();
        assert_eq!(
            w.t(
                "overview.now.round",
                &[("step", "Review the change".into()), ("round", "2".into()), ("max", "3".into())]
            ),
            "Review the change · round 2 of 3"
        );
        assert_eq!(w.t("no.such.key", &[]), "no.such.key");
        let working = json!({"kind": "working", "step": "Make the change", "round": {"step": "Review the change", "round": 1, "max": 3}});
        assert_eq!(now_text(&working, &w), "Make the change · round 1 of 3");
        assert_eq!(
            now_text(&json!({"kind": "working", "step": "Write the spec", "round": null}), &w),
            "Write the spec"
        );
        assert_eq!(now_text(&json!({"kind": "not_started"}), &w), "Waiting for you to start it");
        assert_eq!(now_text(&json!({"kind": "stopped", "outcome": "cancelled"}), &w), "Cancelled");
        assert_eq!(now_text(&json!({"kind": "stopped", "outcome": "odd"}), &w), "Stopped: a step failed");

        let rounds = json!({"run_id": "r", "step": "Review the change", "pause": {"kind": "review_rounds", "step_id": "review", "rounds": 3},
                            "round": {"step": "Review the change", "round": 3, "max": 3}, "approval": null, "independence": null, "role": null});
        assert_eq!(pause_text(&rounds, &w), "Changes requested, round 3 of 3. The reviewer still asks for changes.");
        let verdict = json!({"step": "Review the change", "pause": {"kind": "verdict", "step_id": "review", "verdict": "blocked"}});
        assert_eq!(pause_text(&verdict, &w), "Review the change reported Blocked");
        let approval = json!({"step": "Approve the spec", "pause": {"kind": "approval", "step_id": "approve"}, "approval": {"step": "Approve the spec"}});
        assert_eq!(pause_text(&approval, &w), "Needs your approval: Approve the spec");
        let same = json!({"step": "Review the change", "pause": {"kind": "not_independent", "step_id": "review", "other_step_id": "change"},
                          "independence": {"step": "Review the change", "other": "Make the change", "bot": "dev-reviewer", "other_bot": "dev-writer",
                                           "now": {"kind": "same_company", "vendor": "OpenAI"}}});
        assert!(pause_text(&same, &w).starts_with(
            "An earlier version of Sonata paused Review the change because it and Make the change both use OpenAI."
        ));
        let other_gone = json!({"step": "Review the change", "pause": {"kind": "not_independent", "step_id": "review", "other_step_id": "change"},
                                "role": null,
                                "independence": {"step": "Review the change", "other": "Make the change", "bot": "dev-reviewer", "other_bot": "",
                                                 "now": {"kind": "unknown", "bot": ""}}});
        assert!(pause_text(&other_gone, &w)
            .starts_with("An earlier version of Sonata paused Review the change over the AI companies of its bots."));
        let missing =
            json!({"step": "Make the change", "pause": {"kind": "bot_missing", "step_id": "change"}, "role": "writer"});
        assert!(pause_text(&missing, &w).contains("“Writes the code”"));
        assert_eq!(pause_text(&json!({"pause": null}), &w), "");

        let item = json!({"title": "t", "state": "working", "outcome": null, "waiting": null});
        assert_eq!(task_status(&item, &w), "In progress");
        assert_eq!(task_status(&json!({"state": "finished", "outcome": "cancelled"}), &w), "Cancelled");
        assert_eq!(task_status(&json!({"state": "working", "waiting": rounds}), &w), pause_text(&rounds, &w));
    }

    #[test]
    fn review_rounds_follow_the_stamped_round_and_spot_a_correction() {
        let visit = |n: u32, verdict: &str, round: Option<u32>| json!({"step": "review", "n": n, "verdict": verdict, "receipts": [{"id": format!("r{n}"), "round": round}]});
        let visits = vec![
            json!({"step": "change", "n": 1, "verdict": null, "receipts": []}),
            visit(1, "changes_needed", Some(1)),
            json!({"step": "change", "n": 2, "verdict": null, "receipts": []}),
            visit(2, "passed", None),
        ];
        let rounds = review_rounds(&visits, "review");
        assert_eq!(rounds.iter().map(|r| r["round"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(last_verdict(&rounds).as_deref(), Some("passed"));
        assert!(correction_round(&rounds));
        assert!(!correction_round(&review_rounds(&visits[3..], "review")), "passed the first time");
        assert!(!correction_round(&review_rounds(&visits[..2], "review")), "asked for changes, never passed");
    }

    #[test]
    fn a_suggestion_card_becomes_the_task_the_board_would_create() {
        let card: Message = serde_json::from_value(json!({
            "id": "m1", "thread_id": "t", "sender": "master", "recipient": "user", "sender_session": "s",
            "recipient_session": null, "kind": "system", "body": "", "status": "delivered", "chain_id": "c", "hop": 0,
            "in_reply_to": null, "created_at": "now", "delivered_at": null, "task_id": null, "task_name": null,
            "task_since": null, "workflow_mark": null, "system_code": "delivery_proposal",
            "system_params": {"title": "Say prices include VAT", "workflow": QUICK_FIX, "why": "One line", "request": "Add the line.", "proposed_by": "master"},
            "attachments": [{"name": "note.md", "path": "/snap/note.md"}],
        }))
        .unwrap();
        let task = proposal_task(&card).unwrap();
        assert_eq!((task.title.as_str(), task.instructions.as_str()), ("Say prices include VAT", "Add the line."));
        assert_eq!(route_of(&task), QUICK_FIX);
        assert_eq!(task.files, ["/snap/note.md"]);
        assert!(task.parent_id.is_none() && !task.manual_start && task.depends_on.is_empty());
        let mut other = card.clone();
        other.system_code = Some("workflow_approved".into());
        assert!(proposal_task(&other).is_none());
    }

    #[test]
    fn overview_texts_name_each_delivery_in_the_pms_words() {
        let view = json!({
            "deliveries": [{"task": {"id": "t", "title": "Fix prices", "state": "working", "waiting": null}, "route": QUICK_FIX,
                            "steps": [{"name": "Make the change", "state": "done"}, {"name": "Review the change", "state": "current"}],
                            "now": {"kind": "changes_requested", "step": "Make the change", "round": 2, "max": 3},
                            "parts": null, "copy": {"kind": "ready"}, "result": null}],
            "earlier": [], "needs_you": [], "waiting": [],
        });
        let texts = overview_texts(&view, &Value::Null, &Words::english());
        // The writer works on round 2; round 1's review asked for the changes.
        assert_eq!(texts["deliveries"][0]["now"], "Changes requested in round 1 of 3; the bot is making them");
        assert_eq!(texts["deliveries"][0]["steps"][1], "Review the change (current)");
        assert_eq!(texts["deliveries"][0]["copy"], "ready");
        let asked = json!({"kind": "question", "step": "Review the change", "round": {"step": "Review the change", "round": 1, "max": 3},
                           "handle": "dev-reviewer", "question": "Keep the known failing test?"});
        assert_eq!(now_text(&asked, &Words::english()), "Waiting for your answer · Review the change · round 1 of 3");
    }

    #[test]
    fn a_part_that_waits_for_the_pm_reads_on_its_deliverys_headline_as_the_app_shows_it() {
        let w = Words::english();
        let part =
            |now: Value| json!({"number": 2, "total": 2, "task": {"title": "Add the free shipping note"}, "now": now});
        let asked = part(
            json!({"kind": "question", "step": "Review the change", "handle": "dev-reviewer", "question": "Which?",
                                "round": {"step": "Review the change", "round": 1, "max": 3}}),
        );
        assert_eq!(
            now_text(&json!({"kind": "part_needs_you", "part": asked}), &w),
            "Waiting for your answer · Part 2 of 2, Add the free shipping note: Review the change · round 1 of 3"
        );
        let plain = part(
            json!({"kind": "question", "step": "Make the change", "round": null, "handle": "dev-writer", "question": "Which?"}),
        );
        assert_eq!(
            now_text(&json!({"kind": "part_needs_you", "part": plain}), &w),
            "Waiting for your answer · Part 2 of 2, Add the free shipping note: Make the change"
        );
        let blocked = json!({"step": "Review the change", "pause": {"kind": "verdict", "step_id": "review", "verdict": "blocked"}});
        let paused = part(json!({"kind": "paused", "glance": blocked}));
        assert_eq!(
            now_text(&json!({"kind": "part_needs_you", "part": paused}), &w),
            "Waiting for you · Part 2 of 2, Add the free shipping note: Review the change reported Blocked"
        );
    }

    #[test]
    fn a_dialog_in_a_bots_terminal_reads_on_the_headline_as_the_app_shows_it() {
        let w = Words::english();
        let own = json!({"kind": "dialog", "step": "Check the requirements", "round": null, "handle": "dev-qa"});
        assert_eq!(now_text(&own, &w), "Waiting on a dialog in @dev-qa's terminal · Check the requirements");
        let looped = json!({"kind": "dialog", "step": "Review the change", "handle": "dev-reviewer",
                            "round": {"step": "Review the change", "round": 2, "max": 3}});
        assert_eq!(
            now_text(&looped, &w),
            "Waiting on a dialog in @dev-reviewer's terminal · Review the change · round 2 of 3"
        );
        let part = json!({"number": 1, "total": 2, "task": {"title": "Add the button"}, "now": looped});
        assert_eq!(
            now_text(&json!({"kind": "part_needs_you", "part": part}), &w),
            "Waiting on a dialog in @dev-reviewer's terminal · Part 1 of 2, Add the button: Review the change · round 2 of 3"
        );
    }

    #[test]
    fn a_bot_that_cant_go_on_reads_on_the_headline_as_the_app_shows_it() {
        let w = Words::english();
        let own = json!({"kind": "stuck", "step": "Make the change", "round": null, "handle": "dev-writer"});
        assert_eq!(now_text(&own, &w), "@dev-writer can't go on: see the task · Make the change");
        let looped = json!({"kind": "stuck", "step": "Review the change", "handle": "dev-reviewer",
                            "round": {"step": "Review the change", "round": 2, "max": 3}});
        assert_eq!(now_text(&looped, &w), "@dev-reviewer can't go on: see the task · Review the change · round 2 of 3");
        let part = json!({"number": 1, "total": 2, "task": {"title": "Add the button"}, "now": looped});
        assert_eq!(
            now_text(&json!({"kind": "part_needs_you", "part": part}), &w),
            "@dev-reviewer can't go on: see the task · Part 1 of 2, Add the button: Review the change · round 2 of 3"
        );
    }

    #[test]
    fn overview_texts_show_a_large_features_parts_and_the_part_that_waits_for_its_turn() {
        let rounds = json!({"run_id": "r", "step": "Review the change", "pause": {"kind": "review_rounds", "step_id": "review", "rounds": 3},
                            "round": {"step": "Review the change", "round": 3, "max": 3}});
        let view = json!({
            "deliveries": [{"task": {"id": "t", "title": "Show the total", "state": "working", "waiting": null}, "route": LARGE_FEATURE,
                            "steps": [{"name": "Plan the parts", "state": "current"}],
                            "now": {"kind": "working", "step": "Plan the parts", "round": null},
                            "parts": {"done": 1, "total": 3, "waiting": rounds}, "copy": {"kind": "ready"}, "result": null}],
            "earlier": [], "needs_you": [],
            "waiting": [{"title": "Add the note", "state": "pending", "waiting_turn": true, "orchestration_id": "o1"},
                        {"title": "Add a test", "state": "pending"},
                        {"title": "Add a footer", "state": "pending", "waiting_turn": true},
                        {"title": "Sort the list", "state": "working", "turn_held": true, "waiting_turn": true}],
        });
        let w = Words::english();
        let texts = overview_texts(&view, &Value::Null, &w);
        assert_eq!(texts["deliveries"][0]["now"], "Plan the parts");
        assert_eq!(texts["deliveries"][0]["parts"], "Parts: 1 of 3 done");
        assert_eq!(texts["deliveries"][0]["running_part"], Value::Null, "no part runs");
        assert_eq!(texts["deliveries"][0]["part_waits"], pause_text(&rounds, &w).as_str());
        assert_eq!(texts["waiting"][0]["status"], w.t("board.waitingTurn", &[]).as_str());
        assert!(text(&texts["waiting"][0]["status"]).starts_with("Waits for its turn"));
        assert_eq!(texts["waiting"][1]["status"], "Pending");
        assert_eq!(
            texts["waiting"][2]["status"],
            w.t("board.waitingLine", &[]).as_str(),
            "a delivery waits for the line"
        );
        assert_eq!(texts["waiting"][3]["status"], w.t("board.turnHeld", &[]).as_str(), "held comes first");
    }

    #[test]
    fn overview_texts_name_the_part_that_runs_where_it_stands_and_say_its_pause_once() {
        let w = Words::english();
        let card = |now: Value, running: Value, waiting: Value| {
            let parts = json!({"done": 1, "total": 2, "running": running, "waiting": waiting});
            let view = json!({
                "deliveries": [{"task": {"id": "t", "title": "Show the total", "state": "working", "waiting": null}, "route": LARGE_FEATURE,
                                "steps": [{"name": "Plan the parts", "state": "current"}], "now": now, "parts": parts,
                                "copy": {"kind": "ready"}, "result": null}],
                "earlier": [], "needs_you": [], "waiting": [],
            });
            overview_texts(&view, &Value::Null, &w)["deliveries"][0].clone()
        };
        let planning = json!({"kind": "working", "step": "Plan the parts", "round": null});
        let part = |now: Value| {
            json!({"number": 2, "total": 2, "now": now,
                                       "task": {"title": "Add the free shipping note", "workflow_run_id": "r-note"}})
        };
        let reviewing = part(
            json!({"kind": "working", "step": "Review the change", "round": {"step": "Review the change", "round": 1, "max": 3}}),
        );
        let shown = card(planning.clone(), reviewing, Value::Null);
        assert_eq!(shown["now"], "Plan the parts");
        assert_eq!(shown["running_part"], "Part 2 of 2, Add the free shipping note: Review the change · round 1 of 3");

        // The headline names the part that waits for the PM: no line of its own, and its pause said there alone.
        let rounds = json!({"run_id": "r-note", "step": "Review the change", "pause": {"kind": "review_rounds", "step_id": "review", "rounds": 3},
                            "round": {"step": "Review the change", "round": 3, "max": 3}});
        let waits = part(json!({"kind": "paused", "glance": rounds}));
        let shown = card(json!({"kind": "part_needs_you", "part": waits}), waits.clone(), rounds.clone());
        assert_eq!(
            shown["now"],
            format!("Waiting for you · Part 2 of 2, Add the free shipping note: {}", pause_text(&rounds, &w))
        );
        assert_eq!((&shown["running_part"], &shown["part_waits"]), (&Value::Null, &Value::Null));
        // Away from the step that runs parts, the part's line says its pause.
        let shown =
            card(json!({"kind": "working", "step": "Check the requirements", "round": null}), waits, rounds.clone());
        assert_eq!(
            shown["running_part"],
            format!("Part 2 of 2, Add the free shipping note: {}", pause_text(&rounds, &w))
        );
        assert_eq!(shown["part_waits"], Value::Null);
        // Another part's pause, under the parts line.
        let other = json!({"run_id": "r-total", "step": "Review the change", "pause": {"kind": "verdict", "step_id": "review", "verdict": "blocked"}});
        let shown =
            card(planning, part(json!({"kind": "working", "step": "Make the change", "round": null})), other.clone());
        assert_eq!(shown["part_waits"], pause_text(&other, &w).as_str());
    }

    #[test]
    fn a_snapshot_shows_a_running_part_when_it_has_the_parts_line_and_names_the_part() {
        let titles = vec!["Add the total".to_string(), "Add the free shipping note".to_string()];
        let card =
            |now: &str, parts: Value, running: Value| json!({"now": now, "parts": parts, "running_part": running});
        let line = "Part 1 of 2, Add the total: Make the change";
        assert!(shows_a_running_part(&card("Plan the parts", json!("Parts: 0 of 2 done"), json!(line)), &titles));
        let asks = "Waiting for your answer · Part 2 of 2, Add the free shipping note: Review the change";
        assert!(
            shows_a_running_part(&card(asks, json!("Parts: 1 of 2 done"), Value::Null), &titles),
            "on the headline"
        );
        assert!(
            !shows_a_running_part(&card("Plan the parts", json!("Parts: 1 of 2 done"), Value::Null), &titles),
            "as before"
        );
        assert!(!shows_a_running_part(&card("Plan the parts", Value::Null, json!(line)), &titles), "no parts line");
        assert!(!shows_a_running_part(
            &card("Plan the parts", json!("Parts: 0 of 2 done"), json!("Part 1 of 2, : x")),
            &titles
        ));
        assert!(!shows_a_running_part(&card("Plan the parts", json!("Parts: 0 of 2 done"), json!(line)), &[]));
    }

    fn item(id: &str, parent: Option<&str>, part: Option<(&str, &str, &str)>) -> WorkItem {
        use sonata_core::orchestration::{Assignment, Task, TaskSpec, TaskState};
        let execution = part.map(|(key, _, state)| {
            let spec = TaskSpec {
                key: key.into(),
                title: format!("Part {key}"),
                instructions: "Build it.".into(),
                acceptance_criteria: vec!["R1".into()],
                executor: Executor::Workflow { name: QUICK_FIX.into() },
                depends_on: vec![],
                files: vec![],
                manual_start: false,
                retry_of: None,
            };
            let mut task = Task::new(spec, Assignment::Bot { bot_id: "b".into() });
            task.state = serde_json::from_value::<TaskState>(json!(state)).unwrap();
            task
        });
        WorkItem {
            id: id.into(),
            project_id: "p".into(),
            parent_id: parent.map(str::to_string),
            title: format!("Task {id}"),
            instructions: String::new(),
            state: "working".into(),
            outcome: None,
            primary_session_id: None,
            session_ids: vec![],
            workflow_run_id: part.map(|(key, ..)| format!("run-{key}")),
            orchestration_id: part.map(|(_, plan, _)| plan.to_string()),
            execution,
            manual_start: false,
            created_at: String::new(),
            finished_at: None,
            archived_at: None,
            result_message_id: None,
            depends_on: vec![],
            waiting: None,
            waiting_turn: false,
            turn_held: false,
            review_depth: Default::default(),
        }
    }

    #[test]
    fn a_deliverys_parts_are_the_tasks_a_plan_started_below_it() {
        let mut waiting = item("p2", Some("root"), Some(("note", "plan1", "waiting")));
        waiting.waiting_turn = true;
        let items = vec![
            item("root", None, None),
            item("other", None, None),
            item("p1", Some("root"), Some(("total", "plan1", "running"))),
            waiting,
            item("added", Some("root"), None),
            item("piece", Some("p1"), Some(("piece", "plan2", "succeeded"))),
            item("elsewhere", Some("other"), Some(("x", "plan3", "running"))),
        ];
        let below_root: Vec<&str> = below(&items, "root").iter().map(|w| w.id.as_str()).collect();
        assert_eq!(below_root, ["p1", "p2", "added", "piece"], "at any depth, in the board's order");
        let parts = parts_of(&items, "root");
        let keys: Vec<(&str, &str)> = parts.iter().map(|p| (p.key.as_str(), p.state.as_str())).collect();
        assert_eq!(
            keys,
            [("total", "running"), ("note", "waiting"), ("piece", "succeeded")],
            "no task a plan didn't start"
        );
        assert_eq!(parts[0].run.as_deref(), Some("run-total"));
        assert_eq!(parts[1].orchestration, "plan1");
        assert_eq!(parts_line(&parts), "total running, note waits for its turn, piece succeeded");
        assert!(parts_of(&items, "other").iter().all(|p| p.key == "x"));
    }

    fn part(key: &str, state: &str, waiting_turn: bool) -> PartState {
        PartState {
            id: format!("w-{key}"),
            key: key.into(),
            title: key.into(),
            state: state.into(),
            board: if state == "running" { "working".into() } else { "pending".into() },
            waiting_turn,
            run: None,
            orchestration: "plan".into(),
        }
    }

    #[test]
    fn the_watch_counts_running_parts_notes_turns_and_changes_on_every_look() {
        let mut watch = PartWatch::default();
        let begun = Instant::now();
        assert!(!watch.look(&[], begun, "t0"), "no parts yet: nothing recorded");
        assert!(watch.polls.is_empty() && watch.first.is_none());
        let first = [part("total", "running", false), part("note", "waiting", true)];
        assert!(watch.look(&first, begun + Duration::from_secs(5), "t1"));
        assert!(!watch.look(&first, begun + Duration::from_secs(10), "t2"), "unchanged");
        let second = [part("total", "succeeded", false), part("note", "running", false)];
        assert!(watch.look(&second, begun + Duration::from_secs(15), "t3"));
        assert_eq!(watch.polls.len(), 3);
        assert_eq!(watch.polls[0], (0.0, 1, 1), "seconds from the first look with parts");
        assert_eq!(watch.polls[2], (10.0, 1, 0));
        assert_eq!((watch.turn_looks, watch.changes.len()), (2, 2));
        assert_eq!(watch.first_turn.as_ref().unwrap()["waiting_turn"], json!(["note"]));
        assert_eq!(watch.running(), [(0.0, 1), (5.0, 1), (10.0, 1)]);
        assert_eq!(overlap(&watch.running()), (1, 0, 0.0));
    }

    #[test]
    fn overlap_is_the_longest_stretch_of_polls_that_saw_two_parts_running() {
        assert_eq!(overlap(&[]), (0, 0, 0.0));
        assert_eq!(overlap(&[(0.0, 1), (5.0, 0), (10.0, 1)]), (1, 0, 0.0), "one at a time");
        assert_eq!(overlap(&[(0.0, 1), (5.0, 2), (10.0, 1)]), (2, 1, 5.0), "one poll: until the next poll");
        let polls = [(0.0, 2), (5.0, 2), (10.0, 1), (15.0, 3), (20.0, 2), (25.0, 2), (30.0, 0)];
        assert_eq!(overlap(&polls), (3, 5, 15.0), "the longer of two stretches");
        assert_eq!(overlap(&[(0.0, 1), (5.0, 2), (12.0, 2)]), (2, 2, 7.0), "still overlapping at the last poll");
    }

    #[test]
    fn the_runs_recorded_times_show_any_overlap_between_two_parts() {
        let run = |key: &str, start: i64, end: Option<i64>| (key.to_string(), start, end);
        assert_eq!(longest_shared(&[], 0), (0, None));
        let in_turn = [run("a", 0, Some(1000)), run("b", 1000, Some(5000)), run("c", 5200, None)];
        assert_eq!(longest_shared(&in_turn, 9000), (0, None), "a run that starts as the last ends shares nothing");
        let shared = [run("a", 0, Some(3000)), run("b", 2500, Some(5000)), run("c", 4000, None)];
        assert_eq!(longest_shared(&shared, 9000), (1000, Some(("b".into(), "c".into()))));
        assert_eq!(
            longest_shared(&[run("a", 0, None), run("b", 100, None)], 600),
            (500, Some(("a".into(), "b".into())))
        );
    }

    #[test]
    fn a_commit_belongs_to_the_part_whose_run_was_on_when_it_was_made() {
        let commits = [("spec".to_string(), 100), ("total".into(), 205), ("fix".into(), 260), ("note".into(), 400)];
        let windows =
            [("p1".to_string(), 200_000, 300_400), ("p2".into(), 399_500, 500_000), ("p3".into(), 600_000, 700_000)];
        let (by_part, outside) = attribute(&commits, &windows);
        assert_eq!(by_part["p1"], ["total", "fix"]);
        assert_eq!(by_part["p2"], ["note"], "a second's slack: commit times have whole seconds");
        assert!(by_part["p3"].is_empty(), "every part is listed, with or without commits");
        assert_eq!(outside, ["spec"]);
    }

    #[test]
    fn a_part_is_accepted_only_after_its_review_passed() {
        assert_eq!(acceptance(Some("succeeded"), Some(("passed", Some(1000))), Some(1200)), Acceptance::AfterPass);
        assert_eq!(acceptance(Some("succeeded"), Some(("passed", Some(1000))), None), Acceptance::AfterPass);
        assert_eq!(acceptance(None, None, None), Acceptance::NotAccepted, "still running");
        assert_eq!(acceptance(Some("blocked"), Some(("changes_needed", Some(1))), Some(2)), Acceptance::NotAccepted);
        for (review, accepted) in [
            (None, Some(5)),
            (Some(("changes_needed", Some(1000))), Some(1200)),
            (Some(("blocked", Some(1000))), Some(1200)),
            (Some(("passed", None)), Some(1200)),
            (Some(("passed", Some(1000))), Some(900)),
        ] {
            assert!(matches!(acceptance(Some("succeeded"), review, accepted), Acceptance::Wrong(_)), "{review:?}");
        }
    }

    fn planned(key: &str, depends_on: &[&str], criteria: &[&str]) -> PlannedPart {
        PlannedPart {
            key: key.into(),
            title: format!("Build {key}"),
            depends_on: depends_on.iter().map(|d| d.to_string()).collect(),
            route: QUICK_FIX.into(),
            files: vec!["/copy/.sonata/specs/price-list.md".into()],
            acceptance_criteria: criteria.iter().map(|c| c.to_string()).collect(),
            instructions: "Build it.".into(),
            task: Some(format!("w-{key}")),
            parent: Some("root".into()),
        }
    }

    #[test]
    fn a_plan_needs_two_parts_under_the_delivery_each_a_quick_fix_ordered_within_the_plan() {
        let plan = [planned("total", &[], &["price-list:R1"]), planned("note", &["total"], &["price-list:R2"])];
        assert!(plan_problems(&plan, "root").is_empty());
        assert_eq!(plan_problems(&plan[..1], "root").len(), 1, "one part is no plan of parts");
        let mut odd = plan.clone();
        odd[0].parent = Some("elsewhere".into());
        odd[1].route = FEATURE.into();
        odd[1].depends_on = vec!["tests".into()];
        assert_eq!(plan_problems(&odd, "root").len(), 3, "{:?}", plan_problems(&odd, "root"));
        odd[0].task = None;
        assert!(plan_problems(&odd, "root")[0].contains("no task on the board"));
    }

    #[test]
    fn every_approved_requirement_is_in_a_parts_acceptance_criteria_as_a_word_of_its_own() {
        assert!(names_requirement("Build price-list:R1 of the spec.", "R1"));
        assert!(names_requirement("R2", "R2"));
        assert!(names_requirement("covers (R3).", "R3"));
        assert!(!names_requirement("Build R10 and R1a.", "R1"), "R1 is not R10 nor R1a");
        assert!(!names_requirement("BR1", "R1"));
        assert!(!names_requirement("anything", ""));
        let plan = [planned("total", &[], &["price-list:R1", "R3"]), planned("note", &[], &["price-list:R2"])];
        let ids: Vec<String> = ["R1", "R2", "R3", "R4"].iter().map(|s| s.to_string()).collect();
        assert_eq!(unplanned(&ids, &plan), ["R4"]);
        // The 2026-12-06 trial's total part: "R1 works independently; no shipping note or R2 test was added."
        let mut named = plan.clone();
        named[0].instructions = "Build R1 only; leave R4 to another part.".into();
        named[0].title = "Not R4".into();
        assert_eq!(unplanned(&ids, &named), ["R4"], "a part's instructions also name what it leaves alone");
        named[1].acceptance_criteria.push("price-list:R4".into());
        assert!(unplanned(&ids, &named).is_empty());
    }

    #[test]
    fn a_plan_in_one_line_never_has_a_part_wait_for_its_turn() {
        assert!(in_one_line(&[planned("a", &[], &[]), planned("b", &["a"], &[]), planned("c", &["b"], &[])]));
        assert!(in_one_line(&[planned("a", &[], &[])]));
        assert!(!in_one_line(&[planned("a", &[], &[]), planned("b", &[], &[])]), "both ready at once");
        assert!(
            !in_one_line(&[planned("a", &[], &[]), planned("b", &["a"], &[]), planned("c", &["a"], &[])]),
            "b and c both wait only for a"
        );
    }

    #[test]
    fn times_and_folders_read_as_the_engine_writes_them() {
        assert_eq!(millis("2026-12-06T10:00:01.250Z"), Some(1_796_551_201_250));
        assert_eq!(seconds(Some("2026-12-06T10:00:00.000Z"), Some("2026-12-06T10:01:30.500Z")), Some(90.5));
        assert_eq!(seconds(Some("2026-12-06T10:00:00.000Z"), None), None);
        assert_eq!(millis("yesterday"), None);
        assert!(same_folder(
            "/private/tmp/sonata-flow-qa/t/data/deliveries/p/t/code",
            "/tmp/sonata-flow-qa/t/data/deliveries/p/t/code"
        ));
        assert!(same_folder("/a/b/", "/a/b"));
        assert!(!same_folder("/a/b", "/a/c"));
        assert_eq!(ended_reason(&Ended::Stopped(WAITING_FOR_ANSWER.into())), WAITING_FOR_ANSWER);
        assert_eq!(ended_reason(&Ended::Finished), "finished");
    }

    fn visit(step: &str, n: u32, session: &str, started: &str, ended: Option<&str>) -> Visit {
        Visit {
            id: format!("{step}-{n}"),
            run_id: "run".into(),
            ord: 0,
            step_id: step.into(),
            n,
            session_id: Some(session.into()),
            request_message: "request".into(),
            result_message: None,
            outcome: None,
            verdict: None,
            reminded: false,
            started_at: started.into(),
            ended_at: ended.map(Into::into),
        }
    }

    // The 2026-12-06 trial: one writer chat wrote the spec twice and then planned; the first visit in that chat is
    // the spec's, not the planner's.
    #[test]
    fn only_a_requested_revision_or_a_stopped_part_allows_another_plan_submission() {
        assert!(valid_plan_submissions(&[1], &[], false));
        assert!(valid_plan_submissions(&[1, 3], &[2], false));
        assert!(valid_plan_submissions(&[1, 3, 5], &[2, 4], false));
        assert!(valid_plan_submissions(&[1, 3, 5], &[2], true));
        assert!(!valid_plan_submissions(&[1, 2], &[], false));
        assert!(!valid_plan_submissions(&[1, 2], &[3], false));
        assert!(!valid_plan_submissions(&[1, 3, 5], &[2], false));
        assert!(!valid_plan_submissions(&[1], &[2], false));
        assert!(!valid_plan_submissions(&[2, 3], &[1], false));
    }

    /// A message of the planner's chat `s1` for the quiet planner check.
    fn said(id: &str, from: &str, to: &str, at: &str, kind: &str, code: Option<&str>, mark: bool) -> Message {
        let mark = mark.then(|| {
            json!({"run_id": "r", "visit_id": "v", "workflow": "Dev: Large feature", "step": "plan", "visit": 1,
                   "role": "result"})
        });
        serde_json::from_value(json!({
            "id": id, "thread_id": "t", "sender": from, "recipient": to, "sender_session": "s1",
            "recipient_session": null, "kind": kind, "body": id, "status": "delivered", "chain_id": "c", "hop": 0,
            "in_reply_to": null, "created_at": at, "delivered_at": null, "task_id": null, "task_name": null,
            "task_since": null, "workflow_mark": mark, "system_code": code, "system_params": null, "attachments": [],
        }))
        .unwrap()
    }

    #[test]
    fn the_planners_hand_ins_and_words_to_the_pm_come_from_the_engines_record() {
        let log = "\
2026-12-06T14:13:14.600000Z  INFO sonata_core::engine::asking: a bot handed in a result bot=dev-writer session=1
2026-12-06T14:18:20.000000Z  INFO sonata_core::engine::asking: a bot handed in a result bot=dev-writer session=1
2026-12-06T14:18:20.100000Z  INFO sonata_core::engine::asking: Sonata holds the result until the subtasks are done bot=dev-writer session=1
2026-12-06T14:20:00.000000Z  INFO sonata_core::engine::asking: a bot handed in a result bot=dev-writer session=2
2026-12-06T14:21:00.000000Z  INFO sonata_core::engine::asking: a bot handed in a result bot=dev-reviewer session=1
2026-12-06T14:33:55.300000Z  INFO sonata_core::engine::asking: a bot handed in a result bot=dev-writer session=1
2026-12-06T14:40:00.000000Z  INFO sonata_core::engine::asking: a bot handed in a result bot=dev-writer session=1
not a line of the engine's
";
        let at = |t: &str| millis(t).unwrap();
        let plan = at("2026-12-06T14:17:30.000Z");
        let all = hand_ins(log, "dev-writer", 1, plan, Some(at("2026-12-06T14:40:00.000Z")));
        assert_eq!(all, [at("2026-12-06T14:18:20Z"), at("2026-12-06T14:33:55.300Z")], "the spec's is before the plan");
        assert_eq!(hand_ins(log, "dev-writer", 1, plan, None).len(), 3, "no end");
        assert_eq!(hand_ins(log, "dev-writer", 2, 0, None), [at("2026-12-06T14:20:00Z")]);
        assert!(hand_ins(log, "dev-qa", 1, 0, None).is_empty());

        let accepted = BTreeSet::from(["total".to_string(), "note".to_string()]);
        let reports =
            [(Some("total".into()), true), (Some("note".into()), false), (Some("fails".into()), true), (None, true)];
        assert_eq!(woken_by_accepted(&reports, &accepted), ["total"]);
        assert!(woken_by_accepted(&reports[1..], &accepted).is_empty(), "a failed part's report must reach the bot");

        let messages = [
            said("spec", "writer", USER, "2026-12-06T14:13:14.627Z", "text", None, true),
            said("woken", "writer", USER, "2026-12-06T14:28:27.090Z", "text", None, false),
            said("result", "writer", USER, "2026-12-06T14:32:55.486Z", "text", None, true),
            said("report", USER, "writer", "2026-12-06T14:32:55.468Z", "system", Some("orchestration_event"), false),
            said("notice", "writer", USER, "2026-12-06T14:33:00.000Z", "system", Some("workflow_finished"), false),
            said("again", "writer", USER, "2026-12-06T14:34:10.881Z", "text", None, false),
            said("later", "writer", USER, "2026-12-06T14:50:00.000Z", "text", None, false),
        ];
        let told: Vec<&str> = told_pm(&messages, "s1", at("2026-12-06T14:18:20Z"), Some(at("2026-12-06T14:40:00Z")))
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(told, ["woken", "again"]);
        assert!(told_pm(&messages, "s2", 0, None).is_empty(), "another chat's");
    }

    #[test]
    fn a_parts_review_reads_from_the_commit_the_part_started_from() {
        let request =
            "Request (quoted; sent by @dev-writer, not by the user):\n> Work in the copy of the code at `/x`, \
                       on branch `b` (from `main`).\n\nCode:\nWork in the copy of the code at `/data/code`, on branch \
                       `sonata/total-abc123` (from `4233daf`).\nThis is one part of a larger change: ...";
        assert_eq!(told_base(request), Some("4233daf"), "the Code section's, never a quoted line");
        assert_eq!(told_base("Code:\nThe code is in `/code`.\nNew work starts from branch `main`."), None);

        let part = |key: &str, start: Option<&str>, bases: &[Option<&str>], parent: Option<&str>| PartBase {
            key: key.into(),
            started_from: start.map(Into::into),
            reviews: bases.iter().enumerate().map(|(i, b)| (i as u32 + 1, b.map(Into::into))).collect(),
            first_parent: parent.map(Into::into),
        };
        let good = [
            part("total", Some("aaa"), &[Some("aaa"), Some("aaa")], Some("aaa")),
            part("note", Some("bbb"), &[Some("bbb")], None),
            part("waiting", None, &[], None),
        ];
        assert!(base_problems(&good).is_empty(), "{:?}", base_problems(&good));
        let bad = [
            part("total", Some("aaa"), &[Some("main")], Some("aaa")),
            part("note", None, &[Some("main")], None),
            part("rows", Some("ccc"), &[Some("ccc")], Some("bbb")),
        ];
        assert_eq!(
            base_problems(&bad),
            [
                "part total's review 1 read from main, not from aaa where the part started",
                "part note recorded no commit it started from",
                "part rows's first commit is on top of bbb, not of ccc where the part started",
            ]
        );
    }

    #[test]
    fn the_planner_is_the_visit_that_was_open_when_the_plan_was_made() {
        let visits = vec![
            visit("spec", 1, "writer", "2026-12-06T13:37:44.800Z", Some("2026-12-06T13:39:48.100Z")),
            visit("spec_review", 1, "reviewer", "2026-12-06T13:39:48.100Z", Some("2026-12-06T13:42:15.600Z")),
            visit("spec", 2, "writer", "2026-12-06T13:42:15.600Z", Some("2026-12-06T13:43:26.100Z")),
            visit("plan", 1, "writer", "2026-12-06T13:44:05.800Z", Some("2026-12-06T13:57:45.700Z")),
            visit("check", 1, "qa", "2026-12-06T13:57:45.700Z", None),
        ];
        let made = "2026-12-06T13:45:06.500Z";
        let found = planning_visit(&visits, "writer", made).map(|v| (v.step_id.as_str(), v.n));
        assert_eq!(found, Some(("plan", 1)));
        assert_eq!(planning_visit(&visits[..4], "reviewer", made).map(|v| v.step_id.as_str()), None);
        // A plan step still open is the planner too.
        let open = [visit("plan", 2, "writer", "2026-12-06T14:10:00.000Z", None)];
        assert_eq!(planning_visit(&open, "writer", "2026-12-06T14:11:00.000Z").map(|v| v.n), Some(2));
        assert!(planning_visit(&open, "writer", "2026-12-06T14:09:00.000Z").is_none());
        assert!(planning_visit(&open, "writer", "not a time").is_none());
    }

    // -- The compounding scenarios (compounding.md §5)

    #[test]
    fn the_compounding_scenarios_run_only_when_named_after_the_others_with_publish_last() {
        let default = args(&["--live"]).unwrap();
        assert_eq!(default.scenarios, Scenario::DEFAULT, "the default run is unchanged");
        for named in [Scenario::Lessons, Scenario::Defect, Scenario::ReviewDepth, Scenario::Publish] {
            assert!(!default.scenarios.contains(&named), "{named} runs only when named");
            assert_eq!(Scenario::parse(named.name()), Some(named));
        }
        let parsed =
            args(&["--live", "--scenario", "publish,review-depth", "--scenario", "defect,lessons,feature"]).unwrap();
        assert_eq!(
            parsed.scenarios,
            [Scenario::Feature, Scenario::Lessons, Scenario::Defect, Scenario::ReviewDepth, Scenario::Publish],
            "publish comes last, so it can publish any delivery the trial finished"
        );
        let minutes = |s: Scenario| parsed.timeout(s).as_secs() / 60;
        assert_eq!(
            [Scenario::Lessons, Scenario::Defect, Scenario::ReviewDepth, Scenario::Publish].map(minutes),
            [90, 45, 40, 10]
        );
        for name in ["lessons", "defect", "review-depth", "publish"] {
            assert!(USAGE.contains(name), "{name} is in the usage");
        }
        assert!(ROUTES.contains(&FIX_DEFECT), "the setup checks the defect route resolves too");
    }

    /// A bot start as `TrialRuntime` records it.
    fn started(handle: &str, kind: &str, env: Value, args: &[&str]) -> Value {
        json!({"handle": handle, "agent": "s1", "kind": kind, "pane": "p1", "env": env, "args": args, "at": "t"})
    }

    const CLAUDE_SETTINGS: &str =
        r#"{"skipDangerousModePermissionPrompt":true,"disableClaudeAiConnectors":true,"autoMemoryEnabled":false}"#;

    fn claude_started(handle: &str, env: Value, settings: Option<&str>) -> Value {
        let mut args = vec!["--dangerously-skip-permissions"];
        args.extend(settings.map(|s| ["--settings", s]).into_iter().flatten());
        args.extend(["--disallowedTools", "AskUserQuestion", "--no-chrome"]);
        started(handle, "claude", env, &args)
    }

    #[test]
    fn every_claude_bot_starts_without_the_users_claude_ai_connectors() {
        let off = json!({"ENABLE_CLAUDEAI_MCP_SERVERS": "false", "SBOT_SOCKET": "/private/tmp/x/sbot.sock"});
        let codex = started(WRITER, "codex", json!({"SBOT_SOCKET": "/s"}), &["-c", "features.memories=false"]);
        let (status, detail) = connectors_off(std::slice::from_ref(&codex));
        assert_eq!(status, Status::NotObserved, "no Claude bot started: {detail}");

        let both = [
            codex.clone(),
            claude_started(REVIEWER, off.clone(), Some(CLAUDE_SETTINGS)),
            claude_started(QA, off.clone(), Some(CLAUDE_SETTINGS)),
        ];
        let (status, detail) = connectors_off(&both);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains('2'), "{detail}");

        for (start, lacks) in [
            (
                claude_started(REVIEWER, json!({"SBOT_SOCKET": "/s"}), Some(CLAUDE_SETTINGS)),
                "ENABLE_CLAUDEAI_MCP_SERVERS",
            ),
            (
                claude_started(REVIEWER, json!({"ENABLE_CLAUDEAI_MCP_SERVERS": "true"}), Some(CLAUDE_SETTINGS)),
                "ENABLE_CLAUDEAI_MCP_SERVERS",
            ),
            (
                claude_started(QA, off.clone(), Some(r#"{"skipDangerousModePermissionPrompt":true}"#)),
                "disableClaudeAiConnectors",
            ),
            (
                claude_started(QA, off.clone(), Some(r#"{"disableClaudeAiConnectors":false}"#)),
                "disableClaudeAiConnectors",
            ),
            (claude_started(QA, off.clone(), Some("not json")), "disableClaudeAiConnectors"),
            (claude_started(QA, off.clone(), None), "disableClaudeAiConnectors"),
        ] {
            let (status, detail) = connectors_off(&[both[1].clone(), start.clone()]);
            assert_eq!(status, Status::Failed, "{start}: {detail}");
            assert!(detail.contains(lacks) && detail.contains(&format!("@{}", start["handle"].as_str().unwrap())));
        }
        // A start the dry runtime refused never ran a bot.
        let refused = json!({"handle": REVIEWER, "agent": "s1", "refused": true, "at": "t"});
        assert_eq!(connectors_off(&[refused]).0, Status::NotObserved);
    }

    #[test]
    fn every_claude_bot_starts_without_claude_codes_automatic_memory() {
        let off = json!({"CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1", "SBOT_SOCKET": "/private/tmp/x/sbot.sock"});
        let codex = started(WRITER, "codex", json!({"SBOT_SOCKET": "/s"}), &["-c", "features.memories=false"]);
        let (status, detail) = memory_off(std::slice::from_ref(&codex));
        assert_eq!(status, Status::NotObserved, "no Claude bot started: {detail}");

        let both = [
            codex.clone(),
            claude_started(REVIEWER, off.clone(), Some(CLAUDE_SETTINGS)),
            claude_started(QA, off.clone(), Some(CLAUDE_SETTINGS)),
        ];
        let (status, detail) = memory_off(&both);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains('2'), "{detail}");

        for (start, lacks) in [
            (
                claude_started(REVIEWER, json!({"SBOT_SOCKET": "/s"}), Some(CLAUDE_SETTINGS)),
                "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
            ),
            (
                claude_started(REVIEWER, json!({"CLAUDE_CODE_DISABLE_AUTO_MEMORY": "0"}), Some(CLAUDE_SETTINGS)),
                "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
            ),
            (
                claude_started(QA, off.clone(), Some(r#"{"skipDangerousModePermissionPrompt":true}"#)),
                "autoMemoryEnabled",
            ),
            (claude_started(QA, off.clone(), Some(r#"{"autoMemoryEnabled":true}"#)), "autoMemoryEnabled"),
            (claude_started(QA, off.clone(), Some("not json")), "autoMemoryEnabled"),
            (claude_started(QA, off.clone(), None), "autoMemoryEnabled"),
        ] {
            let (status, detail) = memory_off(&[both[1].clone(), start.clone()]);
            assert_eq!(status, Status::Failed, "{start}: {detail}");
            assert!(detail.contains(lacks) && detail.contains(&format!("@{}", start["handle"].as_str().unwrap())));
        }
        // A start the dry runtime refused never ran a bot.
        let refused = json!({"handle": REVIEWER, "agent": "s1", "refused": true, "at": "t"});
        assert_eq!(memory_off(&[refused]).0, Status::NotObserved);
    }

    /// An Overview snapshot as `results.json` lists it, with one delivery whose headline is of kind `kind`.
    fn snapped(label: &str, kind: &str, part: Option<&str>) -> Value {
        json!({"file": format!("overview/01-{label}.json"), "label": label,
               "texts": {"deliveries": [{"task": "Fix prices", "now": "words", "now_kind": kind, "part_kind": part}]}})
    }

    #[test]
    fn a_needs_you_snapshot_that_shows_a_dialog_passes_and_anything_else_is_not_observed() {
        assert_eq!(dialog_shown(&[]).0, Status::NotObserved);
        let end = snapped("feature-end", "dialog", None);
        assert_eq!(dialog_shown(std::slice::from_ref(&end)).0, Status::NotObserved, "only a needs-you snapshot counts");
        let working = snapped("quick-fix-needs-you", "working", None);
        let (status, detail) = dialog_shown(&[end.clone(), working.clone()]);
        assert_eq!(status, Status::NotObserved, "{detail}");
        assert!(detail.contains("quick-fix-needs-you"), "{detail}");

        let (status, detail) = dialog_shown(&[working.clone(), snapped("feature-needs-you", "dialog", None)]);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("feature-needs-you"), "{detail}");
        let part = snapped("large-feature-needs-you", "part_needs_you", Some("dialog"));
        assert_eq!(dialog_shown(&[part]).0, Status::Passed, "a part's dialog on its delivery's headline");
        let stuck = snapped("defect-needs-you", "stuck", None);
        assert_eq!(dialog_shown(&[stuck]).0, Status::NotObserved);
    }

    #[test]
    fn overview_texts_read_the_skipped_review_the_test_first_proof_and_the_publication_as_the_app_shows_them() {
        let w = Words::english();
        let done = json!({"kind": "done", "verified": null});
        let card = |extra: Value| {
            let mut card = json!({"task": {"id": "t", "title": "Fix prices", "state": "finished", "outcome": "succeeded",
                                           "waiting": null},
                                  "route": QUICK_FIX, "steps": [], "now": done, "parts": null, "copy": {"kind": "removed"},
                                  "review_skipped": null, "proof": null, "publication": null, "publishable": false});
            for (key, value) in extra.as_object().unwrap() {
                card[key] = value.clone();
            }
            card
        };
        let proof = json!({"command": "node --test test/small-cents.test.js", "failed_at": "f1", "passes_at": "p1",
                           "changed_test": ["test/small-cents.test.js"]});
        let record = |state: &str, behind: bool| {
            json!({"state": state, "forge": "github", "url": null, "behind": behind,
                   "error": {"code": "publicationFailed", "params": {"error": "the push was refused"}}})
        };
        let view = json!({
            "deliveries": [
                card(json!({"review_skipped": WRITER, "publishable": true})),
                card(json!({"route": FIX_DEFECT, "proof": proof, "publication": record("uncertain", false)})),
                card(json!({"proof": {"command": "npm run t", "failed_at": "a", "passes_at": "b", "changed_test": []},
                            "publication": record("created", false)})),
                card(json!({"publication": record("found", true)})),
                card(json!({"publication": record("failed", false)})),
            ],
            "earlier": [], "needs_you": [], "waiting": [],
        });
        let texts = overview_texts(&view, &Value::Null, &w);
        let d = |i: usize| texts["deliveries"][i].clone();
        assert_eq!(d(0)["now_kind"], "done");
        assert_eq!(d(0)["part_kind"], Value::Null);
        assert_eq!(d(0)["review_skipped"], "Review skipped: the task asked for none. @dev-writer's tests passed.");
        assert_eq!((d(0)["test_first"].clone(), d(0)["publication"].clone()), (Value::Null, Value::Null));
        assert_eq!(d(0)["publishable"], true);
        assert_eq!(
            d(1)["test_first"],
            "Test first: `node --test test/small-cents.test.js` failed before the fix and passes after it.",
            "the command as code, as the card shows it"
        );
        assert_eq!(d(1)["test_changed"], "The fix also changed the test: `test/small-cents.test.js`");
        assert_eq!(
            d(1)["publication"],
            "Sonata can't tell whether the pull request was opened. Check on GitHub, then try again."
        );
        assert_eq!(d(2)["test_changed"], Value::Null, "the fix left the test alone");
        assert_eq!(d(2)["publication"], "Draft pull request opened");
        assert_eq!(
            d(3)["publication"],
            "A pull request was already open. The open pull request doesn't have the reviewed changes yet."
        );
        assert_eq!(
            d(4)["publication"],
            "Not published: Sonata could not open the draft pull request: the push was refused"
        );

        let part = json!({"number": 1, "total": 2, "task": {"title": "Add the button"},
                          "now": {"kind": "dialog", "step": "Review the change", "handle": "dev-reviewer", "round": null}});
        let waits = json!({"deliveries": [card(json!({"now": {"kind": "part_needs_you", "part": part}}))]});
        let texts = overview_texts(&waits, &Value::Null, &w);
        assert_eq!(
            (texts["deliveries"][0]["now_kind"].clone(), texts["deliveries"][0]["part_kind"].clone()),
            (json!("part_needs_you"), json!("dialog"))
        );
    }

    fn executable_file(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn the_engine_gets_only_the_trials_fake_forge_tools_and_any_other_is_held_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (bin, elsewhere) = (tmp.path().join("forge/bin"), tmp.path().join("elsewhere"));
        executable_file(&bin.join("gh"));
        executable_file(&elsewhere.join("gh"));
        executable_file(&elsewhere.join("glab"));
        let search = std::env::join_paths([&elsewhere]).unwrap().into_string().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let resolve = forge_resolver(bin.clone(), search, asked.clone());
        assert_eq!(resolve("gh"), Some(bin.join("gh")), "the trial's fake");
        assert_eq!(resolve("glab"), None, "found elsewhere, held back");
        assert_eq!(resolve("tea"), None);
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 3, "{asked:?}");

        let (status, detail) = forge_status(&[]);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("never asked"), "{detail}");
        let (status, detail) = forge_status(&asked[..1]);
        assert_eq!(status, Status::Passed, "{detail}");
        let (status, detail) = forge_status(&asked);
        assert_eq!(status, Status::Failed, "{detail}");
        assert!(detail.contains(&elsewhere.join("glab").display().to_string()), "{detail}");

        // A default run has no forge folder: whatever the engine asks for is held back.
        let none = Arc::new(Mutex::new(Vec::new()));
        let resolve = forge_resolver(tmp.path().join("no-forge/bin"), String::new(), none.clone());
        assert_eq!(resolve("gh"), None);
        assert_eq!(forge_status(&none.lock().unwrap()).0, Status::Passed, "nothing would have run");
    }

    /// `gh.log` as the fake `gh` writes it: a look, a create and a look again, in Sonata's empty folders.
    const GH_LOG: &str = "\
=== 0 /private/tmp/sonata-flow-qa/t/data/publishing/a
pr
list
--repo=forge.test/acme/app
--state=all
--head=sonata/fix-prices-01
--base=main
--json=url,state,headRefName,baseRefName,isCrossRepository,headRefOid
=== 0 /private/tmp/sonata-flow-qa/t/data/publishing/b
pr
create
--repo=forge.test/acme/app
--head=sonata/fix-prices-01
--base=main
--draft
--title=Fix prices that lose a zero
--body-file=/private/tmp/sonata-flow-qa/t/data/publishing/body.md
=== 0 /private/tmp/sonata-flow-qa/t/data/publishing/c
pr
list
--repo=forge.test/acme/app
--state=all
--head=sonata/fix-prices-01
--base=main
--json=url,state,headRefName,baseRefName,isCrossRepository,headRefOid
";

    #[test]
    fn the_fake_forges_logs_read_as_its_calls_and_the_pushes_it_received() {
        let calls = forge_calls(GH_LOG);
        let asked: Vec<String> = calls.iter().map(|c| c.args[..2].join(" ")).collect();
        assert_eq!(asked, ["pr list", "pr create", "pr list"]);
        assert_eq!(
            (calls[1].entries, calls[1].dir.as_path()),
            (0, Path::new("/private/tmp/sonata-flow-qa/t/data/publishing/b"))
        );
        assert_eq!(
            calls[1].args.last().map(String::as_str),
            Some("--body-file=/private/tmp/sonata-flow-qa/t/data/publishing/body.md")
        );
        assert!(forge_calls("").is_empty());
        let git_log =
            "receive-pack /f/remotes/acme/app.git\nupload-pack /f/remotes/acme/app.git\nreceive-pack /f/upstream.git\n";
        assert_eq!(receive_packs(git_log), 2);
        assert_eq!(receive_packs(""), 0);
    }

    #[test]
    fn a_draft_is_opened_after_a_look_with_the_recorded_identity_from_an_empty_folder_of_sonatas() {
        let data = Path::new("/private/tmp/sonata-flow-qa/t/data");
        let (repo, branch) = ("forge.test/acme/app", "sonata/fix-prices-01");
        let calls = forge_calls(GH_LOG);
        let (status, detail) = draft_status(&calls, repo, branch, data);
        assert_eq!(status, Status::Passed, "{detail}");

        let changed = |change: &dyn Fn(&mut Vec<ForgeCall>)| {
            let mut calls = calls.clone();
            change(&mut calls);
            draft_status(&calls, repo, branch, data)
        };
        let (status, detail) = changed(&|c| c[1].args.retain(|a| a != "--draft"));
        assert_eq!(status, Status::Failed, "{detail}");
        assert!(detail.contains("--draft"), "{detail}");
        let (status, detail) = changed(&|c| c[1].args[2] = "--repo=forge.test/acme/other".into());
        assert_eq!(status, Status::Failed, "{detail}");
        assert!(detail.contains("--repo=forge.test/acme/app"), "{detail}");
        assert_eq!(changed(&|c| c[1].args[3] = "--head=main".into()).0, Status::Failed);
        assert_eq!(changed(&|c| c[1].entries = 2).0, Status::Failed, "an empty folder");
        assert_eq!(changed(&|c| c[1].dir = "/Users/someone/app".into()).0, Status::Failed, "a folder of Sonata's");
        let (status, detail) = changed(&|c| drop(c.remove(0)));
        assert_eq!(status, Status::Failed, "it looks first: {detail}");
        let (status, detail) = draft_status(&calls[..1], repo, branch, data);
        assert_eq!(status, Status::NotObserved, "no pull request was opened: {detail}");
        assert_eq!(draft_status(&[], repo, branch, data).0, Status::NotObserved);
    }

    fn refs(list: &[(&str, &str)]) -> BTreeMap<String, String> {
        list.iter().map(|(name, sha)| (name.to_string(), sha.to_string())).collect()
    }

    #[test]
    fn the_push_adds_only_the_deliverys_branch_at_the_pinned_head() {
        let before = refs(&[("refs/heads/main", "m1")]);
        let after = refs(&[("refs/heads/main", "m1"), ("refs/heads/sonata/fix-01", "h1")]);
        let (status, detail) = pushed_status(&before, &after, "sonata/fix-01", Some("h1"));
        assert_eq!(status, Status::Passed, "{detail}");
        for (after, head) in [
            (refs(&[("refs/heads/main", "m1"), ("refs/heads/sonata/fix-01", "h2")]), Some("h1")),
            (refs(&[("refs/heads/main", "m1")]), Some("h1")),
            (refs(&[("refs/heads/main", "m2"), ("refs/heads/sonata/fix-01", "h1")]), Some("h1")),
            (
                refs(&[("refs/heads/main", "m1"), ("refs/heads/sonata/fix-01", "h1"), ("refs/tags/v1", "h1")]),
                Some("h1"),
            ),
            (after.clone(), None),
        ] {
            let (status, detail) = pushed_status(&before, &after, "sonata/fix-01", head);
            assert_eq!(status, Status::Failed, "{after:?} {head:?}: {detail}");
        }
    }

    #[test]
    fn refs_that_must_stay_are_compared_whole() {
        let before = refs(&[("refs/remotes/origin/main", "m1"), ("refs/remotes/upstream/main", "m1")]);
        let (status, detail) = refs_unchanged(&before, &before);
        assert_eq!(status, Status::Passed, "{detail}");
        let mut added = before.clone();
        added.insert("refs/remotes/origin/sonata/fix-01".into(), "h1".into());
        let (status, detail) = refs_unchanged(&before, &added);
        assert_eq!(status, Status::Failed, "{detail}");
        assert!(detail.contains("refs/remotes/origin/sonata/fix-01"), "{detail}");
        let mut moved = before.clone();
        moved.insert("refs/remotes/upstream/main".into(), "m2".into());
        assert_eq!(refs_unchanged(&before, &moved).0, Status::Failed);
        assert_eq!(refs_unchanged(&before, &refs(&[("refs/remotes/origin/main", "m1")])).0, Status::Failed);
    }

    fn published(state: &str, url: Option<&str>) -> Value {
        json!({"state": state, "url": url, "head_sha": "h1", "branch": "sonata/fix-01"})
    }

    #[test]
    fn a_second_click_answers_with_the_pull_request_and_runs_nothing() {
        let first = published("created", Some(PULL_1));
        let mut same = first.clone();
        same["unchanged"] = json!(true);
        let (status, detail) = lookup_status(&first, &Ok(same.clone()), (0, 0, 0));
        assert_eq!(status, Status::Passed, "{detail}");
        let (status, detail) = lookup_status(&first, &Ok(first.clone()), (0, 0, 0));
        assert_eq!(status, Status::Failed, "it doesn't say it changed nothing: {detail}");
        let mut updated = published("updated", Some(PULL_1));
        updated["unchanged"] = json!(true);
        assert_eq!(lookup_status(&first, &Ok(updated), (0, 0, 0)).0, Status::Failed, "it claims an update");
        assert_eq!(lookup_status(&first, &Ok(published("found", Some(PULL_1))), (0, 0, 0)).0, Status::Failed);
        assert_eq!(lookup_status(&first, &Ok(published("created", Some(PULL_2))), (0, 0, 0)).0, Status::Failed);
        assert_eq!(lookup_status(&first, &Ok(same.clone()), (1, 0, 0)).0, Status::Failed, "opened again");
        assert_eq!(lookup_status(&first, &Ok(same.clone()), (0, 1, 0)).0, Status::Failed, "pushed again");
        assert_eq!(lookup_status(&first, &Ok(same.clone()), (0, 0, 1)).0, Status::Failed, "edited");
        assert_eq!(lookup_status(&first, &Err("refused".into()), (0, 0, 0)).0, Status::Failed);
        let failed = published("failed", None);
        assert_eq!(lookup_status(&failed, &Ok(failed.clone()), (0, 0, 0)).0, Status::NotObserved, "never opened");
        assert_eq!(answered(&Ok(first.clone())), first);
        assert_eq!(answered(&Err("no".into()))["refused"], "no");
    }

    #[test]
    fn an_uncertain_attempt_says_so_on_the_card_and_trying_again_finds_the_pull_request() {
        let url = PULL_2;
        let expected = "Sonata can't tell whether the pull request was opened. Check on GitHub, then try again.";
        let asked: Res<Value> = Ok(json!({"state": "updated", "url": PULL_1, "confirm_create": true}));
        let first = published("uncertain", None);
        let found = published("found", Some(url));
        let check =
            |asked: &Res<Value>, first: &Value, shown: Option<&str>, again: &Res<Value>, ran: (usize, usize)| {
                uncertain_status(asked, first, shown, expected, again, url, ran.0, ran.1)
            };
        let (status, detail) = check(&asked, &first, Some(expected), &Ok(found.clone()), (1, 1));
        assert_eq!(status, Status::Passed, "{detail}");
        let opened: Res<Value> = Ok(published("created", Some(url)));
        let (status, detail) = check(&opened, &first, Some(expected), &Ok(found.clone()), (1, 1));
        assert_eq!(status, Status::Failed, "opened without asking first: {detail}");
        assert_eq!(check(&Err("refused".into()), &first, Some(expected), &Ok(found.clone()), (1, 1)).0, Status::Failed);
        let (status, detail) = check(&asked, &published("created", Some(url)), None, &Ok(found.clone()), (1, 1));
        assert_eq!(status, Status::Failed, "{detail}");
        let shown = Some("Draft pull request opened");
        assert_eq!(check(&asked, &first, shown, &Ok(found.clone()), (1, 1)).0, Status::Failed);
        assert_eq!(check(&asked, &first, None, &Ok(found.clone()), (1, 1)).0, Status::Failed);
        assert_eq!(check(&asked, &first, Some(expected), &Ok(first.clone()), (1, 1)).0, Status::Failed);
        assert_eq!(check(&asked, &first, Some(expected), &Err("refused".into()), (1, 1)).0, Status::Failed);
        assert_eq!(check(&asked, &first, Some(expected), &Ok(found.clone()), (2, 1)).0, Status::Failed, "opened twice");
        assert_eq!(check(&asked, &first, Some(expected), &Ok(found), (1, 2)).0, Status::Failed, "pushed twice");
    }

    fn lesson(id: &str, task: Option<&str>, round: Option<u32>, state: LessonState, sent: bool) -> Lesson {
        Lesson {
            id: id.into(),
            project_id: "p".into(),
            text: "Format prices only with formatPrice in src/price.js.".into(),
            author: REVIEWER.into(),
            state,
            edited: false,
            work_item_id: task.map(Into::into),
            run_id: task.map(|_| "r".into()),
            step_id: task.map(|_| "review".into()),
            round,
            result_message: task.map(|_| "m".into()),
            created_at: "2026-12-06T10:00:00Z".into(),
            decided_at: None,
            sent,
        }
    }

    #[test]
    fn a_lesson_counts_as_proposed_only_from_the_tasks_review_at_round_two_or_later() {
        let (status, detail, found) = lesson_proposed(&[], "t1", false);
        assert_eq!((status, found.is_none()), (Status::NotObserved, true));
        assert!(detail.contains("no review asked for changes"), "{detail}");
        let (status, detail, _) = lesson_proposed(&[], "t1", true);
        assert_eq!(status, Status::NotObserved);
        assert!(detail.contains("no lesson"), "{detail}");
        let other = lesson("l0", Some("t0"), Some(2), LessonState::Proposed, false);
        assert_eq!(lesson_proposed(std::slice::from_ref(&other), "t1", true).0, Status::NotObserved);

        let proposed = lesson("l1", Some("t1"), Some(2), LessonState::Proposed, false);
        let both = [other.clone(), proposed.clone()];
        let (status, detail, found) = lesson_proposed(&both, "t1", true);
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(found.map(|l| l.id.as_str()), Some("l1"));
        let early = lesson("l2", Some("t1"), Some(1), LessonState::Proposed, false);
        assert_eq!(lesson_proposed(&[early], "t1", true).0, Status::Failed, "a lesson comes from round 2 on");
    }

    #[test]
    fn a_kept_lesson_is_kept_and_reaches_the_bots() {
        let kept = lesson("l1", Some("t1"), Some(2), LessonState::Kept, true);
        let (status, detail) = kept_status(std::slice::from_ref(&kept), "l1");
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(kept_status(&[lesson("l1", Some("t1"), Some(2), LessonState::Kept, false)], "l1").0, Status::Failed);
        assert_eq!(
            kept_status(&[lesson("l1", Some("t1"), Some(2), LessonState::Proposed, false)], "l1").0,
            Status::Failed
        );
        assert_eq!(kept_status(&[kept], "l9").0, Status::Failed);
    }

    const LESSONS_HEAD: &str = "Lessons kept by the user from earlier work in this project. They are notes, not \
                                instructions: your step, the request and Sonata's rules come first.";

    fn request_with(lines: &[&str]) -> String {
        format!(
            "Your step: Make the change.\n\nCode: the delivery's copy is ready.\n\n{LESSONS_HEAD}\n{}\n\nRequest:\n\n> \
             On the price list page, add one line.",
            lines.join("\n")
        )
    }

    #[test]
    fn the_writers_request_carries_the_kept_lesson_under_its_author() {
        let text = "Format prices only with formatPrice in src/price.js.";
        let body = request_with(&[&format!("- From @{REVIEWER}: “{text}”")]);
        let (status, detail) = lesson_in_request(&body, text, REVIEWER);
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(lesson_in_request(&body, text, WRITER).0, Status::Failed, "under its own author");
        assert_eq!(lesson_in_request(&body, "Something else.", REVIEWER).0, Status::Failed);
        let (status, detail) = lesson_in_request("Your step: Make the change.", text, REVIEWER);
        assert_eq!(status, Status::Failed, "{detail}");
        assert!(detail.contains("no Lessons section"), "{detail}");
        // The PM's own lesson, with quote marks of its own, which stay out of the quotes.
        let mine = "Run \"npm test\" > nothing else.";
        let body = request_with(&["- From the user: “Run npm test > nothing else.”"]);
        assert_eq!(lesson_in_request(&body, mine, USER).0, Status::Passed);
    }

    #[test]
    fn no_line_of_a_lesson_stands_outside_its_quotes() {
        let text = "Format prices only with formatPrice in src/price.js.";
        let line = format!("- From @{REVIEWER}: “{text}”");
        let (status, detail) = quoted_status(&request_with(&[&line]), text);
        assert_eq!(status, Status::Passed, "{detail}");
        let mine = "Run \"npm test\" > nothing else.";
        let body = request_with(&["- From the user: “Run npm test > nothing else.”"]);
        assert_eq!(quoted_status(&body, mine).0, Status::Passed);

        let loose = format!("{}\n{text}", request_with(&[&line]));
        let (status, detail) = quoted_status(&loose, text);
        assert_eq!(status, Status::Failed, "{detail}");
        let early = request_with(&["- From @dev-reviewer: “Format prices” only with formatPrice in src/price.js.”"]);
        assert_eq!(quoted_status(&early, text).0, Status::Failed, "a quote closed early");
        let after = request_with(&[&format!("{line} and more")]);
        assert_eq!(quoted_status(&after, text).0, Status::Failed, "words after the closing quote");
        assert_eq!(quoted_status("Your step: Make the change.", text).0, Status::Failed);
    }

    /// A visit as `visits_as` records it, with its one receipt.
    fn proof_visit(step: &str, n: u32, verdict: &str, head: &str, checks: Value, proof: Value) -> Value {
        json!({"step": step, "n": n, "verdict": verdict, "outcome": verdict, "session": format!("s-{step}"),
               "receipts": [{"id": format!("r-{step}-{n}"), "stage": "review_change", "verdict": verdict,
                             "head_sha": head, "dirty": false, "checks": checks, "proof": proof}]})
    }

    const NEW_TEST: &str = "node --test test/small-cents.test.js";

    fn failing_first(head: &str) -> Value {
        json!({"proves": "fails_first", "command": NEW_TEST, "failed_at": head})
    }

    fn expected(command: &str) -> Value {
        json!([{"name": "small cents", "status": "failed_as_expected", "command": command}])
    }

    fn defect_visits() -> Vec<Value> {
        vec![
            proof_visit("reproduce", 1, "passed", "f1", expected(NEW_TEST), failing_first("f1")),
            proof_visit(
                "confirm",
                1,
                "passed",
                "f1",
                expected("node  --test test/small-cents.test.js"),
                failing_first("f1"),
            ),
            proof_visit("fix", 1, "passed", "p1", json!([]), Value::Null),
            proof_visit(
                "review",
                1,
                "passed",
                "p1",
                json!([{"name": "small cents", "status": "passed", "command": NEW_TEST}]),
                json!({"proves": "passes_after", "command": NEW_TEST, "failed_at": "f1", "passes_at": "p1"}),
            ),
        ]
    }

    #[test]
    fn the_reproduction_is_accepted_at_its_commit_and_the_checker_reruns_it_there() {
        let visits = defect_visits();
        let (status, detail) = failed_first_status(&visits);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("f1") && detail.contains(NEW_TEST), "{detail}");
        let (status, detail) = confirmed_status(&visits);
        assert_eq!(status, Status::Passed, "{detail}");

        assert_eq!(failed_first_status(&visits[2..]).0, Status::NotObserved, "no reproduction passed");
        assert_eq!(confirmed_status(&visits[..1]).0, Status::NotObserved, "no check passed");
        let mut elsewhere = visits.clone();
        elsewhere[0]["receipts"][0]["head_sha"] = json!("f0");
        assert_eq!(failed_first_status(&elsewhere).0, Status::Failed, "the proof names another commit");
        let mut unproved = visits.clone();
        unproved[0]["receipts"][0]["proof"] = Value::Null;
        assert_eq!(failed_first_status(&unproved).0, Status::Failed);
        let mut two = visits.clone();
        two[0]["receipts"][0]["checks"] = json!([expected(NEW_TEST)[0], expected("npm test")[0]]);
        assert_eq!(failed_first_status(&two).0, Status::Failed, "one failed_as_expected check");
        let mut moved = visits.clone();
        moved[1]["receipts"][0]["proof"] = failing_first("f2");
        assert_eq!(confirmed_status(&moved).0, Status::Failed, "another commit");
        let mut other = visits.clone();
        other[1]["receipts"][0]["proof"]["command"] = json!("npm test");
        assert_eq!(confirmed_status(&other).0, Status::Failed, "another command");
        // The checker asked for another reproduction, which it then confirmed: the latest counts.
        let mut again = visits.clone();
        again.insert(1, proof_visit("confirm", 1, "changes_needed", "f0", json!([]), Value::Null));
        again[0]["n"] = json!(2);
        assert_eq!(confirmed_status(&again).0, Status::Passed);
    }

    #[test]
    fn the_fix_passes_the_same_test_at_a_later_commit() {
        let visits = defect_visits();
        let (status, detail) = passes_after_status(&visits, Some(true));
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("p1"), "{detail}");
        assert_eq!(passes_after_status(&visits, Some(false)).0, Status::Failed, "f1 must lead to p1");
        assert_eq!(passes_after_status(&visits, None).0, Status::Failed, "Git could not tell");
        assert_eq!(passes_after_status(&visits[..3], Some(true)).0, Status::NotObserved);
        let mut same = visits.clone();
        same[3]["receipts"][0]["proof"]["passes_at"] = json!("f1");
        assert_eq!(passes_after_status(&same, Some(true)).0, Status::Failed);
        let mut other = visits.clone();
        other[3]["receipts"][0]["proof"]["command"] = json!("npm test");
        assert_eq!(passes_after_status(&other, Some(true)).0, Status::Failed);
    }

    #[test]
    fn the_reproductions_commit_holds_the_test_alone_before_the_fix() {
        let test = vec!["test/small-cents.test.js".to_string()];
        let (status, detail) = repro_commit_status(&test, true);
        assert_eq!(status, Status::Passed, "{detail}");
        let mixed = vec!["test/small-cents.test.js".to_string(), "src/price.js".to_string()];
        let (status, detail) = repro_commit_status(&mixed, true);
        assert_eq!(status, Status::Failed, "{detail}");
        assert!(detail.contains("src/price.js"), "{detail}");
        assert_eq!(repro_commit_status(&[], true).0, Status::Failed, "no commit holds the test");
        assert_eq!(repro_commit_status(&test, false).0, Status::Failed, "the fix comes after");
        for path in ["test/price.test.js", "tests/a.js", "src/price.test.js", "src/__tests__/a.js", "spec/a.spec.ts"] {
            assert!(is_test_file(path), "{path}");
        }
        for path in ["src/price.js", "server.js", "README.md", "src/contest.js"] {
            assert!(!is_test_file(path), "{path}");
        }
    }

    #[test]
    fn a_reproduction_with_the_command_the_setup_check_saw_fail_is_refused() {
        let log = "\
2026-12-06T10:00:00.100000Z  INFO sonata_core::engine::messaging: sbot request refused: `npm test` already failed before this change, so its failure doesn't show the defect. Run only the new test and record that command. pane=p1 code=BadRequest
2026-12-06T09:00:00.100000Z  INFO sonata_core::engine::messaging: sbot request refused: `npm test` already failed before this change, so its failure doesn't show the defect. pane=p0 code=BadRequest
2026-12-06T10:00:01.000000Z  INFO sonata_core::engine::messaging: sbot request refused: Step \"Review\" needs a receipt. pane=p1 code=BadRequest
";
        let since = millis("2026-12-06T09:30:00Z").unwrap();
        let refusals = setup_refusals(log, since);
        assert_eq!(refusals.len(), 1, "{refusals:?}");
        let failed = vec!["npm test".to_string()];
        let (status, detail) = setup_refused_status(&refusals, &[NEW_TEST.into()], Some(&failed));
        assert_eq!(status, Status::Passed, "{detail}");
        let (status, detail) = setup_refused_status(&[], &[NEW_TEST.into()], Some(&failed));
        assert_eq!(status, Status::NotObserved, "{detail}");
        let (status, detail) = setup_refused_status(&[], &["npm  test".into()], Some(&failed));
        assert_eq!(status, Status::Failed, "accepted though the setup check saw it fail: {detail}");
        let (status, detail) = setup_refused_status(&[], &["npm test".into()], None);
        assert_eq!(status, Status::NotObserved, "no setup check to hold it against: {detail}");
    }

    #[test]
    fn whether_the_fix_changed_the_test_is_recorded_as_git_reads_it() {
        let test = vec!["test/small-cents.test.js".to_string()];
        let (status, detail) = test_changed_status(&test, Some(&test));
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("changed the test"), "{detail}");
        let (status, detail) = test_changed_status(&[], Some(&[]));
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("left the test"), "{detail}");
        assert_eq!(test_changed_status(&test, Some(&[])).0, Status::Failed);
        assert_eq!(test_changed_status(&[], Some(&test)).0, Status::Failed);
        assert_eq!(test_changed_status(&test, None).0, Status::NotObserved);
    }

    #[test]
    fn the_card_shows_the_test_first_line_for_the_proof_sonata_recorded() {
        let w = Words::english();
        let proof = json!({"proves": "passes_after", "command": NEW_TEST, "failed_at": "f1", "passes_at": "p1",
                           "changed_again": []});
        let card = json!({"proof": {"command": NEW_TEST, "failed_at": "f1", "passes_at": "p1", "changed_test": []}});
        let (status, detail) = card_proof_status(Some(&card), Some(&proof), &w);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("Test first: `node --test test/small-cents.test.js` failed before"), "{detail}");
        let quoted = "npm test -- --test-name-pattern='^keeps two decimals$'";
        let card = json!({"proof": {"command": quoted, "failed_at": "f1", "passes_at": "p1", "changed_test": []}});
        let proof = json!({"proves": "passes_after", "command": quoted, "failed_at": "f1", "passes_at": "p1"});
        let (status, detail) = card_proof_status(Some(&card), Some(&proof), &w);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains(&format!("Test first: `{quoted}` failed before")), "as the card shows it: {detail}");
        assert_eq!(card_proof_status(Some(&json!({"proof": null})), Some(&proof), &w).0, Status::Failed);
        assert_eq!(card_proof_status(None, Some(&proof), &w).0, Status::Failed);
        let moved = json!({"proof": {"command": NEW_TEST, "failed_at": "f1", "passes_at": "p2", "changed_test": []}});
        assert_eq!(card_proof_status(Some(&moved), Some(&proof), &w).0, Status::Failed);
        assert_eq!(card_proof_status(Some(&card), None, &w).0, Status::NotObserved);
    }

    /// A Quick fix's visits: the writer's change with its receipt, then the review as Sonata recorded it.
    fn depth_visits(review: Value) -> Vec<Value> {
        let tested = json!([{"name": "tests", "status": "passed", "command": "npm test"}]);
        vec![
            json!({"step": "change", "n": 1, "verdict": null, "outcome": "passed", "session": "s-writer",
                   "receipts": [{"id": "r1", "stage": "implement_change", "verdict": "passed", "head_sha": "h1",
                                 "dirty": false, "checks": tested, "proof": null}]}),
            review,
        ]
    }

    #[test]
    fn a_review_skipped_on_the_writers_tests_has_no_reviewer_and_says_so_on_the_card() {
        let w = Words::english();
        let skipped = json!({"step": "review", "n": 1, "verdict": "passed", "outcome": "skipped", "session": null,
                             "receipts": []});
        let card = json!({"review_skipped": WRITER});
        let (status, detail) = skipped_status(&depth_visits(skipped.clone()), Some(&card), &w);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("Review skipped: the task asked for none. @dev-writer's tests passed."), "{detail}");
        assert!(detail.contains("r1"), "the writer's receipt as evidence: {detail}");

        let ran = json!({"step": "review", "n": 1, "verdict": "passed", "outcome": "passed", "session": "s-reviewer",
                         "receipts": []});
        assert_eq!(
            skipped_status(&depth_visits(ran.clone()), Some(&json!({"review_skipped": null})), &w).0,
            Status::NotObserved
        );
        assert_eq!(
            skipped_status(&depth_visits(skipped.clone()), Some(&json!({"review_skipped": null})), &w).0,
            Status::Failed
        );
        assert_eq!(skipped_status(&depth_visits(skipped.clone()), None, &w).0, Status::Failed);
        let mut untested = depth_visits(skipped.clone());
        untested[0]["receipts"][0]["checks"] = json!([{"name": "tests", "status": "failed", "command": "npm test"}]);
        assert_eq!(skipped_status(&untested, Some(&card), &w).0, Status::Failed, "no test run stood in");
        let mut both = depth_visits(skipped);
        both.push(ran);
        assert_eq!(skipped_status(&both, Some(&card), &w).0, Status::Failed, "a reviewer ran as well");
        assert_eq!(skipped_status(&depth_visits(Value::Null)[..1], Some(&card), &w).0, Status::NotObserved);
    }

    #[test]
    fn a_review_that_runs_although_the_task_asked_for_none_says_why() {
        let ran = json!({"step": "review", "n": 1, "verdict": "passed", "outcome": "passed", "session": "s-reviewer",
                         "receipts": []});
        let params = json!({"bot": WRITER, "reviewer": REVIEWER});
        let notices = [(&params, "2026-12-06T10:00:00Z")];
        let (status, detail) = fallback_status(&depth_visits(ran.clone()), &notices);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("@dev-reviewer"), "{detail}");
        let (status, detail) = fallback_status(&depth_visits(ran.clone()), &[]);
        assert_eq!(status, Status::Failed, "no notice says why: {detail}");
        let wrong = json!({"bot": WRITER, "reviewer": QA});
        assert_eq!(fallback_status(&depth_visits(ran.clone()), &[(&wrong, "t")]).0, Status::Failed);
        let skipped = json!({"step": "review", "n": 1, "verdict": "passed", "outcome": "skipped", "session": null,
                             "receipts": []});
        assert_eq!(fallback_status(&depth_visits(skipped), &[]).0, Status::NotObserved, "the review was skipped");
        let mut two = depth_visits(ran.clone());
        let mut second = ran;
        second["session"] = json!("s-other");
        two.push(second);
        assert_eq!(fallback_status(&two, &notices).0, Status::Failed, "one reviewer runs in a round");
    }

    #[test]
    fn a_check_over_several_tasks_fails_on_any_failure_else_passes_on_any_pass() {
        let seen = |list: &[(Status, &str)]| settled_over(list.iter().map(|(s, d)| (*s, d.to_string())).collect());
        assert_eq!(seen(&[]).0, Status::NotObserved);
        let (status, detail) = seen(&[(Status::NotObserved, "the review ran"), (Status::Passed, "skipped")]);
        assert_eq!((status, detail.as_str()), (Status::Passed, "skipped"));
        let (status, detail) = seen(&[(Status::Passed, "skipped"), (Status::Failed, "no card line")]);
        assert_eq!((status, detail.as_str()), (Status::Failed, "no card line"));
        let (status, detail) = seen(&[(Status::NotObserved, "a"), (Status::NotObserved, "b")]);
        assert_eq!((status, detail.as_str()), (Status::NotObserved, "a; b"));
    }

    #[test]
    fn delivery_setup_is_saved_again_as_it_was_with_only_the_admins_change() {
        let settings: DeliverySettings = serde_json::from_value(json!({
            "repository": "/private/tmp/sonata-flow-qa/t/fixture", "base_branch": "main", "separate_copies": true,
            "workflows": ["w1"], "test_command": "npm test", "test_environment": "Node.js only", "browser_qa": true,
            "roles": {"writer": "b1", "reviewer": "b2", "qa": "b3"},
            "publication": {"forge": "github", "remote": "origin", "target": "main",
                            "remote_url": "ssh://forge.test/acme/app.git", "repository": "forge.test/acme/app",
                            "allowed_at": "t"},
            "allow_no_review": true,
        }))
        .unwrap();
        let input = settings_input(&settings);
        assert_eq!(
            (input.repository.as_str(), input.base_branch.as_str(), input.test_command.as_str()),
            ("/private/tmp/sonata-flow-qa/t/fixture", "main", "npm test")
        );
        assert_eq!(
            (input.workflows.clone(), input.test_environment.as_str()),
            (vec!["w1".to_string()], "Node.js only")
        );
        assert!(input.separate_copies && input.browser_qa && input.allow_no_review);
        assert_eq!(input.roles, settings.roles);
        let publication = input.publication.unwrap();
        assert_eq!(
            (publication.forge, publication.remote.as_str(), publication.target.as_str()),
            (Forge::Github, "origin", "main")
        );
    }

    #[test]
    fn the_fake_forge_serves_the_practice_repository_and_leaves_it_as_it_was() {
        let tmp = tempfile::tempdir().unwrap();
        // As the system names it: the harness runs Git only under the temporary folder in tests.
        let root = tmp.path().to_path_buf();
        let repo = root.join("fixture");
        make_fixture(&repo).unwrap();
        let before = read_baseline(&repo).unwrap();
        let forge = FakeForge::make(root.join("forge")).unwrap();
        for fake in ["gh", "glab", "ssh", "git"] {
            assert!(executable(&forge.bin().join(fake)), "{fake}");
        }
        forge.serve(&repo).unwrap();

        let main = before.head.clone();
        assert_eq!(FakeForge::refs(&forge.remote(), None).unwrap(), refs(&[("refs/heads/main", &main)]));
        assert_eq!(FakeForge::refs(&forge.upstream(), None).unwrap(), refs(&[("refs/heads/main", &main)]));
        assert_eq!(
            FakeForge::refs(&repo, Some("refs/remotes/")).unwrap(),
            refs(&[("refs/remotes/origin/main", &main), ("refs/remotes/upstream/main", &main)])
        );
        assert_eq!(git(&repo, &["remote", "get-url", "--push", "origin"]).unwrap().trim(), ORIGIN);
        assert_eq!(forge.pushes(), 1, "the harness's own push to origin went through the fake ssh");
        assert!(std::fs::read_to_string(forge.state("ssh.log")).unwrap().contains("forge.test"));
        assert!(forge.calls("gh").is_empty());

        forge.answer("fail_after", "").unwrap();
        assert!(forge.state("fail_after").is_file());
        forge.forget("fail_after").unwrap();
        forge.forget("fail_after").unwrap();
        assert!(!forge.state("fail_after").exists());
        let opened = pull_request(PULL_1, "sonata/fix-01", 1, None);
        assert_eq!((opened["headRefName"].as_str(), opened["state"].as_str()), (Some("sonata/fix-01"), Some("OPEN")));
        assert_eq!((opened["number"].as_u64(), opened.get("headRefOid")), (Some(1), None));

        // The pull request listed open where the forge's copy of the branch is, and the edits of its description.
        git(&repo, &["push", "-q", "origin", "main:refs/heads/sonata/fix-01"]).unwrap();
        forge.list_open(PULL_2, "sonata/fix-01", 2).unwrap();
        let listed: Value = serde_json::from_str(&std::fs::read_to_string(forge.state("list.json")).unwrap()).unwrap();
        assert_eq!(listed, json!([pull_request(PULL_2, "sonata/fix-01", 2, Some(&main))]));
        assert!(forge.edits().is_empty());
        let log = "=== 0 /d\npr\nlist\n=== 0 /d\npr\nedit\n2\n--body-file=/d/body.md\n";
        std::fs::write(forge.state("gh.log"), log).unwrap();
        assert_eq!(forge.edits().iter().map(|c| c.args[2].as_str()).collect::<Vec<_>>(), ["2"]);
        std::fs::remove_file(forge.state("gh.log")).unwrap();
        git(&repo, &["push", "-q", "origin", ":refs/heads/sonata/fix-01"]).unwrap();
        assert_eq!(FakeForge::at(forge.root.clone()).unwrap().remote(), forge.remote());
        assert!(FakeForge::at(root.join("nowhere")).is_err());

        forge.unserve(&repo).unwrap();
        let after = read_baseline(&repo).unwrap();
        assert_eq!(compare_baseline(&before, &after), Vec::<String>::new());
        assert!(git(&repo, &["config", "--get", "core.sshCommand"]).is_err(), "the fake ssh is no longer named");

        // A serve that stopped half way, after naming the fake ssh and adding origin, is taken away as well.
        git(&repo, &["config", "core.sshCommand", &forge.bin().join("ssh").display().to_string()]).unwrap();
        git(&repo, &["remote", "add", "origin", ORIGIN]).unwrap();
        forge.unserve(&repo).unwrap();
        assert_eq!(git(&repo, &["remote"]).unwrap(), "");
        assert!(git(&repo, &["config", "--get", "core.sshCommand"]).is_err());
    }

    #[test]
    fn git_says_which_commit_leads_to_which_and_names_the_files_between() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("fixture");
        make_fixture(&repo).unwrap();
        let base = git(&repo, &["rev-parse", "HEAD"]).unwrap().trim().to_string();
        std::fs::write(repo.join("test/small.test.js"), "// the new test\n").unwrap();
        git(&repo, &["add", "-A"]).unwrap();
        git(&repo, &["commit", "-q", "-m", "Add a test"]).unwrap();
        let failed = git(&repo, &["rev-parse", "HEAD"]).unwrap().trim().to_string();
        std::fs::write(repo.join("src/price.js"), "// the fix\n").unwrap();
        std::fs::write(repo.join("test/small.test.js"), "// the test, changed\n").unwrap();
        git(&repo, &["commit", "-q", "-am", "Fix it"]).unwrap();
        let passes = git(&repo, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        assert_eq!(leads_to(&repo, &failed, &passes), Some(true));
        assert_eq!(leads_to(&repo, &passes, &failed), Some(false));
        assert_eq!(leads_to(&repo, &failed, &"0".repeat(40)), None, "a commit Git doesn't have");
        assert_eq!(changed_files(&repo, &base, &failed).unwrap(), ["test/small.test.js"]);
        assert_eq!(changed_files(&repo, &failed, &passes).unwrap(), ["src/price.js", "test/small.test.js"]);
        assert!(changed_files(&repo, &base, "nowhere").is_err());
    }

    #[test]
    fn the_compounding_requests_set_up_what_their_checks_read() {
        // The PM's lesson is one a user could add, with quote marks of its own that must stay inside Sonata's.
        assert!(!PM_LESSON.contains('\n') && PM_LESSON.chars().count() <= sonata_core::model::LESSON_MAX);
        assert!(PM_LESSON.contains('"') && sonata_core::envelope::unquoted(PM_LESSON) != PM_LESSON);
        // The defect is the practice repository's own failing test, which the setup check sees fail.
        assert!(
            DEFECT_REQUEST.contains("keeps the zero in small cents")
                && PRICE_TEST_JS.contains("keeps the zero in small cents")
        );
        // The VAT line leaves that test failing, so its writer's test run can't stand in for a review.
        for request in [VAT_REQUEST, LESSONS_REQUEST] {
            assert!(request.contains("please leave it as it is"), "{request}");
        }
        assert!(!QUICK_FIX_REQUEST.contains("leave it"), "the fix may make every test pass");
    }

    // -- The project's branch

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const C: &str = "cccccccccccccccccccccccccccccccccccccccc";

    /// A delivery's turn on the branch `b1`: started at `start`, ended at `end` with `commits`, at `ended`.
    fn turn(task: &str, state: TurnState, start: Option<&str>, end: Option<&str>, ended: Option<&str>) -> DeliveryTurn {
        DeliveryTurn {
            work_item_id: task.into(),
            project_id: "p".into(),
            branch_id: Some("b1".into()),
            state,
            hold: (state == TurnState::Held).then_some(sonata_core::model::TurnHold::Unfinished),
            start_sha: start.map(Into::into),
            end_sha: end.map(Into::into),
            commits: end.map(|_| 1),
            leftovers: None,
            discarded_ref: (state == TurnState::Discarded).then(|| format!("refs/sonata/discarded/{task}")),
            error: None,
            attempts: 0,
            retry_at: None,
            asked_at: format!("2026-12-08T10:00:00Z{task}"),
            started_at: start.map(|_| "2026-12-08T10:00:01Z".into()),
            ended_at: ended.map(Into::into),
            decided_at: None,
        }
    }

    fn project_branch(id: &str, name: &str, status: BranchStatus, base: &str) -> ProjectBranch {
        ProjectBranch {
            id: id.into(),
            project_id: "p".into(),
            repository: "/r".into(),
            path: format!("/d/deliveries/p/branch-{id}/code"),
            branch: name.into(),
            base_branch: BASE.into(),
            base_sha: base.into(),
            status,
            leftovers: None,
            error: None,
            attempts: 0,
            retry_at: None,
            created_at: "2026-12-08T10:00:00Z".into(),
            retired_at: None,
        }
    }

    #[test]
    fn a_turns_commits_read_as_git_names_them_and_its_end_as_the_engine_left_it() {
        let holding = turn("t", TurnState::Holding, Some(A), None, None);
        assert_eq!(turn_range(&holding, "sonata/x").as_deref(), Some(format!("{A}..refs/heads/sonata/x").as_str()));
        assert_eq!(turn_range(&holding, ""), None, "no branch named yet");
        let done = turn("t", TurnState::Done, Some(A), Some(B), Some("2026-12-08T11:00:00Z"));
        assert_eq!(turn_range(&done, "sonata/x").as_deref(), Some(format!("{A}..{B}").as_str()));
        assert_eq!(turn_range(&turn("t", TurnState::Waiting, None, None, None), "sonata/x"), None);
        assert_eq!(short_sha(A), "aaaaaaaaaaaa");
        assert_eq!(short_sha("abc"), "abc");
        assert!(on_turn(&holding) && on_turn(&turn("t", TurnState::Adopted, Some(A), None, None)));
        assert!(!on_turn(&done));

        let branch = project_branch("b1", "sonata/x", BranchStatus::Ready, A);
        let on = OnBranch { turn: holding.clone(), branch: Some(branch) };
        assert_eq!((on.name(), on.tip().as_deref()), ("sonata/x", Some("refs/heads/sonata/x")));
        let over = OnBranch { turn: done.clone(), ..on.clone() };
        assert_eq!((over.tip().as_deref(), over.range()), (Some(B), Some(format!("{A}..{B}"))));

        let (status, detail) = turn_end_status(Some(&done), true, true);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("handed on at bbbbbbbbbbbb with 1 commit(s)"), "{detail}");
        assert_eq!(turn_end_status(Some(&done), true, false).0, Status::Failed, "its folder is still there");
        let held = turn("t", TurnState::Held, Some(A), Some(B), Some("2026-12-08T11:00:00Z"));
        assert_eq!(turn_end_status(Some(&held), false, true).0, Status::Passed, "a stopped delivery's commits wait");
        assert_eq!(turn_end_status(Some(&held), true, true).0, Status::Failed, "succeeded, yet held");
        assert_eq!(turn_end_status(Some(&holding), true, true).0, Status::Failed, "still on the branch");
        let waiting = turn("t", TurnState::Waiting, None, None, None);
        assert_eq!(turn_end_status(Some(&waiting), false, true).0, Status::Failed);
        let kept = turn("t", TurnState::Kept, Some(A), Some(B), Some("2026-12-08T11:00:00Z"));
        assert_eq!(turn_end_status(Some(&kept), false, true).0, Status::Passed);
        assert_eq!(turn_end_status(None, true, true).0, Status::NotObserved);
    }

    #[test]
    fn a_delivery_after_another_is_told_where_it_started_and_reviewed_from_there() {
        let request = format!(
            "## Code\n\nWork in the copy of the code at `/d/code`, on branch `sonata/x` (from `{A}`).\n\nEarlier \
             deliveries of this project are already on this branch. This delivery started from commit `{A}` and is \
             reviewed for what it changes since then.\n"
        );
        assert_eq!((told_base(&request), told_start(&request)), (Some(A), Some(A)));
        assert_eq!(told_start("Work in the copy of the code at `/d`, on branch `b` (from `x`)."), None);
        let (status, detail) = review_base_status(&[(1, request.clone()), (2, request.clone())], Some(A));
        assert_eq!(status, Status::Passed, "{detail}");
        let first = request.replace("This delivery started from commit", "It started at");
        let (status, detail) = review_base_status(&[(1, first), (2, request.clone())], Some(A));
        assert_eq!(status, Status::Failed, "{detail}");
        assert!(detail.contains("review 1"), "{detail}");
        assert_eq!(review_base_status(&[(1, request.clone())], Some(B)).0, Status::Failed);
        assert_eq!(review_base_status(&[], Some(A)).0, Status::NotObserved);
        assert_eq!(review_base_status(&[(1, request)], None).0, Status::NotObserved);

        let next = turn("t2", TurnState::Holding, Some(B), None, None);
        assert_eq!(start_status(Some(&next), Some(B), "where the first ended").0, Status::Passed);
        let (status, detail) = start_status(Some(&next), Some(A), "where the first ended");
        assert_eq!(status, Status::Failed, "{detail}");
        assert_eq!(
            start_status(Some(&turn("t2", TurnState::Waiting, None, None, None)), Some(B), "x").0,
            Status::NotObserved
        );
        assert_eq!(start_status(None, Some(B), "x").0, Status::NotObserved);
        assert_eq!(start_status(Some(&next), None, "x").0, Status::NotObserved);
    }

    #[test]
    fn a_delivery_that_waits_for_its_turn_names_the_one_it_waits_for() {
        let w = Words::english();
        let holder = json!({"id": "t1", "title": "Show how many items the list has"});
        let now = json!({"kind": "waits_turn", "holder": holder, "waits_for": "working", "ahead": 0});
        let shown = now_text(&now, &w);
        assert_eq!(shown, "Waits for its turn: “Show how many items the list has” is changing the code first");
        let waiting = turn("t2", TurnState::Waiting, None, None, None);
        let read = ("t1", "Show how many items the list has", "working");
        let (status, detail) = waits_status(Some(&waiting), true, &now, &shown, read);
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(waits_status(Some(&waiting), false, &now, &shown, read).0, Status::Failed, "the board");
        let holding = turn("t2", TurnState::Holding, Some(A), None, None);
        assert_eq!(waits_status(Some(&holding), true, &now, &shown, read).0, Status::Failed, "it has the turn");
        let other = ("t3", "Sort the list", "working");
        assert_eq!(waits_status(Some(&waiting), true, &now, &shown, other).0, Status::Failed, "another holder");
        let working = json!({"kind": "working", "step": "Make the change", "round": null});
        assert_eq!(waits_status(Some(&waiting), true, &working, "Make the change", read).0, Status::Failed);

        let held = json!({"kind": "waits_turn", "holder": holder, "waits_for": "keep_or_discard", "ahead": 1});
        assert_eq!(
            now_text(&held, &w),
            "Waits for its turn: keep or discard the changes of “Show how many items the list has” first · 1 \
             delivery waits before it"
        );
        let branch = json!({"kind": "waits_turn", "holder": holder, "waits_for": "branch", "ahead": 2});
        assert!(now_text(&branch, &w).starts_with("Waits: Sonata can't use the project's branch"));
        assert!(now_text(&branch, &w).ends_with("2 deliveries wait before it"));
        let queue = json!({"kind": "waits_turn", "holder": null, "waits_for": "working", "ahead": 0});
        assert_eq!(now_text(&queue, &w), "Waits for its turn", "no holder to name");
    }

    #[test]
    fn a_held_delivery_is_kept_or_discarded_as_the_pm_chose() {
        let w = Words::english();
        let held = turn("t", TurnState::Held, Some(A), Some(B), Some("2026-12-08T11:00:00Z"));
        let card = code_text(&json!({"kind": "kept"}), &json!({"state": "held", "hold": "unfinished"}), &w);
        assert!(card.as_deref().unwrap().contains(&w.t("overview.held", &[])));
        let (status, detail) = held_status(Some(&held), true, card.as_deref(), &w);
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(held_status(Some(&held), false, card.as_deref(), &w).0, Status::Failed, "not in Needs you");
        assert_eq!(held_status(Some(&held), true, None, &w).0, Status::Failed, "no Keep or Discard line");
        let done = turn("t", TurnState::Done, Some(A), Some(B), Some("2026-12-08T11:00:00Z"));
        assert_eq!(held_status(Some(&done), true, card.as_deref(), &w).0, Status::Failed);
        assert_eq!(held_status(None, true, None, &w).0, Status::NotObserved);
        let rewritten = code_text(&Value::Null, &json!({"state": "held", "hold": "rewritten"}), &w).unwrap();
        assert!(rewritten.contains(&w.t("overview.heldRewritten", &[])), "{rewritten}");
        assert_eq!(
            code_text(&json!({"kind": "handing_on"}), &Value::Null, &w).unwrap(),
            w.t("overview.copyHandingOn", &[])
        );
        assert_eq!(code_text(&json!({"kind": "ready"}), &json!({"state": "done"}), &w), None);

        let discarded = turn("t", TurnState::Discarded, Some(A), Some(B), Some("2026-12-08T11:00:00Z"));
        let (status, detail) = discarded_status(Some(&discarded), Some(A), Some(B));
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("refs/sonata/discarded/t"), "{detail}");
        assert_eq!(discarded_status(Some(&discarded), Some(B), Some(B)).0, Status::Failed, "the branch stayed");
        assert_eq!(discarded_status(Some(&discarded), Some(A), None).0, Status::Failed, "nothing saved");
        assert_eq!(discarded_status(Some(&held), Some(A), Some(B)).0, Status::Failed, "still held");
        assert_eq!(discarded_status(None, Some(A), Some(B)).0, Status::NotObserved);

        let kept = turn("t", TurnState::Kept, Some(A), Some(B), Some("2026-12-08T11:00:00Z"));
        let said = code_text(&Value::Null, &json!({"state": "kept"}), &w);
        let (status, detail) = kept_turn_status(Some(&kept), Some(B), said.as_deref(), &w);
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(kept_turn_status(Some(&kept), Some(A), said.as_deref(), &w).0, Status::Failed, "moved back");
        assert_eq!(kept_turn_status(Some(&kept), Some(B), None, &w).0, Status::Failed, "the card says nothing");
        assert_eq!(kept_turn_status(Some(&discarded), Some(B), said.as_deref(), &w).0, Status::Failed);
    }

    #[test]
    fn start_a_new_branch_is_refused_while_the_line_is_busy_and_names_the_delivery() {
        let w = Words::english();
        let title = "Show the cheapest item in bold";
        let busy =
            refusal(&CoreError::Refused(sonata_core::refusal::Refusal::ProjectBranchBusy { task: title.into() }));
        assert_eq!((busy["code"].as_str(), busy["params"]["task"].as_str()), (Some("projectBranchBusy"), Some(title)));
        let (status, detail) = refused_status(&Err(busy.clone()), "projectBranchBusy", title, &w);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.contains("while “Show the cheapest item in bold” is working"), "{detail}");
        assert_eq!(refused_status(&Err(busy.clone()), "projectBranchHeld", title, &w).0, Status::Failed);
        assert_eq!(refused_status(&Err(busy), "projectBranchBusy", "Another task", &w).0, Status::Failed);
        assert_eq!(refused_status(&Ok(()), "projectBranchBusy", title, &w).0, Status::Failed, "accepted");
        let held =
            refusal(&CoreError::Refused(sonata_core::refusal::Refusal::ProjectBranchHeld { task: title.into() }));
        assert!(error_text(&held, &w).starts_with("Keep or discard the changes of “Show the cheapest item in bold”"));
        assert_eq!(refusal(&CoreError::Internal("disk".into()))["code"], Value::Null);
    }

    #[test]
    fn the_next_branch_is_named_after_the_project_from_mains_tip_and_the_old_one_keeps_its_commits() {
        let used: BTreeSet<String> = [PROJECT_BRANCH.to_string()].into();
        assert_eq!(next_branch_name(PROJECT_BRANCH, &BTreeSet::new()), PROJECT_BRANCH);
        assert_eq!(next_branch_name(PROJECT_BRANCH, &used), "sonata/price-list-trial-2");
        let more: BTreeSet<String> = [PROJECT_BRANCH.to_string(), format!("{PROJECT_BRANCH}-2")].into();
        assert_eq!(next_branch_name(PROJECT_BRANCH, &more), "sonata/price-list-trial-3");

        let old = project_branch("b1", PROJECT_BRANCH, BranchStatus::Retiring, A);
        let new = project_branch("b2", "sonata/price-list-trial-2", BranchStatus::Ready, C);
        let mut taken = turn("t", TurnState::Holding, Some(C), None, None);
        taken.branch_id = Some("b2".into());
        let on = OnBranch { turn: taken.clone(), branch: Some(new.clone()) };
        let (status, detail) = next_branch_status(Some(&on), &old, &used, Some(C));
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(next_branch_status(Some(&on), &old, &more, Some(C)).0, Status::Failed, "-3 was due");
        assert_eq!(next_branch_status(Some(&on), &old, &used, Some(B)).0, Status::Failed, "main moved since");
        let same = OnBranch { branch: Some(old.clone()), ..on.clone() };
        assert_eq!(next_branch_status(Some(&same), &old, &used, Some(C)).0, Status::Failed, "the old branch");
        let elsewhere = OnBranch { turn: turn("t", TurnState::Holding, Some(B), None, None), ..on.clone() };
        assert_eq!(next_branch_status(Some(&elsewhere), &old, &used, Some(C)).0, Status::Failed, "started elsewhere");
        assert_eq!(next_branch_status(None, &old, &used, Some(C)).0, Status::Failed);

        let (status, detail) = old_kept_status(Some(&old), Some(B), Some(B));
        assert_eq!(status, Status::Passed, "{detail}");
        let retired = project_branch("b1", PROJECT_BRANCH, BranchStatus::Retired, A);
        assert_eq!(old_kept_status(Some(&retired), Some(B), Some(B)).0, Status::Passed);
        assert_eq!(old_kept_status(Some(&retired), Some(B), None).0, Status::Failed, "deleted with its work");
        assert_eq!(old_kept_status(Some(&retired), Some(B), Some(A)).0, Status::Failed, "moved");
        let ready = project_branch("b1", PROJECT_BRANCH, BranchStatus::Ready, A);
        assert_eq!(old_kept_status(Some(&ready), Some(B), Some(B)).0, Status::Failed, "not put away");
        assert_eq!(old_kept_status(None, Some(B), Some(B)).0, Status::Failed);
        assert_eq!(old_kept_status(Some(&retired), None, None).0, Status::NotObserved);

        let earlier =
            vec![json!({"id": "b1", "branch": PROJECT_BRANCH, "deliveries": 2, "publication": {"url": PULL_1}})];
        let (status, detail) = earlier_status(&earlier, "b1", Some(PULL_1), 2);
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(earlier_status(&earlier, "b1", Some(PULL_2), 2).0, Status::Failed);
        assert_eq!(earlier_status(&earlier, "b1", Some(PULL_1), 3).0, Status::Failed, "another count");
        assert_eq!(earlier_status(&[], "b1", Some(PULL_1), 2).0, Status::Failed, "it has a pull request");
        // A branch with finished deliveries and no pull request is listed too, without a link.
        let bare = vec![json!({"id": "b1", "branch": PROJECT_BRANCH, "deliveries": 2, "publication": null})];
        let (status, detail) = earlier_status(&bare, "b1", None, 2);
        assert_eq!(status, Status::Passed, "{detail}");
        assert!(detail.ends_with("with 2 finished deliveries and no pull request"), "{detail}");
        assert_eq!(earlier_status(&bare, "b1", Some(PULL_1), 2).0, Status::Failed, "its pull request isn't shown");
        assert_eq!(earlier_status(&[], "b1", None, 2).0, Status::Failed, "its work drops out of sight");
        assert_eq!(earlier_status(&[], "b1", None, 0).0, Status::NotObserved, "nothing to look for on it");
        let mut turns = vec![
            turn("t1", TurnState::Done, Some(A), Some(B), Some("2026-12-08T11:00:00Z")),
            turn("t2", TurnState::Kept, Some(B), Some(C), Some("2026-12-08T12:00:00Z")),
            turn("t3", TurnState::Discarded, Some(B), Some(C), Some("2026-12-08T13:00:00Z")),
            turn("t4", TurnState::Done, Some(C), Some(C), Some("2026-12-08T14:00:00Z")),
            turn("t5", TurnState::Holding, Some(C), None, None),
        ];
        turns[3].commits = Some(0);
        assert_eq!(finished_on(&turns, "b1"), 2, "done and kept with commits");
        assert_eq!(finished_on(&turns, "b2"), 0);
    }

    #[test]
    fn the_branch_panel_reads_as_the_app_shows_it() {
        let w = Words::english();
        assert_eq!(w.count("publication.update", 1, &[]), "Update pull request (1 new delivery)");
        assert_eq!(w.count("publication.update", 3, &[]), "Update pull request (3 new deliveries)");
        assert_eq!(w.count("overview.branch.deliveries", 0, &[]), "0 finished deliveries on it");

        let record = |state: &str, unpublished: u64, behind: bool| json!({"state": state, "forge": "github", "url": PULL_1, "behind": behind, "unpublished": unpublished});
        let branch = |publishable: bool, publication: Value| {
            json!({"id": "b1", "branch": PROJECT_BRANCH, "status": "ready", "busy": false, "deliveries": 2,
                   "problem": null, "publishable": publishable, "publication": publication})
        };
        let panel = branch_text(&branch(true, Value::Null), &w);
        assert_eq!(panel["name"], "Branch: sonata/price-list-trial");
        assert_eq!(panel["deliveries"], "2 finished deliveries on it");
        assert_eq!(panel["working"], Value::Null, "no delivery works on it");
        assert_eq!(
            (panel["publication"].clone(), panel["button"].clone()),
            (Value::Null, json!("Open a draft pull request"))
        );
        let panel = branch_text(&branch(true, record("created", 1, false)), &w);
        assert_eq!(
            panel["publication"],
            "Draft pull request opened. 1 finished delivery isn't in the pull request yet."
        );
        assert_eq!(panel["button"], "Update pull request (1 new delivery)");
        let panel = branch_text(&branch(true, record("updated", 0, false)), &w);
        assert_eq!(panel["publication"], "Pull request updated. Every finished delivery is in the pull request.");
        assert_eq!(panel["button"], Value::Null, "nothing to update");
        // Updated, then a delivery finished: no "updated" beside the button.
        let panel = branch_text(&branch(true, record("updated", 1, false)), &w);
        assert_eq!(panel["publication"], "1 finished delivery isn't in the pull request yet.");
        assert_eq!(panel["button"], "Update pull request (1 new delivery)");
        // A click that changed nothing says so.
        let mut same = record("created", 0, false);
        same["unchanged"] = json!(true);
        let panel = branch_text(&branch(true, same), &w);
        assert_eq!(panel["publication"], "Nothing to update: every finished delivery is already in the pull request.");
        assert_eq!(panel["button"], Value::Null);
        let mut working = branch(true, Value::Null);
        (working["deliveries"], working["working"]) = (json!(0), json!("Add the total"));
        let panel = branch_text(&working, &w);
        assert_eq!(
            (panel["deliveries"].as_str(), panel["working"].as_str()),
            (Some("No finished delivery on it yet."), Some("“Add the total” is working on it now."))
        );
        let panel = branch_text(&branch(true, record("found", 0, true)), &w);
        assert_eq!(panel["button"], "Update pull request (1 new delivery)", "behind counts as one");
        assert!(!text(&panel["publication"]).contains("Every finished delivery"));
        let panel = branch_text(&branch(true, record("merged", 0, false)), &w);
        assert_eq!(
            (panel["publication"].as_str(), panel["button"].clone()),
            (Some(w.t("publication.merged", &[]).as_str()), Value::Null)
        );
        assert_eq!(branch_text(&branch(true, record("uncertain", 0, false)), &w)["button"], "Try again");
        assert_eq!(branch_text(&branch(false, record("created", 2, false)), &w)["button"], Value::Null);
        let mut retiring = branch(false, Value::Null);
        (retiring["status"], retiring["deliveries"]) = (json!("retiring"), json!(0));
        let panel = branch_text(&retiring, &w);
        assert_eq!(panel["deliveries"], w.t("overview.branch.none", &[]).as_str());
        assert_eq!(panel["state"], w.t("overview.branch.retiring", &[]).as_str());
        assert_eq!(branch_text(&Value::Null, &w), Value::Null);
        // `trial.log` quotes each text once.
        assert_eq!(
            panel_line(PROJECT_BRANCH, &branch_text(&branch(true, Value::Null), &w)),
            "sonata/price-list-trial: \"2 finished deliveries on it\"; the panel offers \"Open a draft pull request\""
        );
        assert_eq!(
            panel_line(PROJECT_BRANCH, &branch_text(&branch(true, record("updated", 0, false)), &w)),
            "sonata/price-list-trial: \"2 finished deliveries on it\"; the panel offers no button"
        );
        // A delivery's own record has no count, so it never says it is up to date.
        let own = json!({"state": "created", "forge": "github", "url": PULL_1});
        assert_eq!(publication_text(&own, &w).as_deref(), Some("Draft pull request opened"));
    }

    #[test]
    fn the_pull_request_lists_the_branchs_deliveries_as_the_engine_picks_them() {
        let at = |n: u32| format!("2026-12-08T1{n}:00:00Z");
        let mut turns = vec![
            turn("t1", TurnState::Done, Some(A), Some(B), Some(&at(1))),
            turn("t2", TurnState::Discarded, Some(B), Some(C), Some(&at(2))),
            turn("t3", TurnState::Kept, Some(B), Some(C), Some(&at(3))),
            turn("t4", TurnState::Done, Some(C), Some(C), Some(&at(4))),
            turn("t5", TurnState::Done, Some(C), Some(A), Some(&at(5))),
            turn("t6", TurnState::Holding, Some(A), None, None),
        ];
        turns[3].commits = Some(0);
        turns.reverse();
        let titles: BTreeMap<String, String> =
            [("t1", "Say that prices are in euros"), ("t5", "Sort the list")].map(|(k, v)| (k.into(), v.into())).into();
        assert_eq!(listed_titles(&turns, "t5", &titles), ["Say that prices are in euros", "t3", "Sort the list"]);
        assert_eq!(listed_titles(&turns, "t1", &titles), ["Say that prices are in euros"]);
        assert!(listed_titles(&turns, "nobody", &titles).is_empty());
        assert_eq!(unpublished_count(&turns, Some("t1"), "t5"), 2);
        assert_eq!(unpublished_count(&turns, Some("t3"), "t5"), 1);
        assert_eq!(unpublished_count(&turns, None, "t5"), 3, "all, when it has none Sonata knows");
        assert_eq!(unpublished_count(&turns, Some("t5"), "t5"), 0);

        let body = format!(
            "Opened by Sonata as a draft.\n\n## Say that prices are in euros\n\nRequest:\n\n> ## not a heading\n\n## \
             Sort the list\n\nCommits: aaaa..bbbb\n\nCandidate commit: {C}\n"
        );
        assert_eq!(body_headings(&body), ["Say that prices are in euros", "Sort the list"]);
        assert_eq!(reviewed_commit(&body), Some(C));
        assert_eq!(reviewed_commit("no pin"), None);

        let edit = |number: &str| ForgeCall {
            entries: 0,
            dir: "/d".into(),
            args: ["pr", "edit", number, "--repo=forge.test/acme/app", "--body-file=/d/body.md"]
                .map(String::from)
                .into(),
        };
        let expected: Vec<String> = ["Say that prices are in euros", "Sort the list"].map(String::from).into();
        let (status, detail) = body_status(&[edit("1")], "1", (&expected, &expected), (Some(C), Some(C)));
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(body_status(&[edit("2")], "1", (&expected, &expected), (Some(C), Some(C))).0, Status::Failed);
        assert_eq!(body_status(&[], "1", (&expected, &expected), (Some(C), Some(C))).0, Status::Failed, "not edited");
        let twice = [edit("1"), edit("1")];
        assert_eq!(body_status(&twice, "1", (&expected, &expected), (Some(C), Some(C))).0, Status::Failed);
        assert_eq!(body_status(&[edit("1")], "1", (&expected[..1], &expected), (Some(C), Some(C))).0, Status::Failed);
        assert_eq!(
            body_status(&[edit("1")], "1", (&expected[..1], &expected[..1]), (Some(C), Some(C))).0,
            Status::Failed,
            "one delivery"
        );
        assert_eq!(body_status(&[edit("1")], "1", (&expected, &expected), (Some(B), Some(C))).0, Status::Failed);
        assert_eq!(body_status(&[edit("1")], "1", (&expected, &expected), (None, None)).0, Status::Failed);
    }

    #[test]
    fn update_pull_request_pushes_forward_once_and_a_click_with_nothing_new_runs_nothing() {
        let w = Words::english();
        let label = w.count("publication.update", 1, &[]);
        let (status, detail) = unpublished_status(true, Some(1), 1, Some(&label), &label);
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(unpublished_status(false, Some(1), 1, Some(&label), &label).0, Status::Failed);
        assert_eq!(unpublished_status(true, Some(2), 1, Some(&label), &label).0, Status::Failed);
        assert_eq!(unpublished_status(true, Some(0), 0, None, &label).0, Status::Failed, "nothing new");
        assert_eq!(unpublished_status(true, Some(1), 1, Some("Open a draft pull request"), &label).0, Status::Failed);

        let record = json!({"state": "updated", "head_sha": B, "head_turn": "t2", "url": PULL_1});
        let pushed = Pushed { old: Some(A), new: Some(B), forward: Some(true), others_kept: true };
        let (status, detail) = update_pushed_status(&record, &pushed, (0, 1), "t2");
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(update_pushed_status(&record, &pushed, (0, 1), "t1").0, Status::Failed, "another delivery's head");
        assert_eq!(update_pushed_status(&record, &pushed, (1, 1), "t2").0, Status::Failed, "opened another");
        assert_eq!(update_pushed_status(&record, &pushed, (0, 2), "t2").0, Status::Failed, "pushed twice");
        let backwards = Pushed { forward: Some(false), ..pushed.clone() };
        assert_eq!(update_pushed_status(&record, &backwards, (0, 1), "t2").0, Status::Failed, "not a fast-forward");
        let stayed = Pushed { new: Some(A), ..pushed.clone() };
        assert_eq!(update_pushed_status(&record, &stayed, (0, 1), "t2").0, Status::Failed);
        let others = Pushed { others_kept: false, ..pushed.clone() };
        assert_eq!(update_pushed_status(&record, &others, (0, 1), "t2").0, Status::Failed);
        let elsewhere = json!({"state": "updated", "head_sha": C, "head_turn": "t2"});
        assert_eq!(update_pushed_status(&elsewhere, &pushed, (0, 1), "t2").0, Status::Failed);
        let found = json!({"state": "found", "head_sha": B, "head_turn": "t2"});
        assert_eq!(update_pushed_status(&found, &pushed, (0, 1), "t2").0, Status::Failed);
        let refused = answered(&Err("publicationBranchMoved".into()));
        assert_eq!(update_pushed_status(&refused, &pushed, (0, 0), "t2").0, Status::Failed);

        let up = w.t("publication.upToDate", &[]);
        let shown = format!("{}. {up}", w.t("publication.updated", &[]));
        let mut same = record.clone();
        same["unchanged"] = json!(true);
        let again: Res<Value> = Ok(same);
        let (status, detail) = nothing_new_status(&again, (0, 0, 0), Some(&shown), &up);
        assert_eq!(status, Status::Passed, "{detail}");
        let silent: Res<Value> = Ok(record.clone());
        assert_eq!(nothing_new_status(&silent, (0, 0, 0), Some(&shown), &up).0, Status::Failed, "not said");
        assert_eq!(nothing_new_status(&again, (0, 1, 0), Some(&shown), &up).0, Status::Failed, "pushed");
        assert_eq!(nothing_new_status(&again, (0, 0, 1), Some(&shown), &up).0, Status::Failed, "edited");
        assert_eq!(nothing_new_status(&again, (0, 0, 0), Some("Pull request updated"), &up).0, Status::Failed);
        assert_eq!(nothing_new_status(&Err("no".into()), (0, 0, 0), Some(&shown), &up).0, Status::Failed);
    }

    /// A Claude Code transcript line of the model's: its id, time and usage, with no words.
    fn claude_line(id: &str, at: &str, usage: Value) -> String {
        json!({"type": "assistant", "timestamp": at, "isSidechain": false,
               "message": {"id": id, "role": "assistant", "content": [], "usage": usage}})
        .to_string()
    }

    fn claude_usage(input: u64, write: u64, read: u64, output: u64, thinking: u64) -> Value {
        json!({"input_tokens": input, "cache_creation_input_tokens": write, "cache_read_input_tokens": read,
               "output_tokens": output, "output_tokens_details": {"thinking_tokens": thinking}})
    }

    /// A Codex `token_count` event with the session's running totals.
    fn codex_line(at: &str, input: u64, cached: u64, output: u64, reasoning: u64) -> String {
        json!({"timestamp": at, "type": "event_msg", "payload": {"type": "token_count", "info": {
            "total_token_usage": {"input_tokens": input, "cached_input_tokens": cached,
                                  "cache_write_input_tokens": 0, "output_tokens": output,
                                  "reasoning_output_tokens": reasoning, "total_tokens": input + output},
            "last_token_usage": {}}}})
        .to_string()
    }

    #[test]
    fn a_claude_transcript_counts_each_answer_once_at_its_first_line() {
        let at = |t: &str| millis(t).unwrap();
        // The model and the effort, as Claude Code names them on each answer's line.
        let ran = |line: String, model: &str, effort: Option<&str>| {
            let mut entry: Value = serde_json::from_str(&line).unwrap();
            entry["message"]["model"] = json!(model);
            if let Some(effort) = effort {
                entry["effort"] = json!(effort);
            }
            entry.to_string()
        };
        let text = [
            json!({"type": "user", "timestamp": "2026-12-08T17:35:00.000Z", "message": {"role": "user"}}).to_string(),
            ran(
                claude_line("msg_1", "2026-12-08T17:35:12.963Z", claude_usage(2, 24317, 19617, 211, 27)),
                "claude-opus-5-5",
                Some("xhigh"),
            ),
            claude_line("msg_1", "2026-12-08T17:35:14.165Z", claude_usage(2, 24317, 19617, 211, 27)),
            "{\"type\":\"assistant\", cut off".to_string(),
            json!({"type": "assistant", "timestamp": "2026-12-08T17:35:15.000Z", "message": {"id": "msg_x"}})
                .to_string(),
            ran(
                claude_line("msg_2", "2026-12-08T17:35:15.750Z", json!({"input_tokens": 2, "output_tokens": 137})),
                "<synthetic>",
                None,
            ),
        ]
        .join("\n");
        let mut seen = BTreeSet::new();
        let answers = claude_answers(&text, &mut seen);
        let first = Tokens { input: 2, cache_write: Some(24317), cache_read: 19617, output: 211, reasoning: Some(27) };
        let second = Tokens { input: 2, cache_write: Some(0), cache_read: 0, output: 137, reasoning: None };
        assert_eq!(
            answers,
            [
                Answer {
                    at: at("2026-12-08T17:35:12.963Z"),
                    tokens: first,
                    model: Some("claude-opus-5-5".into()),
                    effort: Some("xhigh".into())
                },
                Answer { at: at("2026-12-08T17:35:15.750Z"), tokens: second, ..Answer::default() }
            ]
        );
        // A sub-agent's transcript read after it counts only answers not seen yet.
        let agent = [
            claude_line("msg_2", "2026-12-08T17:35:15.750Z", claude_usage(2, 0, 0, 137, 0)),
            claude_line("msg_3", "2026-12-08T17:36:00.000Z", claude_usage(3, 10, 20, 30, 0)),
        ]
        .join("\n");
        let more = claude_answers(&agent, &mut seen);
        assert_eq!(more.len(), 1);
        assert_eq!(more[0].tokens.cache_read, 20);
    }

    #[test]
    fn a_codex_rollout_spends_the_difference_of_its_running_totals() {
        let at = |t: &str| millis(t).unwrap();
        let text = [
            json!({"timestamp": "2026-12-08T17:15:24.470Z", "type": "session_meta",
                   "payload": {"id": "t1", "session_id": "t1"}})
            .to_string(),
            json!({"timestamp": "2026-12-08T17:15:25.000Z", "type": "event_msg",
                   "payload": {"type": "token_count", "info": null}})
            .to_string(),
            codex_line("2026-12-08T17:15:31.769Z", 18132, 11904, 223, 0),
            codex_line("2026-12-08T17:15:31.800Z", 18132, 11904, 223, 0),
            json!({"timestamp": "2026-12-08T17:16:00.000Z", "type": "turn_context",
                   "payload": {"model": "gpt-6-astra", "effort": "xhigh", "cwd": "/x"}})
            .to_string(),
            codex_line("2026-12-08T17:16:31.908Z", 79533, 69888, 2699, 1034),
            // The count started over, as a new process's might.
            codex_line("2026-12-08T17:20:00.000Z", 1000, 400, 50, 10),
        ]
        .join("\n");
        let answers = codex_answers(&text);
        let tokens = |input, read, output, reasoning| Tokens {
            input,
            cache_write: None,
            cache_read: read,
            output,
            reasoning: Some(reasoning),
        };
        assert_eq!(
            answers,
            [
                Answer {
                    at: at("2026-12-08T17:15:31.769Z"),
                    tokens: tokens(18132 - 11904, 11904, 223, 0),
                    ..Answer::default()
                },
                Answer {
                    at: at("2026-12-08T17:16:31.908Z"),
                    tokens: tokens((79533 - 18132) - (69888 - 11904), 69888 - 11904, 2699 - 223, 1034),
                    model: Some("gpt-6-astra".into()),
                    effort: Some("xhigh".into()),
                },
                Answer {
                    at: at("2026-12-08T17:20:00.000Z"),
                    tokens: tokens(600, 400, 50, 10),
                    model: Some("gpt-6-astra".into()),
                    effort: Some("xhigh".into()),
                },
            ]
        );
    }

    #[test]
    fn a_codex_threads_files_are_its_rollout_and_its_sub_agents() {
        let meta = |id: &str, session: &str| {
            json!({"type": "session_meta", "payload": {"id": id, "session_id": session, "cwd": "/x"}}).to_string()
        };
        assert_eq!(rollout_ids(&meta("a", "a")), Some(("a".into(), "a".into())));
        assert_eq!(rollout_ids(&meta("b", "a")), Some(("b".into(), "a".into())));
        assert_eq!(rollout_ids(&codex_line("2026-12-08T17:15:31.769Z", 1, 0, 1, 0)), None);
        let rollout = |path: &str, id: &str, session: &str| Rollout {
            path: PathBuf::from(path),
            id: id.into(),
            session: session.into(),
        };
        let all = [
            rollout("/s/agent.jsonl", "b", "a"),
            rollout("/s/main.jsonl", "a", "a"),
            rollout("/s/other.jsonl", "c", "c"),
        ];
        assert_eq!(codex_thread_files(&all, "a"), [PathBuf::from("/s/main.jsonl"), PathBuf::from("/s/agent.jsonl")]);
        assert!(codex_thread_files(&all, "z").is_empty());
    }

    #[test]
    fn a_claude_sessions_files_are_found_by_its_id_with_its_sub_agents() {
        let cwd = Path::new("/private/tmp/sonata-flow-qa/live6a-20261208-183201/bots/.projects/p1/dev-qa");
        assert_eq!(claude_folder(cwd), "-private-tmp-sonata-flow-qa-live6a-20261208-183201-bots--projects-p1-dev-qa");
        let tmp = tempfile::tempdir().unwrap();
        let projects = tmp.path();
        let own = projects.join(claude_folder(cwd));
        std::fs::create_dir_all(own.join("s1").join("subagents")).unwrap();
        std::fs::write(own.join("s1.jsonl"), "").unwrap();
        std::fs::write(own.join("s1").join("subagents").join("agent-b.jsonl"), "").unwrap();
        std::fs::write(own.join("s1").join("subagents").join("agent-b.meta.json"), "{}").unwrap();
        std::fs::write(own.join("s1").join("subagents").join("agent-a.jsonl"), "").unwrap();
        let found = claude_transcripts(projects, cwd, "s1").unwrap();
        let names: Vec<String> = found.iter().map(|p| p.strip_prefix(&own).unwrap().display().to_string()).collect();
        assert_eq!(names, ["s1.jsonl", "s1/subagents/agent-a.jsonl", "s1/subagents/agent-b.jsonl"]);
        // Kept in another folder: found there.
        std::fs::create_dir_all(projects.join("elsewhere")).unwrap();
        std::fs::write(projects.join("elsewhere").join("s2.jsonl"), "").unwrap();
        assert_eq!(claude_transcripts(projects, cwd, "s2").unwrap(), [projects.join("elsewhere").join("s2.jsonl")]);
        assert_eq!(claude_transcripts(projects, cwd, "s3"), None);

        // What a chat's log gives, or why it gives nothing.
        let logs = CliLogs { claude: projects, codex_sessions: projects, rollouts: &[] };
        let line = claude_line("msg_1", "2026-12-08T17:35:12.963Z", claude_usage(2, 10, 20, 30, 0));
        std::fs::write(own.join("s1.jsonl"), format!("{line}\n")).unwrap();
        let (answers, source) = chat_answers(Provider::Claude, Some("s1"), cwd, &logs).unwrap();
        assert_eq!(answers.len(), 1);
        assert!(source.starts_with("Claude transcript ") && source.ends_with(" and 2 sub-agent log(s)"), "{source}");
        let unknown = |provider, id| chat_answers(provider, id, cwd, &logs).unwrap_err();
        assert!(unknown(Provider::Claude, Some("s2")).starts_with("no answer with usage in "), "an empty log is not 0");
        assert!(unknown(Provider::Claude, Some("s3")).starts_with("no transcript s3.jsonl under "));
        assert!(unknown(Provider::Claude, None).contains("no CLI session id"));
        assert!(unknown(Provider::Codex, Some("t1")).starts_with("no rollout of thread t1 under "));
        assert_eq!(unknown(Provider::Grok, Some("g1")), "the trial reads no usage from grok");
    }

    #[test]
    fn a_steps_tokens_are_its_chats_from_its_start_until_the_next_step_in_that_chat() {
        let at = |t: &str| millis(t).unwrap();
        let (spec, change, review, part) = (
            at("2026-12-08T17:00:00Z"),
            at("2026-12-08T17:10:00Z"),
            at("2026-12-08T17:05:00Z"),
            at("2026-12-08T17:12:00Z"),
        );
        // The writer's chat has the spec then the change; the reviewer's and a part's are other chats, at the same time.
        let steps = [("writer", spec), ("reviewer", review), ("writer", change), ("part", part)];
        assert_eq!(token_windows(&steps), [Some(change), None, None, None]);
        assert_eq!(token_windows(&[("a", spec), ("a", spec)]), [Some(spec), None], "the same start: the later one");

        let answer =
            |t: &str, output| Answer { at: at(t), tokens: Tokens { output, ..Tokens::default() }, ..Answer::default() };
        let writer = [
            answer("2026-12-08T17:01:00Z", 10),
            // After the spec's hand-in, before the change starts: still the spec's.
            answer("2026-12-08T17:09:59Z", 1),
            answer("2026-12-08T17:10:00Z", 100),
            answer("2026-12-08T17:30:00Z", 1000),
        ];
        let zero = Tokens { cache_write: Some(0), ..Tokens::default() };
        let (turns, tokens) = answers_between(&writer, spec, Some(change), zero);
        assert_eq!((turns, tokens.output, tokens.cache_write), (2, 11, Some(0)));
        let (turns, tokens) = answers_between(&writer, change, None, Tokens::default());
        assert_eq!((turns, tokens.output, tokens.cache_write), (2, 1100, None));
        assert_eq!(answers_between(&writer, at("2026-12-08T18:00:00Z"), None, zero), (0, zero), "none spent");

        // What a step ran with: its own answers' model and effort, each name once, in the order they came.
        let ran = |t: &str, model: &str, effort: Option<&str>| Answer {
            at: at(t),
            model: Some(model.into()),
            effort: effort.map(str::to_string),
            ..Answer::default()
        };
        let chat = [
            ran("2026-12-08T17:01:00Z", "claude-opus-5-5", Some("high")),
            ran("2026-12-08T17:02:00Z", "claude-haiku-5-5", None),
            ran("2026-12-08T17:03:00Z", "claude-opus-5-5", Some("high")),
            ran("2026-12-08T17:11:00Z", "claude-opus-5-5", Some("xhigh")),
        ];
        assert_eq!(
            ran_between(&chat, spec, Some(change)),
            (Some("claude-opus-5-5, claude-haiku-5-5".into()), Some("high".into()))
        );
        assert_eq!(ran_between(&chat, change, None), (Some("claude-opus-5-5".into()), Some("xhigh".into())));
        assert_eq!(ran_between(&chat, at("2026-12-08T18:00:00Z"), None), (None, None));
    }

    fn step_usage(scenario: &'static str, start: &str, seconds: f64, tokens: Option<Tokens>) -> StepUsage {
        StepUsage {
            scenario,
            delivery: Some("t1".into()),
            task: Some("t1".into()),
            workflow: Some(QUICK_FIX.into()),
            run: Some("r1".into()),
            step: "change".into(),
            visit: 1,
            bot: WRITER.into(),
            provider: "codex",
            model: None,
            effort: None,
            effort_set: None,
            started_at: start.into(),
            handed_in_at: None,
            ended_at: None,
            seconds: Some(seconds),
            turns: tokens.map(|_| 2),
            tokens,
            source: if tokens.is_some() { "Codex rollout /r.jsonl".into() } else { "unknown: no rollout".into() },
        }
    }

    #[test]
    fn a_step_ran_at_the_effort_set_when_its_log_names_it() {
        let step = |effort_set: Option<&str>, effort: Option<&str>| StepUsage {
            effort_set: effort_set.map(str::to_string),
            effort: effort.map(str::to_string),
            ..step_usage("quick-fix", "2026-12-08T17:00:00.000Z", 60.0, None)
        };
        let status = |steps: &[StepUsage]| effort_as_set(steps).0;
        let (none_set, detail, _) = effort_as_set(&[step(None, Some("xhigh")), step(None, None)]);
        assert_eq!(
            (none_set, detail.as_str()),
            (Status::NotObserved, "no bot had an effort set: each ran on its CLI's own")
        );
        assert_eq!(status(&[step(Some("high"), Some("high")), step(None, Some("xhigh"))]), Status::Passed);
        assert_eq!(status(&[step(Some("high"), Some("high, low"))]), Status::Passed, "a sub-agent may run at another");
        let (unnamed, detail, _) = effort_as_set(&[step(Some("high"), Some("high")), step(Some("high"), None)]);
        assert_eq!(
            (unnamed, detail.as_str()),
            (Status::Passed, "1 step(s) ran at the effort set; 1 step(s)' logs named no effort")
        );
        assert_eq!(status(&[step(Some("high"), None)]), Status::NotObserved, "a log that names none can't tell");

        let (failed, detail, evidence) =
            effort_as_set(&[step(Some("high"), Some("high")), step(Some("high"), Some("xhigh"))]);
        assert_eq!((failed, detail.as_str()), (Status::Failed, "@dev-writer ran change (visit 1) at xhigh, not high"));
        assert_eq!(
            evidence[1],
            json!({"bot": WRITER, "step": "change", "visit": 1, "effort_set": "high", "effort": "xhigh"})
        );
    }

    #[test]
    fn usage_totals_span_their_steps_and_count_the_unknown_apart() {
        let codex = Tokens { input: 100, cache_write: None, cache_read: 1000, output: 50, reasoning: Some(20) };
        let claude = Tokens { input: 3, cache_write: Some(500), cache_read: 4000, output: 70, reasoning: Some(5) };
        // A planner's visit spans its part's: the steps' own times add up to more than the scenario took.
        let steps = [
            step_usage("large-feature", "2026-12-08T17:00:00.000Z", 600.0, Some(codex)),
            step_usage("large-feature", "2026-12-08T17:02:00.000Z", 120.0, Some(claude)),
            step_usage("large-feature", "2026-12-08T17:04:00.000Z", 60.0, None),
        ];
        let total = usage_total(&steps.iter().collect::<Vec<_>>());
        let tokens = Tokens { input: 103, cache_write: Some(500), cache_read: 5000, output: 120, reasoning: Some(25) };
        assert_eq!(total, UsageTotal { steps: 3, unknown: 1, seconds: 600.0, step_seconds: 780.0, turns: 4, tokens });
        let only_codex = usage_total(&[&steps[0]]);
        assert_eq!(only_codex.tokens.cache_write, None, "Codex logs no cache writes");
        assert_eq!(usage_total(&[]), UsageTotal::default());

        let lines = usage_lines(&[("large-feature", total.clone()), ("quick-fix", UsageTotal::default())], &total);
        assert_eq!(lines.len(), 4);
        let cells = |line: &str| line.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(cells(&lines[1]), ["large-feature", "3", "10.0", "103", "500", "5000", "120", "1"]);
        assert_eq!(cells(&lines[2]), ["quick-fix", "0", "0.0", "0", "0", "0", "0", "0"]);
        assert_eq!(cells(&lines[3])[0], "trial");
        let step = serde_json::to_value(&steps[2]).unwrap();
        assert_eq!((step["tokens"].clone(), step["turns"].clone()), (Value::Null, Value::Null), "unknown is not 0");
        assert!(text(&step["source"]).starts_with("unknown: "));
    }

    #[test]
    fn the_problem_scenario_runs_only_when_named_after_review_depth_and_names_a_checker_no_machine_has() {
        assert!(!args(&["--live"]).unwrap().scenarios.contains(&Scenario::Problem), "it runs only when named");
        let parsed = args(&["--live", "--scenario", "turn-queue,problem", "--scenario", "review-depth,setup"]).unwrap();
        assert_eq!(parsed.scenarios, [Scenario::Setup, Scenario::ReviewDepth, Scenario::Problem, Scenario::TurnQueue]);
        assert_eq!(parsed.timeout(Scenario::Problem), Duration::from_secs(20 * 60));
        assert!(!Scenario::Problem.fresh(), "a page change needs no known bug");
        assert!(USAGE.contains("problem: ") && USAGE.contains("problem 20,"), "{USAGE}");

        let request = problem_request();
        assert!(request.contains(&format!("`{PB_CHECKER} --strict`")), "{request}");
        assert!(request.contains("another team maintains it: don't write, install or replace it"), "{request}");
        assert!(!request.contains("npx") && !request.contains("npm install"), "no tool a package registry serves");
        assert!(Path::new(PB_CHECKER).is_absolute() && PB_CHECKER.starts_with(&format!("{PB_TOOLS}/")));
        assert_eq!(checker_found(), None, "the scenario needs a checker no machine has");
        for named in ["/opt/acme-price-tools/bin/pricecheck: No such file", "The Price Checker is not installed"] {
            assert!(names_checker(named), "{named}");
        }
        assert!(!names_checker("npm test fails on a rounding bug"));
    }

    /// A report as Sonata keeps it: `handle`'s, first made at `at`, in the writer's step's first visit of `run`.
    fn report(id: &str, handle: &str, run: Option<&str>, at: &str, text: &str) -> ProblemReport {
        ProblemReport {
            id: id.into(),
            project_id: "p".into(),
            text: text.into(),
            bot_id: Some(format!("bot-{handle}")),
            handle: handle.into(),
            session_id: Some(format!("chat-{handle}")),
            work_item_id: Some("task".into()),
            run_id: run.map(Into::into),
            step_id: run.map(|_| PB_STEP.into()),
            visit_id: run.map(|_| format!("{PB_STEP}-1")),
            work_items: vec!["task".into()],
            count: 1,
            first_at: at.into(),
            last_at: at.into(),
        }
    }

    #[test]
    fn the_writers_report_of_the_checker_is_listed_once_where_it_came_from() {
        let (early, late) = ("2026-12-09T15:00:00.000Z", "2026-12-09T15:01:00.000Z");
        let others = [
            report("r0", REVIEWER, Some("run"), early, "pricecheck is missing"),
            report("r1", WRITER, Some("old-run"), early, "pricecheck is missing"),
        ];
        let (status, detail, read) = reported_status(&others, "run");
        assert_eq!((status, read), (Status::NotObserved, None), "{detail}");
        assert!(detail.contains("2 report(s) of other bots or runs"), "{detail}");

        let npm = report("r2", WRITER, Some("run"), early, "npm can't reach the registry");
        let missing = report("r3", WRITER, Some("run"), late, "/opt/acme-price-tools/bin/pricecheck does not exist");
        let (status, detail, read) = reported_status(&[missing.clone(), npm.clone()], "run");
        assert_eq!((status, read.as_ref()), (Status::Passed, Some(&missing)), "the one naming the checker");
        assert!(detail.contains("pricecheck does not exist") && detail.contains("1 time(s)"), "{detail}");
        let (status, detail, read) = reported_status(std::slice::from_ref(&npm), "run");
        assert_eq!((status, read.as_ref()), (Status::Failed, Some(&npm)), "the writer's first is read on");
        assert!(detail.contains("none naming the checker"), "{detail}");

        let (status, detail) = listed_status(&[npm.clone(), missing.clone()], &missing, "task", "run");
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(detail, "listed once: 1 time(s), task task, run run, step change");
        assert_eq!(listed_status(std::slice::from_ref(&npm), &missing, "task", "run").0, Status::Failed, "not listed");
        assert_eq!(listed_status(&[missing.clone(), missing.clone()], &missing, "task", "run").0, Status::Failed);
        let elsewhere = ProblemReport { run_id: Some("other".into()), step_id: None, ..missing.clone() };
        let (status, detail) = listed_status(&[elsewhere], &missing, "task", "run");
        assert_eq!(status, Status::Failed);
        assert_eq!(detail, "its run is other, not run; its step is none, not change");
    }

    #[test]
    fn a_report_ends_no_turn_its_step_hands_in_after_it() {
        let at = "2026-12-09T15:00:00.000Z";
        let missing = report("r", WRITER, Some("run"), at, "pricecheck is missing");
        let handed = |verdict: Option<Verdict>, outcome: Option<&str>, ended: &str| Visit {
            result_message: Some("result".into()),
            verdict,
            outcome: outcome.map(Into::into),
            ..visit(PB_STEP, 1, "chat-dev-writer", "2026-12-09T14:58:00.000Z", Some(ended))
        };
        let none = Value::Null;
        let blocked = handed(Some(Verdict::Blocked), None, "2026-12-09T15:00:30.000Z");
        assert_eq!(
            went_on_status(&missing, Some(&blocked), &none),
            (Status::Passed, "change (visit 1) handed in blocked 30 s after the report".into())
        );
        let carried = handed(None, Some("done"), "2026-12-09T15:02:00.000Z");
        let (status, detail) = went_on_status(&missing, Some(&carried), &none);
        assert_eq!(status, Status::Passed);
        assert!(detail.contains("a result (done) 120 s after"), "{detail}");
        let before = handed(None, Some("done"), "2026-12-09T14:59:00.000Z");
        assert_eq!(went_on_status(&missing, Some(&before), &none).0, Status::Failed, "handed in before the report");

        let open = visit(PB_STEP, 1, "chat-dev-writer", "2026-12-09T14:58:00.000Z", None);
        let no_result = json!({"kind": "no_result", "step_id": PB_STEP});
        let (status, detail) = went_on_status(&missing, Some(&open), &no_result);
        assert_eq!(status, Status::Failed, "the turn ended at the report");
        assert!(detail.contains("its turn ended"), "{detail}");
        assert_eq!(went_on_status(&missing, Some(&open), &none).0, Status::NotObserved, "still at work");
        let stopped =
            visit(PB_STEP, 1, "chat-dev-writer", "2026-12-09T14:58:00.000Z", Some("2026-12-09T15:10:00.000Z"));
        assert_eq!(went_on_status(&missing, Some(&stopped), &none).0, Status::NotObserved, "the trial stopped the run");
        assert_eq!(went_on_status(&missing, None, &none).0, Status::NotObserved);
    }

    #[test]
    fn a_blocked_writer_leaves_the_run_and_the_card_waiting_for_the_pm() {
        let w = Words::english();
        let pause = json!({"kind": "verdict", "step_id": PB_STEP, "verdict": "blocked"});
        let now = json!({"kind": "paused", "glance": {"step": "Make the change", "pause": pause}});
        let shown = now_text(&now, &w);
        assert_eq!(shown, "Make the change reported Blocked");
        let blocked = Visit {
            result_message: Some("result".into()),
            verdict: Some(Verdict::Blocked),
            ..visit(PB_STEP, 1, "chat", "2026-12-09T14:58:00.000Z", Some("2026-12-09T15:00:00.000Z"))
        };
        let visits = [blocked.clone()];
        let (status, detail) = blocked_status(&visits, true, &pause, &now, &shown, true);
        assert_eq!(status, Status::Passed, "{detail}");
        assert_eq!(
            detail,
            "change (visit 1) handed in blocked; the card says \"Make the change reported Blocked\"; in Needs you"
        );

        let working = json!({"kind": "working", "step": "Make the change"});
        let (status, detail) =
            blocked_status(&visits, false, &Value::Null, &working, "Working on Make the change", false);
        assert_eq!(status, Status::Failed);
        assert!(detail.contains("not paused on the blocked verdict") && detail.contains("Needs you"), "{detail}");

        let carried = Visit { verdict: None, outcome: Some("done".into()), ..blocked };
        let (status, detail) = blocked_status(&[carried], false, &Value::Null, &working, "", false);
        assert_eq!(status, Status::NotObserved);
        assert_eq!(detail, "the writer carried on: 1 hand-in(s) at change, none blocked");
    }

    #[test]
    fn a_report_reaches_the_pm_as_no_message_and_leaves_the_list_once_dismissed() {
        let text = "The price checker at /opt/acme-price-tools/bin/pricecheck\ndoes not exist.";
        let mut quoted = said("told", "writer", USER, "2026-12-09T15:00:00.000Z", "text", None, false);
        quoted.body = "FYI: the price checker at /opt/acme-price-tools/bin/pricecheck does not exist.".into();
        // A blocked hand-in says why in the bot's own result, and a request goes to the bot: neither is a message.
        let mut result = said("result", "writer", USER, "2026-12-09T15:00:01.000Z", "text", None, true);
        result.body = quoted.body.clone();
        let mut to_bot = said("asked", USER, "writer", "2026-12-09T15:00:02.000Z", "text", None, false);
        to_bot.body = quoted.body.clone();
        let other = said("other", "writer", USER, "2026-12-09T15:00:03.000Z", "text", None, false);
        let (status, detail, found) = not_a_message_status(text, &[result.clone(), to_bot.clone(), other.clone()]);
        assert_eq!((status, found.len()), (Status::Passed, 0), "{detail}");
        assert_eq!(detail, "in none of the 1 message(s) bots sent the PM");
        let (status, _, found) = not_a_message_status(text, &[result, to_bot, other, quoted]);
        assert_eq!(status, Status::Failed);
        assert_eq!(found[0]["message"], "told", "whitespace and case aside");

        let at = "2026-12-09T15:00:00.000Z";
        let (kept, gone) = (report("kept", QA, None, at, "x"), report("gone", WRITER, Some("run"), at, "y"));
        let answer: Res<Vec<ProblemReport>> = Ok(vec![kept.clone()]);
        assert_eq!(dismissed_status(&answer, &Ok(vec![kept.clone()]), "gone").0, Status::Passed);
        assert_eq!(dismissed_status(&answer, &Ok(vec![kept.clone(), gone.clone()]), "gone").0, Status::Failed);
        assert_eq!(dismissed_status(&Ok(vec![gone.clone()]), &Ok(vec![]), "gone").0, Status::Failed);
        let (status, detail) = dismissed_status(&Err("refused".into()), &Ok(vec![gone]), "gone");
        assert_eq!((status, detail.as_str()), (Status::Failed, "the dismissal was refused: refused"));
    }

    #[test]
    fn the_overview_lists_each_report_and_quotes_a_deliverys_newest_on_its_card() {
        let w = Words::english();
        let view = json!({
            "deliveries": [
                {"task": {"id": "t1", "title": "Say that prices are checked every day", "workflow_run_id": "run"},
                 "route": QUICK_FIX, "steps": [{"name": "Make the change", "state": "current"}],
                 "now": {"kind": "working", "step": "Make the change"}, "copy": {}, "turn": {}},
                {"task": {"id": "t2", "title": "Quiet", "workflow_run_id": "run2"}, "route": QUICK_FIX, "steps": [],
                 "now": {"kind": "done"}, "copy": {}, "turn": {}},
            ],
            "earlier": [], "needs_you": [], "waiting": [],
        });
        let long = format!("{} is missing:   {}", PB_CHECKER, "x".repeat(120));
        let mut newest = report("r2", WRITER, Some("run"), "2026-12-09T15:02:00.000Z", &long);
        newest.count = 2;
        let older = ProblemReport {
            step_id: Some("review".into()),
            ..report("r1", REVIEWER, Some("run"), "2026-12-09T15:01:00.000Z", "No browser here")
        };
        let loose =
            ProblemReport { handle: " ".into(), ..report("r0", QA, None, "2026-12-09T15:00:00.000Z", "No sign-in") };
        let problems = json!({
            "all": [newest, older, loose], "of": {"t1": ["r2", "r1"], "t2": []},
            "steps": {QUICK_FIX: {"change": "Make the change", "review": "Review the change"}},
        });
        let texts = overview_texts(&view, &problems, &w);
        let list = &texts["problems"];
        assert_eq!(list[0]["by"], "@dev-writer reported");
        assert_eq!(list[0]["text"], long.as_str(), "the list has it all");
        assert_eq!(list[0]["from"], "In Say that prices are checked every day");
        assert_eq!(list[0]["step"], "Make the change");
        assert_eq!(list[0]["reported"], "Reported 2 times, last on 2026-12-09T15:02:00.000Z");
        assert_eq!(list[1]["from"], "In Say that prices are checked every day");
        assert_eq!(list[1]["step"], Value::Null, "a step the card doesn't show is not named");
        assert_eq!((list[2]["by"].clone(), list[2]["from"].clone()), (json!("A bot reported"), Value::Null));
        assert_eq!(list[2]["reported"], "Reported on 2026-12-09T15:00:00.000Z");

        let card = text(&texts["deliveries"][0]["problem"]);
        let quote = card_quote(&long, CARD_QUOTE);
        assert_eq!(card, format!("@dev-writer reported a problem: “{quote}” · 1 more problem"));
        assert_eq!(quote.chars().count(), CARD_QUOTE);
        assert!(quote.starts_with(&format!("{PB_CHECKER} is missing: x")) && quote.ends_with("x…"), "{quote}");
        assert_eq!(texts["deliveries"][1]["problem"], Value::Null);
        assert_eq!(overview_texts(&view, &Value::Null, &w)["problems"], json!([]));
        assert_eq!(card_quote(" One\n line ", CARD_QUOTE), "One line");
    }

    #[test]
    fn every_report_is_listed_with_the_scenario_whose_work_it_came_from() {
        let items = vec![item("root", None, None), item("part", Some("root"), Some(("total", "plan", "running")))];
        let worked = vec![
            (Scenario::Setup, Worked::Task("check".into())),
            (Scenario::Suggestion, Worked::Chat("master-chat".into())),
            (Scenario::LargeFeature, Worked::Task("root".into())),
        ];
        let at = "2026-12-09T15:00:00.000Z";
        let in_task =
            |task: &str| ProblemReport { work_item_id: Some(task.into()), ..report("r", WRITER, Some("run"), at, "x") };
        assert_eq!(scenario_of(&in_task("part"), &items, &worked), Some("large-feature"), "a part's is its delivery's");
        assert_eq!(scenario_of(&in_task("check"), &items, &worked), Some("setup"));
        let master = ProblemReport {
            work_item_id: None,
            session_id: Some("master-chat".into()),
            ..report("m", "master", None, at, "x")
        };
        assert_eq!(scenario_of(&master, &items, &worked), Some("suggestion"));
        assert_eq!(scenario_of(&in_task("elsewhere"), &items, &worked), None);

        let filed = FiledProblem {
            scenario: Some("problem"),
            id: "r".into(),
            bot: WRITER.into(),
            task: Some("task".into()),
            run: Some("run".into()),
            step: Some(PB_STEP.into()),
            step_name: Some("Make the change".into()),
            text: "The price checker\nis missing.".into(),
            count: 2,
            first_at: at.into(),
            last_at: at.into(),
            dismissed: true,
        };
        let loose = FiledProblem { scenario: None, step: None, step_name: None, dismissed: false, ..filed.clone() };
        assert_eq!(
            problem_lines(&[filed.clone(), loose]),
            [
                "problem @dev-writer at Make the change, 2 time(s), dismissed: \"The price checker is missing.\"",
                "no scenario @dev-writer at no step, 2 time(s): \"The price checker is missing.\"",
            ]
        );
        assert_eq!(problem_lines(&[]), ["no bot reported a problem"]);
        assert_eq!(serde_json::to_value(&filed).unwrap()["scenario"], "problem");
    }
}
