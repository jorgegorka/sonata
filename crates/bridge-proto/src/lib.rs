use serde::{Deserialize, Serialize};

pub mod receipt;

pub const PROTOCOL_VERSION: u32 = 1;
pub const RECEIPT_PROTOCOL_VERSION: u32 = 2;
/// A result that reports a workflow step's verdict, asks the user a decision or proposes a lesson. An older app must
/// refuse it rather than drop any of them.
pub const GATES_PROTOCOL_VERSION: u32 = 3;
/// A result that carries a version 2 receipt, which may leave its candidate out. An older app must refuse it
/// rather than misread it. Also the protocol of the commands added with it, such as `OrchestrationPropose`.
pub const RECEIPT_V2_PROTOCOL_VERSION: u32 = 4;
pub const RECEIPT_V3_PROTOCOL_VERSION: u32 = 5;

impl BridgeCommand {
    /// The oldest protocol that reads all this command carries: the newest of what each of its parts needs.
    pub fn protocol_version(&self) -> u32 {
        let own = match self {
            Self::Result { verdict: Some(_), .. }
            | Self::Result { decision: Some(_), .. }
            | Self::Result { lesson: Some(_), .. } => GATES_PROTOCOL_VERSION,
            Self::OrchestrationCatalog | Self::OrchestrationTrack { .. } | Self::OrchestrationLookup { .. } => {
                RECEIPT_PROTOCOL_VERSION
            }
            Self::OrchestrationPropose { .. } => RECEIPT_V2_PROTOCOL_VERSION,
            _ => PROTOCOL_VERSION,
        };
        let receipt = match self {
            Self::Result { receipt: Some(receipt), .. } | Self::OrchestrationFinish { receipt: Some(receipt), .. } => {
                match receipt.version {
                    1 => RECEIPT_PROTOCOL_VERSION,
                    2 => RECEIPT_V2_PROTOCOL_VERSION,
                    _ => RECEIPT_V3_PROTOCOL_VERSION,
                }
            }
            _ => PROTOCOL_VERSION,
        };
        own.max(receipt)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeRequest {
    pub v: u32,
    pub pane_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_session_id: Option<String>,
    #[serde(flatten)]
    pub command: BridgeCommand,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum BridgeCommand {
    OrchestrationCatalog,
    OrchestrationTrack {
        state_path: String,
    },
    OrchestrationLookup {
        key: String,
    },
    OrchestrationStart {
        key: String,
        body: String,
    },
    OrchestrationShow {
        id: String,
    },
    OrchestrationUpdate {
        id: String,
        revision: i64,
        key: String,
        body: String,
    },
    /// User-directed controls for an approved delivery task plan. JSON action on stdin.
    OrchestrationControl {
        id: String,
        revision: i64,
        body: String,
    },
    OrchestrationFinish {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        receipt: Option<receipt::Receipt>,
        id: String,
        revision: i64,
        body: String,
        #[serde(default)]
        files: Vec<String>,
    },
    OrchestrationCancel {
        id: String,
        #[serde(default)]
        task: Option<String>,
    },
    /// Suggests a board task to the user, as a card in the caller's chat: `body` is the request the task would
    /// carry. The user reviews it and creates the task, or not.
    OrchestrationPropose {
        workflow: String,
        title: String,
        why: String,
        body: String,
        #[serde(default)]
        files: Vec<String>,
        /// The review the bot suggests for the task; the user decides when they create it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        review: Option<ReviewDepth>,
    },
    OnboardingPropose {
        generation: String,
        body: String,
    },
    Reply {
        body: String,
        #[serde(default)]
        files: Vec<String>,
    },
    Send {
        to: String,
        body: String,
        #[serde(default)]
        files: Vec<String>,
    },
    Bots,
    Ask {
        body: String,
        #[serde(default)]
        files: Vec<String>,
        #[serde(default)]
        options: Vec<String>,
    },
    Result {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        receipt: Option<receipt::Receipt>,
        body: String,
        #[serde(default)]
        files: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        verdict: Option<receipt::Verdict>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decision: Option<DecisionRequest>,
        /// What a review that passed after changes it asked for taught, in one line, for the user to keep for later
        /// work. Only a loop's review step that keeps lessons may send one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lesson: Option<String>,
    },
    BotShow {
        handle: String,
    },
    Skills,
    SkillCopy {
        slug: String,
    },
    SkillAdd {
        folder: String,
        #[serde(default)]
        recreate: bool,
    },
    BotCreate {
        name: String,
        color: String,
        #[serde(default)]
        provider: String,
        #[serde(default)]
        skills: Vec<String>,
        instructions: String,
        #[serde(default)]
        recreate: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
    Tasks,
    TaskCreate {
        name: String,
        bot: String,
        every: u32,
        #[serde(default)]
        at: Option<String>,
        #[serde(default)]
        from: Option<String>,
        prompt: String,
        #[serde(default)]
        recreate: bool,
    },
    TaskEdit {
        task: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        bot: Option<String>,
        #[serde(default)]
        every: Option<u32>,
        #[serde(default)]
        at: Option<String>,
        #[serde(default)]
        from: Option<String>,
        #[serde(default)]
        enabled: Option<bool>,
        #[serde(default)]
        prompt: Option<String>,
    },
    TaskDelete {
        task: String,
    },
    Sessions {
        #[serde(default)]
        archived: bool,
        #[serde(default)]
        all: bool,
    },
    SessionShow {
        session: String,
    },
    SessionArchive {
        sessions: Vec<String>,
    },
    SkillUpdate {
        slug: String,
        folder: String,
    },
    BotEdit {
        handle: String,
        #[serde(default)]
        instructions: Option<String>,
        #[serde(default)]
        add_skills: Vec<String>,
        #[serde(default)]
        remove_skills: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
    Workflows,
    WorkflowShow {
        name: String,
    },
    WorkflowRun {
        name: String,
        body: String,
        #[serde(default)]
        files: Vec<String>,
    },
    WorkflowCreate {
        definition: String,
        #[serde(default)]
        recreate: bool,
    },
    WorkflowEdit {
        name: String,
        definition: String,
    },
    WorkflowDelete {
        name: String,
    },
    /// Reports what is broken in the bot's environment, for the user to see later. Nobody answers it: it never ends
    /// the bot's turn or stops a run. At most `PROBLEM_MAX` characters.
    Problem {
        text: String,
    },
}

/// The most characters a problem `sbot problem` reports takes.
pub const PROBLEM_MAX: usize = 500;

/// How much review a suggested task needs: none, where the writer's own test run stands in for the review, or one
/// reviewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewDepth {
    None,
    One,
}

/// A product question only the user can settle, asked with a workflow step's result: the run waits for the
/// answer, one of `options` or the user's own words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionRequest {
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NotABot,
    AppNotRunning,
    UnknownRecipient,
    SelfSend,
    NothingToReplyTo,
    EmptyBody,
    FileNotFound,
    FileTooLarge,
    ChainLimitReached,
    UnsupportedVersion,
    NotImplemented,
    NotAllowed,
    NoOpenRequest,
    CreatedDifferently,
    CreatedThenDeleted,
    BadRequest,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeError {
    pub code: ErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotSummary {
    pub handle: String,
    pub display_name: String,
    pub provider: String,
    pub status: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting_for_user: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillSummary {
    pub slug: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub used_by: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotDetail {
    pub handle: String,
    pub display_name: String,
    pub provider: String,
    pub status: String,
    pub role: String,
    pub instructions: String,
    pub skills: Vec<SkillSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub path: String,
    pub resumed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Created {
    pub name: String,
    pub already: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeResponse {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bots: Option<Vec<BotSummary>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<BotDetail>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<SkillSummary>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drafts_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<Draft>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<Created>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<BridgeError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

impl BridgeResponse {
    fn empty() -> Self {
        Self {
            ok: true,
            message_id: None,
            to: None,
            bots: None,
            bot: None,
            skills: None,
            drafts_dir: None,
            draft: None,
            created: None,
            error: None,
            output: None,
        }
    }

    pub fn sent(message_id: impl Into<String>, to: impl Into<String>) -> Self {
        Self { message_id: Some(message_id.into()), to: Some(to.into()), ..Self::empty() }
    }

    pub fn bots(list: Vec<BotSummary>) -> Self {
        Self { bots: Some(list), ..Self::empty() }
    }

    pub fn bot(detail: BotDetail) -> Self {
        Self { bot: Some(detail), ..Self::empty() }
    }

    pub fn skills(list: Vec<SkillSummary>, drafts_dir: impl Into<String>) -> Self {
        Self { skills: Some(list), drafts_dir: Some(drafts_dir.into()), ..Self::empty() }
    }

    pub fn draft(path: impl Into<String>, resumed: bool) -> Self {
        Self { draft: Some(Draft { path: path.into(), resumed }), ..Self::empty() }
    }

    pub fn created(name: impl Into<String>, already: bool) -> Self {
        Self { created: Some(Created { name: name.into(), already }), ..Self::empty() }
    }

    pub fn output(text: impl Into<String>) -> Self {
        Self { output: Some(text.into()), ..Self::empty() }
    }

    pub fn error(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { ok: false, error: Some(BridgeError { code, message: message.into() }), ..Self::empty() }
    }
}
