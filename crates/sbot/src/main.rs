use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use bridge_proto::receipt::Verdict;
use bridge_proto::{
    BotDetail, BotSummary, BridgeCommand, BridgeRequest, BridgeResponse, DecisionRequest, ReviewDepth, SkillSummary,
};
use clap::{Args, Parser, Subcommand, ValueEnum};

const STDIN_HINT: &str = "pass the message on stdin, e.g. sbot reply <<'EOF' ... EOF";
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Parser)]
#[command(name = "sbot", about = "Talk to the user and other bots from inside Sonata.")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "Coordinate multiple board tasks, each with a bot or workflow")]
    Orchestration {
        #[command(subcommand)]
        command: OrchestrationCommand,
    },
    #[command(about = "Suggest a task for the user's board; they review it and create it")]
    Board {
        #[command(subcommand)]
        command: BoardCommand,
    },
    #[command(about = "Submit a structured onboarding proposal for review")]
    Onboarding {
        #[command(subcommand)]
        command: OnboardingCommand,
    },
    #[command(about = "Reply to whoever sent the message you are working on. The text comes from stdin")]
    Reply {
        #[arg(help = "Attach a file; repeat for several")]
        #[arg(long = "file", value_name = "PATH")]
        files: Vec<PathBuf>,
    },
    #[command(about = "Send a message to a teammate (@handle) or to the user (`user`). The text comes from stdin")]
    Send {
        #[arg(help = "@handle of a teammate, or `user`")]
        to: String,
        #[arg(help = "Attach a file; repeat for several")]
        #[arg(long = "file", value_name = "PATH")]
        files: Vec<PathBuf>,
    },
    #[command(about = "List your teammates: handle, name, provider, status, and what they do")]
    Bots,
    #[command(
        about = "Ask the user a question and end your turn; the answer arrives as your next message. The text comes from stdin"
    )]
    Ask {
        #[arg(help = "Attach a file; repeat for several")]
        #[arg(long = "file", value_name = "PATH")]
        files: Vec<PathBuf>,
        #[arg(help = "A choice the user can press to answer; repeat for up to four, short, in the user's language")]
        #[arg(long = "option", value_name = "TEXT")]
        options: Vec<String>,
    },
    #[command(
        about = "Hand in the result of a request you were given. The text comes from stdin. A workflow step can add its verdict, a question for the user or a lesson"
    )]
    Result {
        #[arg(long, value_name = "PATH", help = "Attach a versioned JSON evidence receipt")]
        receipt: Option<PathBuf>,
        #[arg(help = "Attach a file; repeat for several")]
        #[arg(long = "file", value_name = "PATH")]
        files: Vec<PathBuf>,
        #[arg(help = "The outcome this workflow step chose, when the step names outcomes")]
        #[arg(long = "outcome", value_name = "TEXT")]
        outcome: Option<String>,
        #[arg(help = "The verdict of a workflow step that reports one")]
        #[arg(long, value_enum, value_name = "VERDICT")]
        verdict: Option<VerdictArg>,
        #[arg(help = "A question only the user can settle; the workflow waits for their answer")]
        #[arg(long, value_name = "TEXT")]
        decision: Option<String>,
        #[arg(
            help = "A choice the user can press to answer --decision; repeat for up to four, short, in the user's language"
        )]
        #[arg(long = "option", value_name = "TEXT", requires = "decision")]
        options: Vec<String>,
        #[arg(
            help = "At a review step that keeps lessons, with a passed verdict from round 2 on: what the change you asked for taught, in one line of up to 200 characters, for the user to keep for later work"
        )]
        #[arg(long, value_name = "TEXT")]
        lesson: Option<String>,
    },
    #[command(
        about = "Report what is broken around you: a missing tool or file, a credential that doesn't work, a command that fails without an error, an sbot error you can't fix. The user sees it later; nobody answers it, and your turn goes on"
    )]
    Problem {
        #[arg(
            help = "What is broken, named in at most 500 characters. Never include a secret value or a file's contents"
        )]
        #[arg(value_name = "WHAT IS BROKEN")]
        text: String,
    },
    #[command(about = "List the recurring tasks")]
    Tasks,
    #[command(about = "Create, change or delete recurring tasks")]
    Task {
        #[command(subcommand)]
        command: TaskCommand,
    },
    #[command(
        about = "List the workflows: each one's name, when to use it, and its steps with their bots and outcomes"
    )]
    Workflows,
    #[command(about = "Show, run, create, change or delete workflows")]
    Workflow {
        #[command(subcommand)]
        command: WorkflowCommand,
    },
    #[command(about = "List sessions: the open ones, or with --archived the archived ones, or with --all both")]
    Sessions {
        #[arg(help = "List the archived sessions")]
        #[arg(long, conflicts_with = "all")]
        archived: bool,
        #[arg(help = "List open and archived sessions")]
        #[arg(long)]
        all: bool,
    },
    #[command(about = "Show or archive sessions")]
    Session {
        #[command(subcommand)]
        command: SessionCommand,
    },
    #[command(about = "Show, create or edit bots")]
    Bot {
        #[command(subcommand)]
        command: BotCommand,
    },
    #[command(about = "List the skills in the library and which bots use them")]
    Skills,
    #[command(about = "Copy or add skills")]
    Skill {
        #[command(subcommand)]
        command: SkillCommand,
    },
}

/// A workflow step's verdict, written as the wire word the app reads.
#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "snake_case")]
enum VerdictArg {
    Passed,
    ChangesNeeded,
    Blocked,
    Failed,
}

impl From<VerdictArg> for Verdict {
    fn from(verdict: VerdictArg) -> Self {
        match verdict {
            VerdictArg::Passed => Verdict::Passed,
            VerdictArg::ChangesNeeded => Verdict::ChangesNeeded,
            VerdictArg::Blocked => Verdict::Blocked,
            VerdictArg::Failed => Verdict::Failed,
        }
    }
}

#[derive(Subcommand)]
enum BoardCommand {
    #[command(
        about = "Suggest a task to the user while answering their message. It shows as a card in this chat; nothing runs until they review it and create the task. The request comes from stdin"
    )]
    Propose {
        #[arg(help = "Name of the workflow that should do the task")]
        #[arg(long, value_name = "NAME")]
        workflow: String,
        #[arg(help = "The task's title")]
        #[arg(long, value_name = "TEXT")]
        title: String,
        #[arg(help = "One sentence on why this workflow fits")]
        #[arg(long, value_name = "TEXT")]
        why: String,
        #[arg(
            help = "The review you suggest: none (the writer's own test run stands in for it, where Delivery setup allows it) or one reviewer. The user decides"
        )]
        #[arg(long, value_name = "DEPTH", value_enum)]
        review: Option<ReviewArg>,
        #[arg(help = "Attach a file; repeat for several")]
        #[arg(long = "file", value_name = "PATH")]
        files: Vec<PathBuf>,
    },
}

/// The review a suggested task needs, written as the wire word the app reads.
#[derive(Clone, Copy, ValueEnum)]
enum ReviewArg {
    #[value(name = "none")]
    NoReview,
    One,
}

impl From<ReviewArg> for ReviewDepth {
    fn from(review: ReviewArg) -> Self {
        match review {
            ReviewArg::NoReview => ReviewDepth::None,
            ReviewArg::One => ReviewDepth::One,
        }
    }
}

#[derive(Subcommand)]
enum OnboardingCommand {
    #[command(about = "Submit proposal JSON from stdin; creates no workflows, bots or skills")]
    Propose {
        #[arg(long)]
        generation: String,
    },
}

#[derive(Subcommand)]
enum BotCommand {
    #[command(about = "Show a bot's role, skills and instructions")]
    Show {
        #[arg(help = "@handle of the bot")]
        handle: String,
    },
    #[command(about = "Create a bot. The instructions come from stdin")]
    Create(CreateBot),
    #[command(about = "Change a bot's instructions and skills")]
    Edit {
        #[arg(help = "@handle of the bot")]
        handle: String,
        #[arg(help = "Replace the bot's instructions with the text from stdin")]
        #[arg(long)]
        instructions: bool,
        #[arg(help = "Give the bot a skill by slug; repeat for several")]
        #[arg(long = "add-skill", value_name = "SLUG")]
        add_skills: Vec<String>,
        #[arg(help = "Take a skill from the bot by slug; repeat for several")]
        #[arg(long = "remove-skill", value_name = "SLUG")]
        remove_skills: Vec<String>,
        #[arg(
            help = "The bot's new model, as its provider's CLI names it (opencode: provider/model, e.g. opencode-go/kimi-k3). An empty one puts the bot back on the CLI's default"
        )]
        #[arg(long)]
        model: Option<String>,
        #[arg(
            help = "How hard the bot's model works: a level its model takes, e.g. high (a level it doesn't take is refused, with the ones it does; opencode takes none). default puts it back on the CLI's own setting"
        )]
        #[arg(long, value_name = "LEVEL|default")]
        effort: Option<String>,
    },
}

#[derive(Subcommand)]
enum TaskCommand {
    #[command(about = "Create a recurring task. The prompt it sends comes from stdin")]
    Create {
        #[arg(help = "The task's name")]
        #[arg(long)]
        name: String,
        #[arg(help = "@handle of the bot that runs it, in a fresh session each time")]
        #[arg(long)]
        bot: String,
        #[arg(help = "Run every this many days")]
        #[arg(long, value_name = "DAYS")]
        every: u32,
        #[arg(help = "Time of day, HH:MM, in the user's local time")]
        #[arg(long, value_name = "HH:MM")]
        at: Option<String>,
        #[arg(help = "First day, YYYY-MM-DD")]
        #[arg(long, value_name = "YYYY-MM-DD")]
        from: Option<String>,
        #[arg(help = "Create again the task this conversation created, after the user deleted it")]
        #[arg(long)]
        recreate: bool,
    },
    #[command(about = "Change a recurring task; what you leave out stays as it is")]
    Edit {
        #[arg(help = "Name of the task")]
        name: String,
        #[arg(help = "Rename the task")]
        #[arg(long = "name", value_name = "NAME")]
        new_name: Option<String>,
        #[arg(help = "@handle of the bot that runs it")]
        #[arg(long)]
        bot: Option<String>,
        #[arg(help = "Run every this many days")]
        #[arg(long, value_name = "DAYS")]
        every: Option<u32>,
        #[arg(help = "Time of day, HH:MM")]
        #[arg(long, value_name = "HH:MM")]
        at: Option<String>,
        #[arg(help = "First day, YYYY-MM-DD")]
        #[arg(long, value_name = "YYYY-MM-DD")]
        from: Option<String>,
        #[arg(help = "Turn the task on")]
        #[arg(long, conflicts_with = "off")]
        on: bool,
        #[arg(help = "Turn the task off")]
        #[arg(long)]
        off: bool,
        #[arg(help = "Replace the prompt with the text from stdin")]
        #[arg(long)]
        prompt: bool,
    },
    #[command(about = "Delete a recurring task")]
    Delete {
        #[arg(help = "Name of the task")]
        name: String,
    },
}

#[derive(Subcommand)]
enum WorkflowCommand {
    #[command(about = "Show a workflow as text, in the format create and edit read")]
    Show {
        #[arg(help = "Name of the workflow")]
        name: String,
    },
    #[command(
        about = "Start a run of a workflow. The request comes from stdin; the final result arrives as a message"
    )]
    Run {
        #[arg(help = "Name of the workflow")]
        name: String,
        #[arg(help = "Attach a file; repeat for several")]
        #[arg(long = "file", value_name = "PATH")]
        files: Vec<PathBuf>,
    },
    #[command(about = "Create a workflow. Its definition comes from stdin, in the format show prints")]
    Create {
        #[arg(help = "Create again the workflow this conversation created, after the user deleted it")]
        #[arg(long)]
        recreate: bool,
    },
    #[command(about = "Replace a workflow with the definition from stdin; steps keep their place by name")]
    Edit {
        #[arg(help = "Name of the workflow")]
        name: String,
    },
    #[command(about = "Delete a workflow")]
    Delete {
        #[arg(help = "Name of the workflow")]
        name: String,
    },
}

#[derive(Subcommand)]
enum SessionCommand {
    #[command(about = "Show a session: its header and every message it sent or received, oldest first")]
    Show {
        #[arg(help = "The session, as @handle/number")]
        session: String,
    },
    #[command(about = "Archive sessions, with the sessions they opened")]
    Archive {
        #[arg(help = "The sessions, as @handle/number")]
        #[arg(required = true)]
        sessions: Vec<String>,
    },
}

#[derive(Args)]
struct CreateBot {
    #[arg(help = "The bot's display name")]
    #[arg(long)]
    name: String,
    #[arg(help = "The bot's color, e.g. #1a2b3c")]
    #[arg(long)]
    color: String,
    #[arg(help = "The provider CLI: claude, codex, grok, opencode or antigravity")]
    #[arg(long, default_value = "")]
    provider: String,
    #[arg(
        help = "The model, as the provider's CLI names it (opencode: provider/model, e.g. opencode-go/kimi-k3). Leave it out for the CLI's default"
    )]
    #[arg(long)]
    model: Option<String>,
    #[arg(
        help = "How hard the model works: a level the model takes, e.g. high (a level it doesn't take is refused, with the ones it does; opencode takes none). Leave it out for the CLI's own setting"
    )]
    #[arg(long, value_name = "LEVEL|default")]
    effort: Option<String>,
    #[arg(help = "Give the bot a skill by slug; repeat for several")]
    #[arg(long = "skill", value_name = "SLUG")]
    skills: Vec<String>,
    #[arg(help = "Make again the bot this conversation created, after the user deleted it")]
    #[arg(long)]
    recreate: bool,
}

#[derive(Subcommand)]
enum SkillCommand {
    #[command(about = "Copy a skill into a draft folder you can edit")]
    Copy {
        #[arg(help = "Slug of the skill in the library")]
        slug: String,
    },
    #[command(about = "Add a skill folder (with its SKILL.md) to the library")]
    Add {
        #[arg(help = "The skill's folder")]
        folder: PathBuf,
        #[arg(help = "Add again the skill this conversation added, after the user deleted it")]
        #[arg(long)]
        recreate: bool,
    },
    #[command(about = "Replace a skill in the library with the files of a folder")]
    Update {
        #[arg(help = "Slug of the skill in the library")]
        slug: String,
        #[arg(help = "The skill's folder")]
        folder: PathBuf,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("sbot: {}", message.message);
            if message.refused {
                ExitCode::from(3)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

fn cli_session_id() -> Option<String> {
    cli_session_id_from(std::env::var("CODEX_THREAD_ID").ok())
}

#[derive(Subcommand)]
enum OrchestrationCommand {
    // Retired with the earlier Development pack's coordinator, which still calls it from `init`: the app answers with
    // a refusal that says why. Hidden, and forwarded so that coordinator reads it rather than a usage error.
    #[command(hide = true)]
    Track {
        #[arg(long = "state")]
        state_path: String,
    },
    #[command(about = "Read current project executor configuration without changing it")]
    Catalog,
    #[command(about = "Inspect whether an operation key was applied in this conversation")]
    Lookup {
        #[arg(long)]
        key: String,
    },
    #[command(about = "Start a task graph from JSON on stdin")]
    Start {
        #[arg(long)]
        key: String,
    },
    #[command(about = "Read a process, its current revision and task results")]
    Show { id: String },
    #[command(about = "Apply an explicit user's task plan/start/review decision using JSON on stdin")]
    Control {
        id: String,
        #[arg(long)]
        revision: i64,
    },
    #[command(about = "Review results and add/replace pending tasks using JSON on stdin")]
    Update {
        id: String,
        #[arg(long)]
        revision: i64,
        #[arg(long)]
        key: String,
    },
    #[command(about = "Deliver the final combined report from stdin after all tasks are resolved")]
    Finish {
        #[arg(long, value_name = "PATH")]
        receipt: Option<PathBuf>,
        id: String,
        #[arg(long)]
        revision: i64,
        #[arg(long = "file")]
        files: Vec<PathBuf>,
    },
    #[command(about = "Cancel a process or one task at the user's request")]
    Cancel {
        id: String,
        #[arg(long)]
        task: Option<String>,
    },
}

fn cli_session_id_from(value: Option<String>) -> Option<String> {
    let value = value?;
    let id = value.trim();
    (!id.is_empty()).then(|| id.to_string())
}

// Exit 3 identifies a definitive application refusal; transport/local errors
// remain exit 1. Callers must never treat a timeout as proof of non-application.
struct CliError {
    message: String,
    refused: bool,
}
impl From<String> for CliError {
    fn from(message: String) -> Self {
        Self { message, refused: false }
    }
}
fn run(cli: Cli) -> Result<String, CliError> {
    let pane_id = std::env::var("HERDR_PANE_ID")
        .map_err(|_| "not running inside a Sonata bot (HERDR_PANE_ID is not set)".to_string())?;
    let socket =
        std::env::var("SBOT_SOCKET").map_err(|_| "Sonata is not running (SBOT_SOCKET is not set)".to_string())?;
    let command = match cli.command {
        Command::Orchestration { command } => match command {
            OrchestrationCommand::Track { state_path } => BridgeCommand::OrchestrationTrack { state_path },
            OrchestrationCommand::Catalog => BridgeCommand::OrchestrationCatalog,
            OrchestrationCommand::Lookup { key } => BridgeCommand::OrchestrationLookup { key },
            OrchestrationCommand::Start { key } => BridgeCommand::OrchestrationStart { key, body: read_body()? },
            OrchestrationCommand::Show { id } => BridgeCommand::OrchestrationShow { id },
            OrchestrationCommand::Control { id, revision } => {
                BridgeCommand::OrchestrationControl { id, revision, body: read_body()? }
            }
            OrchestrationCommand::Update { id, revision, key } => {
                BridgeCommand::OrchestrationUpdate { id, revision, key, body: read_body()? }
            }
            OrchestrationCommand::Finish { id, revision, files, receipt } => BridgeCommand::OrchestrationFinish {
                receipt: read_receipt(receipt)?,
                id,
                revision,
                files: absolute(files)?,
                body: read_body()?,
            },
            OrchestrationCommand::Cancel { id, task } => BridgeCommand::OrchestrationCancel { id, task },
        },
        Command::Board { command: BoardCommand::Propose { workflow, title, why, review, files } } => {
            BridgeCommand::OrchestrationPropose {
                workflow,
                title,
                why,
                files: absolute(files)?,
                body: read_body()?,
                review: review.map(ReviewDepth::from),
            }
        }
        Command::Onboarding { command: OnboardingCommand::Propose { generation } } => {
            BridgeCommand::OnboardingPropose { generation, body: read_body()? }
        }
        Command::Reply { files } => BridgeCommand::Reply { files: absolute(files)?, body: read_body()? },
        Command::Send { to, files } => BridgeCommand::Send { to, files: absolute(files)?, body: read_body()? },
        Command::Bots => BridgeCommand::Bots,
        Command::Ask { files, options } => BridgeCommand::Ask { files: absolute(files)?, body: read_body()?, options },
        Command::Result { files, outcome, receipt, verdict, decision, options, lesson } => BridgeCommand::Result {
            receipt: read_receipt(receipt)?,
            files: absolute(files)?,
            body: read_body()?,
            outcome,
            verdict: verdict.map(Verdict::from),
            decision: decision.map(|question| DecisionRequest { question, options }),
            lesson,
        },
        Command::Problem { text } => BridgeCommand::Problem { text },
        Command::Bot { command } => bot_command(command, read_body)?,
        Command::Tasks => BridgeCommand::Tasks,
        Command::Task { command: TaskCommand::Create { name, bot, every, at, from, recreate } } => {
            BridgeCommand::TaskCreate { name, bot, every, at, from, prompt: read_body()?, recreate }
        }
        Command::Task { command: TaskCommand::Edit { name, new_name, bot, every, at, from, on, off, prompt } } => {
            BridgeCommand::TaskEdit {
                task: name,
                name: new_name,
                bot,
                every,
                at,
                from,
                enabled: if on {
                    Some(true)
                } else if off {
                    Some(false)
                } else {
                    None
                },
                prompt: if prompt { Some(read_body()?) } else { None },
            }
        }
        Command::Task { command: TaskCommand::Delete { name } } => BridgeCommand::TaskDelete { task: name },
        Command::Workflows => BridgeCommand::Workflows,
        Command::Workflow { command: WorkflowCommand::Show { name } } => BridgeCommand::WorkflowShow { name },
        Command::Workflow { command: WorkflowCommand::Run { name, files } } => {
            BridgeCommand::WorkflowRun { name, files: absolute(files)?, body: read_body()? }
        }
        Command::Workflow { command: WorkflowCommand::Create { recreate } } => {
            BridgeCommand::WorkflowCreate { definition: read_body()?, recreate }
        }
        Command::Workflow { command: WorkflowCommand::Edit { name } } => {
            BridgeCommand::WorkflowEdit { name, definition: read_body()? }
        }
        Command::Workflow { command: WorkflowCommand::Delete { name } } => BridgeCommand::WorkflowDelete { name },
        Command::Sessions { archived, all } => BridgeCommand::Sessions { archived, all },
        Command::Session { command: SessionCommand::Show { session } } => BridgeCommand::SessionShow { session },
        Command::Session { command: SessionCommand::Archive { sessions } } => {
            BridgeCommand::SessionArchive { sessions }
        }
        Command::Skills => BridgeCommand::Skills,
        Command::Skill { command: SkillCommand::Copy { slug } } => BridgeCommand::SkillCopy { slug },
        Command::Skill { command: SkillCommand::Add { folder, recreate } } => {
            let folder = std::path::absolute(&folder)
                .map_err(|e| format!("cannot resolve {}: {e}", folder.display()))?
                .to_string_lossy()
                .into_owned();
            BridgeCommand::SkillAdd { folder, recreate }
        }
        Command::Skill { command: SkillCommand::Update { slug, folder } } => {
            let folder = std::path::absolute(&folder)
                .map_err(|e| format!("cannot resolve {}: {e}", folder.display()))?
                .to_string_lossy()
                .into_owned();
            BridgeCommand::SkillUpdate { slug, folder }
        }
    };
    let (is_ask, is_result, is_skill_add) = match &command {
        BridgeCommand::Ask { .. } => (true, false, false),
        BridgeCommand::Result { .. } => (false, true, false),
        BridgeCommand::SkillAdd { .. } => (false, false, true),
        _ => (false, false, false),
    };
    let response = call(
        &socket,
        &BridgeRequest { v: command.protocol_version(), pane_id, cli_session_id: cli_session_id(), command },
    )?;
    if let Some(error) = response.error {
        return Err(CliError { message: error.message, refused: true });
    }
    if let Some(output) = response.output {
        return Ok(output);
    }
    if let Some(bots) = response.bots {
        return Ok(format_bots(&bots));
    }
    if let Some(bot) = response.bot {
        return Ok(format_bot_detail(&bot));
    }
    if let Some(skills) = response.skills {
        return Ok(format_skills(&skills, response.drafts_dir.as_deref()));
    }
    if let Some(draft) = response.draft {
        return Ok(if draft.resumed {
            format!("draft already at {} (resumed, not overwritten)", draft.path)
        } else {
            format!("draft at {}", draft.path)
        });
    }
    if let Some(created) = response.created {
        let n = created.name;
        return Ok(match (is_skill_add, created.already) {
            (true, false) => format!("added skill {n}"),
            (true, true) => format!("skill {n} was already added"),
            (false, false) => format!("created @{n}"),
            (false, true) => format!("@{n} was already created"),
        });
    }
    if is_ask {
        if let Some(id) = &response.message_id {
            return Ok(format!(
                "asked the user (message {id}); end your turn, the answer arrives as your next message"
            ));
        }
    }
    if is_result {
        if let (Some(id), Some(to)) = (&response.message_id, &response.to) {
            return Ok(format!("result sent to {to} (message {id})"));
        }
    }
    Ok(match (response.message_id, response.to) {
        (Some(id), Some(to)) if to == "user" => format!("sent to user (message {id})"),
        (Some(id), Some(to)) => format!("queued for {to} (message {id})"),
        (Some(id), None) => format!("sent (message {id})"),
        (None, _) => "ok".to_string(),
    })
}

fn absolute(files: Vec<PathBuf>) -> Result<Vec<String>, String> {
    files
        .into_iter()
        .map(|f| {
            std::path::absolute(&f)
                .map(|p| p.to_string_lossy().into_owned())
                .map_err(|e| format!("cannot resolve {}: {e}", f.display()))
        })
        .collect()
}

fn format_bots(bots: &[BotSummary]) -> String {
    if bots.is_empty() {
        return "You have no teammates yet.".to_string();
    }
    bots.iter()
        .map(|b| {
            let mut line = format!("@{} ({}) · {} · {}", b.handle, b.display_name, b.provider, b.status);
            if !b.role.is_empty() {
                line.push_str(" — ");
                line.push_str(&b.role);
            }
            if b.waiting_for_user {
                line.push_str(" · waiting for the user");
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn bot_command(command: BotCommand, body: impl FnOnce() -> Result<String, String>) -> Result<BridgeCommand, String> {
    Ok(match command {
        BotCommand::Show { handle } => BridgeCommand::BotShow { handle },
        BotCommand::Create(c) => BridgeCommand::BotCreate {
            name: c.name,
            color: c.color,
            provider: c.provider,
            skills: c.skills,
            instructions: body()?,
            recreate: c.recreate,
            model: c.model,
            effort: c.effort,
        },
        BotCommand::Edit { handle, instructions, add_skills, remove_skills, model, effort } => BridgeCommand::BotEdit {
            handle,
            instructions: if instructions { Some(body()?) } else { None },
            add_skills,
            remove_skills,
            model,
            effort,
        },
    })
}

fn format_bot_detail(bot: &BotDetail) -> String {
    let mut out = format!("@{} ({}) · {} · {}", bot.handle, bot.display_name, bot.provider, bot.status);
    if let Some(model) = &bot.model {
        out.push_str(&format!("\nModel: {model}"));
    }
    if let Some(effort) = &bot.effort {
        out.push_str(&format!("\nEffort: {effort}"));
    }
    out.push_str(&format!("\nRole: {}\nSkills:", bot.role));
    if bot.skills.is_empty() {
        out.push_str(" none");
    }
    for s in &bot.skills {
        out.push_str(&format!("\n- {} ({}): {}", s.slug, s.name, s.description));
    }
    out.push_str("\nInstructions:\n");
    out.push_str(&bot.instructions);
    out
}

fn format_skills(skills: &[SkillSummary], drafts_dir: Option<&str>) -> String {
    let mut out = if skills.is_empty() {
        "The library has no skills.".to_string()
    } else {
        skills
            .iter()
            .map(|s| {
                let used = if s.used_by.is_empty() {
                    "unused".to_string()
                } else {
                    format!("used by {}", s.used_by.iter().map(|h| format!("@{h}")).collect::<Vec<_>>().join(", "))
                };
                format!("{} — {}: {} · {used}", s.slug, s.name, s.description)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    if let Some(dir) = drafts_dir {
        out.push_str(&format!("\nDrafts for this conversation go in {dir}/<name>/."));
    }
    out
}

fn read_body() -> Result<String, String> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err(STDIN_HINT.to_string());
    }
    let mut body = String::new();
    stdin.lock().read_to_string(&mut body).map_err(|e| format!("could not read stdin: {e}"))?;
    if body.trim().is_empty() {
        return Err(format!("the message is empty; {STDIN_HINT}"));
    }
    Ok(body)
}

fn call(socket: &str, request: &BridgeRequest) -> Result<BridgeResponse, String> {
    let mut stream = UnixStream::connect(socket)
        .map_err(|e| format!("Sonata is not running (could not connect to its socket: {e})"))?;
    stream.set_read_timeout(Some(ANSWER_TIMEOUT)).map_err(|e| e.to_string())?;
    stream.set_write_timeout(Some(ANSWER_TIMEOUT)).map_err(|e| e.to_string())?;
    let mut line = serde_json::to_vec(request).map_err(|e| e.to_string())?;
    line.push(b'\n');
    stream.write_all(&line).map_err(|e| format!("could not send the message: {e}"))?;
    let mut response = String::new();
    let read = BufReader::new(stream).read_line(&mut response).map_err(|e| format!("Sonata did not answer: {e}"))?;
    if read == 0 {
        return Err("Sonata closed the connection without answering; try again".to_string());
    }
    serde_json::from_str(&response).map_err(|e| format!("unexpected answer from Sonata: {e}"))
}

#[cfg(test)]
mod tests {
    use super::{bot_command, cli_session_id_from, format_bot_detail, format_skills, Cli, Command};
    use bridge_proto::{BotDetail, BridgeCommand, SkillSummary};
    use clap::Parser;

    #[test]
    fn onboarding_proposals_require_an_explicit_generation_id() {
        let cli = Cli::try_parse_from(["sbot", "onboarding", "propose", "--generation", "generation-1"]).unwrap();
        assert!(matches!(cli.command, Command::Onboarding {
            command: super::OnboardingCommand::Propose { generation }
        } if generation == "generation-1"));
        assert!(Cli::try_parse_from(["sbot", "onboarding", "propose"]).is_err());
    }

    fn bot_request(args: &[&str]) -> BridgeCommand {
        let cli = Cli::try_parse_from(std::iter::once("sbot").chain(args.iter().copied())).unwrap();
        let Command::Bot { command } = cli.command else { panic!("not a bot command: {args:?}") };
        bot_command(command, || Ok("Role.".to_string())).unwrap()
    }

    #[test]
    fn bot_create_and_edit_pass_the_model() {
        let create = ["bot", "create", "--name", "Scout", "--color", "#123456", "--provider", "opencode"];
        let with_model = [&create[..], &["--model", "opencode-go/kimi-k3"]].concat();
        assert_eq!(
            bot_request(&with_model),
            BridgeCommand::BotCreate {
                name: "Scout".into(),
                color: "#123456".into(),
                provider: "opencode".into(),
                skills: vec![],
                instructions: "Role.".into(),
                recreate: false,
                model: Some("opencode-go/kimi-k3".into()),
                effort: None,
            }
        );
        assert!(matches!(bot_request(&create), BridgeCommand::BotCreate { model: None, .. }));
        let cleared = bot_request(&["bot", "edit", "@scout", "--model", ""]);
        assert_eq!(
            cleared,
            BridgeCommand::BotEdit {
                handle: "@scout".into(),
                instructions: None,
                add_skills: vec![],
                remove_skills: vec![],
                model: Some(String::new()),
                effort: None,
            }
        );
        assert!(matches!(bot_request(&["bot", "edit", "@scout"]), BridgeCommand::BotEdit { model: None, .. }));
    }

    #[test]
    fn bot_create_and_edit_pass_the_effort() {
        let create = ["bot", "create", "--name", "Scout", "--color", "#123456", "--provider", "codex"];
        let with_effort = [&create[..], &["--effort", "high"]].concat();
        assert!(matches!(
            bot_request(&with_effort),
            BridgeCommand::BotCreate { effort: Some(effort), model: None, .. } if effort == "high"
        ));
        assert!(matches!(bot_request(&create), BridgeCommand::BotCreate { effort: None, .. }));
        assert!(matches!(
            bot_request(&["bot", "edit", "@scout", "--effort", "default"]),
            BridgeCommand::BotEdit { effort: Some(effort), model: None, .. } if effort == "default"
        ));
        assert!(matches!(bot_request(&["bot", "edit", "@scout"]), BridgeCommand::BotEdit { effort: None, .. }));
    }

    #[test]
    fn a_bot_detail_names_its_model() {
        let detail = BotDetail {
            handle: "scout".into(),
            display_name: "Scout".into(),
            provider: "opencode".into(),
            status: "idle".into(),
            role: "Scouts.".into(),
            instructions: "Scouts.".into(),
            skills: vec![],
            model: Some("opencode-go/kimi-k3".into()),
            effort: None,
        };
        assert_eq!(
            format_bot_detail(&detail),
            "@scout (Scout) · opencode · idle\nModel: opencode-go/kimi-k3\nRole: Scouts.\nSkills: none\nInstructions:\nScouts."
        );
    }

    #[test]
    fn a_bot_detail_names_its_effort() {
        let detail = BotDetail {
            handle: "scout".into(),
            display_name: "Scout".into(),
            provider: "codex".into(),
            status: "idle".into(),
            role: "Scouts.".into(),
            instructions: "Scouts.".into(),
            skills: vec![],
            model: None,
            effort: Some("xhigh".into()),
        };
        assert_eq!(
            format_bot_detail(&detail),
            "@scout (Scout) · codex · idle\nEffort: xhigh\nRole: Scouts.\nSkills: none\nInstructions:\nScouts."
        );
    }

    #[test]
    fn a_bot_detail_shows_role_skills_and_instructions() {
        let detail = BotDetail {
            handle: "plan".into(),
            display_name: "Plan".into(),
            provider: "claude".into(),
            status: "idle".into(),
            role: "Plans.".into(),
            instructions: "Plans.\n\nMore.".into(),
            model: None,
            effort: None,
            skills: vec![SkillSummary {
                slug: "sonata".into(),
                name: "sonata".into(),
                description: "Sonata work.".into(),
                used_by: vec![],
            }],
        };
        assert_eq!(
            format_bot_detail(&detail),
            "@plan (Plan) · claude · idle\nRole: Plans.\nSkills:\n- sonata (sonata): Sonata work.\nInstructions:\nPlans.\n\nMore."
        );
    }

    #[test]
    fn skills_list_who_uses_them() {
        let skills = [
            SkillSummary {
                slug: "sonata-plan".into(),
                name: "sonata-plan".into(),
                description: "Plans.".into(),
                used_by: vec!["plan".into()],
            },
            SkillSummary { slug: "seo".into(), name: "SEO".into(), description: "SEO.".into(), used_by: vec![] },
        ];
        assert_eq!(
            format_skills(&skills, None),
            "sonata-plan — sonata-plan: Plans. · used by @plan\nseo — SEO: SEO. · unused"
        );
        assert_eq!(format_skills(&[], None), "The library has no skills.");
    }

    #[test]
    fn skills_end_with_where_this_conversations_drafts_go() {
        let skills =
            [SkillSummary { slug: "seo".into(), name: "SEO".into(), description: "SEO.".into(), used_by: vec![] }];
        assert_eq!(
            format_skills(&skills, Some("/bots/master/skill-drafts/session-1")),
            "seo — SEO: SEO. · unused\nDrafts for this conversation go in /bots/master/skill-drafts/session-1/<name>/."
        );
    }

    #[test]
    fn a_problem_is_one_argument_and_its_help_names_the_limit_and_what_to_leave_out() {
        let cli = Cli::try_parse_from(["sbot", "problem", "`npm` is not installed."]).unwrap();
        assert!(matches!(cli.command, Command::Problem { text } if text == "`npm` is not installed."));
        assert!(Cli::try_parse_from(["sbot", "problem"]).is_err(), "the text is required");
        let mut command = <Cli as clap::CommandFactory>::command();
        let help = command.find_subcommand_mut("problem").unwrap().render_long_help().to_string();
        assert!(help.contains(&format!("at most {} characters", bridge_proto::PROBLEM_MAX)), "{help}");
        assert!(help.contains("Never include a secret value or a file's contents"), "{help}");
        assert!(help.contains("nobody answers it, and your turn goes on"), "{help}");
    }

    #[test]
    fn a_blank_cli_session_id_is_never_sent() {
        assert_eq!(cli_session_id_from(None), None);
        assert_eq!(cli_session_id_from(Some(String::new())), None);
        assert_eq!(cli_session_id_from(Some("  ".into())), None);
        assert_eq!(cli_session_id_from(Some(" id ".into())), Some("id".into()));
    }
}

fn read_receipt(path: Option<PathBuf>) -> Result<Option<bridge_proto::receipt::Receipt>, String> {
    path.map(|path| {
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut receipt: bridge_proto::receipt::Receipt =
            serde_json::from_slice(&bytes).map_err(|e| format!("Invalid receipt: {e}"))?;
        receipt.validate()?;
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let resolve = |reference: &mut String| {
            if !bridge_proto::receipt::external(reference) {
                *reference = cwd.join(&*reference).to_string_lossy().into_owned();
            }
        };
        for spec in &mut receipt.specs {
            resolve(&mut spec.file);
        }
        for reference in receipt
            .checks
            .iter_mut()
            .flat_map(|c| &mut c.evidence)
            .chain(receipt.coverage.iter_mut().flat_map(|c| &mut c.evidence))
        {
            resolve(reference);
        }
        if let Some(q) = &mut receipt.quality {
            for reference in q
                .scenarios
                .iter_mut()
                .flat_map(|s| &mut s.evidence)
                .chain(q.findings.iter_mut().flat_map(|f| &mut f.evidence))
                .chain(q.responses.iter_mut().flat_map(|r| &mut r.evidence))
            {
                resolve(reference);
            }
        }
        Ok(receipt)
    })
    .transpose()
}
