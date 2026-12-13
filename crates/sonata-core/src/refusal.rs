use serde_json::{json, Value};

use crate::attachments::AttachmentError;
use crate::model::DeliveryRole;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Refusal {
    #[error("display name is required")]
    NameRequired,
    #[error("provider {0} is not available yet")]
    ProviderUnavailable(String),
    #[error("OpenCode models are written provider/model, not {0}")]
    ModelFormat(String),
    /// `model`: the model whose own levels `levels` are, from its tool's list of models; none: the tool's levels.
    #[error(
        "{} has no effort level {effort}: use {levels}, or default for the CLI's own setting",
        .model.as_deref().unwrap_or(.provider.as_str())
    )]
    EffortUnknown { provider: String, model: Option<String>, effort: String, levels: String },
    /// `model`: the model that takes no level, by its tool's list of models; none: the tool has no effort setting.
    #[error("{} has no effort setting: leave it at default", .model.as_deref().unwrap_or(.provider.as_str()))]
    EffortNotOffered { provider: String, model: Option<String> },
    #[error("message is empty")]
    MessageEmpty,
    #[error(transparent)]
    Attachment(#[from] AttachmentError),
    #[error("bot {0} not found")]
    BotNotFound(String),
    #[error("session {0} not found")]
    SessionNotFound(String),
    #[error("the session is starting")]
    SessionStarting,
    #[error("session {0} is archived")]
    SessionArchived(String),
    #[error("message {0} not found")]
    MessageNotFound(String),
    #[error("attachment {index} of message {message} not found")]
    AttachmentNotFound { message: String, index: usize },
    #[error("the message is already being delivered")]
    AlreadyDelivering,
    #[error("only a queued message can be cancelled")]
    NotQueued,
    #[error("only an interrupted message can be retried")]
    NotInterrupted,
    #[error("the bot is not working on a message")]
    NotWorking,
    #[error("could not stop the bot: {0}")]
    StopFailed(String),
    #[error("the bot is not waiting for an answer")]
    NotWaiting,
    #[error("the bot is not running")]
    NotRunning,
    #[error("could not send the answer: {0}")]
    AnswerFailed(String),
    #[error("could not read the bot's terminal: {0}")]
    SnapshotFailed(String),
    #[error("the bot is starting; try again in a moment")]
    BotStarting,
    #[error("database was created by a newer version of Sonata")]
    DatabaseTooNew,
    #[error("the hop limit must be from {min} to {max}")]
    HopLimitRange { min: i64, max: i64 },
    #[error("the bots folder can only be chosen before the first bot exists")]
    BotsFolderLocked,
    #[error("{0} is not a folder Sonata can use")]
    BadFolder(String),
    #[error("the bot's folder {0} leads outside the bots folder")]
    BotFolderOutside(String),
    #[error("the skill needs a name")]
    SkillNameRequired,
    #[error("the skill needs a description")]
    SkillDescriptionRequired,
    #[error("skill {0} not found")]
    SkillNotFound(String),
    #[error("the skill is used by {}", .0.join(", "))]
    SkillInUse(Vec<String>),
    #[error("{0} has no SKILL.md")]
    SkillNoFile(String),
    #[error("SKILL.md frontmatter: {0}")]
    SkillBadFrontmatter(String),
    #[error("the skill folder is over {mb} MB")]
    SkillTooLarge { mb: u64 },
    #[error("the task needs a name")]
    TaskNameRequired,
    #[error("the task name is longer than {max} characters")]
    TaskNameTooLong { max: usize },
    #[error("there is already a task named {0}")]
    TaskNameTaken(String),
    #[error("the task needs a prompt")]
    TaskPromptRequired,
    #[error("a task repeats every {min} to {max} days")]
    TaskEveryRange { min: u32, max: u32 },
    #[error("{0} is not a time of day")]
    TaskTimeInvalid(String),
    #[error("{0} is not a date")]
    TaskStartInvalid(String),
    #[error("task {0} not found")]
    TaskNotFound(String),
    #[error("the workflow needs a name")]
    WorkflowNameRequired,
    #[error("the workflow name is longer than {max} characters")]
    WorkflowNameTooLong { max: usize },
    #[error("there is already a workflow named {0}")]
    WorkflowNameTaken(String),
    #[error("the workflow's \"when to use\" is longer than {max} characters")]
    WorkflowWhenTooLong { max: usize },
    #[error("the workflow has no steps")]
    WorkflowNoSteps,
    #[error("a workflow has at most {max} steps")]
    WorkflowTooManySteps { max: usize },
    #[error("a step needs a name")]
    WorkflowStepNameRequired,
    #[error("the name of step {step} is longer than {max} characters")]
    WorkflowStepNameTooLong { step: String, max: usize },
    #[error("a step cannot be named Done")]
    WorkflowStepNameReserved,
    #[error("there is already a step named {0}")]
    WorkflowStepNameTaken(String),
    #[error("step {step} has no bot")]
    WorkflowStepNoBot { step: String },
    #[error("step {step} has no instructions")]
    WorkflowStepInstructionsRequired { step: String },
    #[error("the workflow does not say where it starts")]
    WorkflowNoStart,
    #[error("an arrow out of step {step} points nowhere")]
    WorkflowArrowTarget { step: String },
    #[error("every arrow out of step {step} needs an outcome")]
    WorkflowOutcomeRequired { step: String },
    #[error("an outcome of step {step} is longer than {max} characters")]
    WorkflowOutcomeTooLong { step: String, max: usize },
    #[error("an outcome of step {step} has more than one line")]
    WorkflowOutcomeLine { step: String },
    #[error("step {step} has the outcome {outcome} twice")]
    WorkflowOutcomeTaken { step: String, outcome: String },
    #[error("step {step} has more than {max} arrows")]
    WorkflowTooManyArrows { step: String, max: usize },
    #[error("step {step} cannot be reached from the start")]
    WorkflowUnreachable { step: String },
    #[error("the workflow definition is malformed")]
    WorkflowBadDefinition,
    #[error("a workflow cannot start with an approval")]
    WorkflowApprovalStart,
    #[error("approval step {step} needs an approved and a changes requested arrow")]
    WorkflowApprovalArrows { step: String },
    #[error("changes requested in step {step} must go back to a step, not to Done")]
    WorkflowApprovalToDone { step: String },
    #[error("the arrow {outcome} of step {step} is not a verdict")]
    WorkflowVerdictArrow { step: String, outcome: String },
    #[error("step {step} reviews a step that is not a bot step of this workflow")]
    WorkflowReviewTarget { step: String },
    #[error("review step {step} needs a passed arrow and a changes needed arrow back to {maker}")]
    WorkflowReviewArrows { step: String, maker: String },
    #[error("step {step} can allow 1 to {max} review rounds")]
    WorkflowReviewRounds { step: String, max: u32 },
    #[error("step {step} names a step to differ from that is not another bot step of this workflow")]
    WorkflowIndependentTarget { step: String },
    /// Advice on a step that should use another AI company than a step it names (`gates::company_advice`). Nothing
    /// is refused on it.
    #[error("the AI company of @{bot} (step {step}) is unknown")]
    WorkflowVendorUnknown { step: String, bot: String },
    /// Advice, as `WorkflowVendorUnknown`: nothing is refused on it.
    #[error("{step} and {other} should use different AI companies, but both use {vendor}")]
    WorkflowSameVendor { step: String, other: String, vendor: String },
    #[error("step {step} names a bot and a Delivery role")]
    WorkflowStepRoleAndBot { step: String },
    /// A step that must check every requirement the user approved hands in no receipt to show it.
    #[error("step {step} can check approved requirements only with an evidence receipt")]
    WorkflowCoverageNeedsReceipt { step: String },
    /// A step that proves a defect with a test (`VerdictRule.proves`) hands in no receipt to hold against the commits.
    #[error("step {step} can prove a defect with a test only with an evidence receipt")]
    WorkflowProofNeedsReceipt { step: String },
    /// No Delivery setup can give them bots of different AI companies. Advice, as `WorkflowVendorUnknown`: nothing
    /// is refused on it.
    #[error("{step} and {other} should use different AI companies, but both use the bot of the Delivery role {}", .role.as_str())]
    WorkflowSameRole { step: String, other: String, role: DeliveryRole },
    /// A board task with a workflow that takes its bots from Delivery roles, in a project with no Delivery setup.
    #[error("{workflow} works on the project's code, and the project's delivery is not set up")]
    WorkflowNeedsDelivery { workflow: String },
    /// A task that asks for no review, where Delivery setup does not allow it or its workflow has no scaled review.
    #[error("the task can't skip its review: Delivery setup does not allow it, or its workflow has no review to skip")]
    ReviewSkipNotAllowed,
    #[error("workflow {0} not found")]
    WorkflowNotFound(String),
    #[error("workflow run {0} not found")]
    WorkflowRunNotFound(String),
    #[error("the workflow run is not paused")]
    WorkflowRunNotPaused,
    #[error("this step must report its own verdict")]
    WorkflowOwnVerdict,
    #[error("this review requires an independent verdict")]
    WorkflowReviewRequired,
    #[error("say why the work can go on")]
    WorkflowNoteRequired,
    #[error("this run is not waiting for your approval")]
    WorkflowNoApproval,
    #[error("say what should change")]
    WorkflowCommentRequired,
    /// Sending the work back from a blocked or failed step, in a run with no approval that stands before it.
    #[error("nothing approved before this step to send the work back to")]
    WorkflowNothingToSendBack,
    #[error("this run is not waiting for your decision")]
    WorkflowNoDecision,
    #[error("write or pick an answer")]
    WorkflowAnswerRequired,
    #[error("{0} is not an outcome of the step")]
    WorkflowOutcomeUnknown(String),
    #[error("Master is gone, so no bot can design a workflow from a description")]
    MasterMissing,
    #[error("the file is over {mb} MB")]
    ConfigFileTooLarge { mb: u64 },
    #[error("line {line}: {reason}")]
    ConfigFileNotYaml { line: usize, reason: String },
    #[error("the file is not a Sonata configuration")]
    ConfigFileWrongFormat,
    #[error("the file has format {version}, newer than this Sonata reads")]
    ConfigFileTooNew { version: u32 },
    #[error("the file has two Master bots")]
    ConfigFileTwoMasters,
    #[error("the file has {0} twice")]
    ConfigFileRepeats(String),
    #[error("the export is over {mb} MB")]
    ConfigExportTooLarge { mb: u64 },
    #[error("the backup of what the import replaces is over {mb} MB")]
    ConfigBackupTooLarge { mb: u64 },
    #[error("{0} is not a valid skill name")]
    SkillSlugInvalid(String),
    #[error("the skill has an invalid file path {0}")]
    SkillPathInvalid(String),
    #[error("the skill has the file {0} twice")]
    SkillPathRepeated(String),
    #[error("{0} is both a file and a folder in the skill")]
    SkillPathConflict(String),
    #[error("the skill file {0} has no readable content")]
    SkillFileContent(String),
    #[error("the skill's SKILL.md does not name {0}")]
    SkillNameNotSlug(String),
    #[error("the folder {0} is already in the skills folder")]
    SkillFolderTaken(String),
    #[error("{0} is not a bot colour")]
    BotColorInvalid(String),
    #[error("unknown provider {0}")]
    ProviderUnknown(String),
    #[error("choose a provider for @{0} before importing")]
    ImportProviderRequired(String),
    #[error("provider selection must use a source file handle: {0}")]
    ImportProviderSource(String),
    #[error("resolve provider choices and conflicting template resources before importing; use explicit replacement for conflicts")]
    ImportTemplateConflicts,
    #[error("version 1 requires a provider for @{0}; use version 2 for provider-selectable templates")]
    ConfigProviderMissing(String),
    #[error("the skill {0} is neither in the file nor in the library")]
    SkillUnknown(String),
    #[error("the import needs {0}, which can't be imported")]
    ImportDependsOn(String),
    #[error("language {0} is not available")]
    LanguageUnknown(String),
    #[error("Git 2.17 or newer is not on the PATH")]
    DeliveryGitMissing,
    #[error("{path} is not the top folder of a Git repository")]
    DeliveryRepositoryNotGit { path: String },
    #[error("the repository is inside one of Sonata's folders or contains one")]
    DeliveryRepositoryInsideSonata,
    #[error("the repository has no branch {branch}")]
    DeliveryBaseBranchUnknown { branch: String },
    #[error("{workflow} prepares its own copy of the code")]
    DeliveryWorkflowOwnCopy { workflow: String },
    /// A ticked workflow is no longer in the project. `WorkflowNotFound` is for a workflow asked for by its id.
    #[error("a workflow ticked in the delivery settings was deleted")]
    DeliveryWorkflowGone,
    #[error("the test command has more than one line")]
    DeliveryTestCommandLines,
    #[error("use guide instructions without credentials")]
    DeliveryGuideInvalid,
    #[error("the bot chosen for the delivery role {} is not in this project", .role.as_str())]
    DeliveryRoleMissing { role: DeliveryRole },
    /// Advice on the bots chosen for the Delivery roles, as the three after it: Delivery setup saves them anyway,
    /// and no task or workflow run stops on it.
    #[error("the AI company of @{bot} is unknown")]
    DeliveryRoleVendorUnknown { bot: String },
    #[error("the bots that write and review the code both use {vendor}")]
    DeliveryReviewerSameVendor { vendor: String },
    #[error("the bots that write and test the code both use {vendor}")]
    DeliveryTesterSameVendor { vendor: String },
    #[error("with these bots, {step} and {other} of {workflow} both use {vendor}")]
    DeliveryRolesBreakWorkflow { workflow: String, step: String, other: String, vendor: String },
    #[error("the Delivery setup has no bot for the role {}", .role.as_str())]
    DeliveryRoleNotSet { role: DeliveryRole },
    #[error("the repository has no remote {remote}")]
    DeliveryRemoteUnknown { remote: String },
    #[error("remote {remote} has no single https or ssh push address")]
    DeliveryRemoteUnsupported { remote: String },
    #[error("the branch pull requests go into is missing or invalid")]
    DeliveryTargetRequired,
    /// The task fails with this text, so it is the whole sentence.
    #[error("Sonata could not prepare a copy of the code for this task: {error}")]
    DeliveryCopyFailed { error: String },
    /// A run of a workflow with a step that proves a defect (`VerdictRule.proves`) that would have no copy of the code
    /// of its own, where Sonata reads the commits that prove it: Delivery setup gives new tasks none, and its delivery
    /// has none. A task that can't start for it fails with this text, so it is the whole sentence.
    #[error(
        "{workflow} proves the defect with commits in Sonata's copy of the code. Turn on “Work in a separate copy of \
         the code” in Delivery setup to run it."
    )]
    DeliveryProofNeedsCopies { workflow: String },
    /// A run of such a workflow inside a delivery that started without a copy of the code of its own. Separate copies
    /// decide only when a delivery starts, so turning them on gives it none: only a new task can run the workflow.
    #[error(
        "{workflow} proves the defect with commits in Sonata's copy of the code, and this delivery started without \
         it. Start it as a new task on the board, with “Work in a separate copy of the code” on in Delivery setup."
    )]
    DeliveryProofStartedWithoutCopy { workflow: String },
    #[error("the delivery settings are not saved yet")]
    DeliveryNotSet,
    #[error("the setup check is still running")]
    DeliveryCheckRunning,
    #[error("no bot writes or tests the code to check the tests or the browser")]
    DeliveryCheckNoBot,
    /// The setup check, and a publication, found no `cli` (`gh` or `glab`) to open pull requests with.
    #[error("{cli} is not installed, so Sonata can't open pull requests")]
    DeliveryForgeMissing { cli: String },
    #[error("{cli} isn't signed in to {host}")]
    DeliveryForgeSignedOut { cli: String, host: String },
    /// Delivery setup doesn't allow draft pull requests, or the task is no delivery that succeeded on a branch of its
    /// own in the repository Delivery setup names.
    #[error("Sonata may not open a draft pull request for this task")]
    PublicationNotAllowed,
    #[error("the branch moved after Sonata's last check")]
    PublicationBranchMoved,
    /// The run's last passed verdict has no clean commit stamped on it.
    #[error("no check passed on a commit of the delivery with all its work committed")]
    PublicationUnreviewed,
    #[error("remote {remote} no longer pushes to the address Delivery setup recorded")]
    PublicationRemoteChanged { remote: String },
    #[error("a pull request for this branch was already closed or merged: {url}")]
    PublicationClosed { url: String },
    #[error("more than one pull request uses this branch")]
    PublicationAmbiguous,
    #[error("Sonata is already opening this delivery's pull request")]
    PublicationUnderway,
    /// The attempt stopped for a reason Sonata words in `error`.
    #[error("Sonata could not open the draft pull request: {error}")]
    PublicationFailed { error: String },
    /// `program`, Git or the forge's tool, failed in its own words, which a repository's hook may have written: `said`
    /// quotes them (`envelope::inline_quoted`) on one line, cut short, for the sentence; `error` keeps them whole for
    /// the record. Both without credentials.
    #[error("Sonata could not open the draft pull request: {program} said {said}")]
    PublicationProgramFailed { program: String, said: String, error: String },
    /// A delivery, by its title on one line and quoted, holds the turn on the project's branch, or was running when
    /// the project's branch came.
    #[error("Sonata can't start a new branch while “{task}” is working on this one. Try again when it's done.")]
    ProjectBranchBusy { task: String },
    /// A delivery, by its title on one line and quoted, waits for the PM to keep or discard its changes.
    #[error("Keep or discard the changes of “{task}” before you start a new branch.")]
    ProjectBranchHeld { task: String },
    #[error("Sonata is updating this branch's pull request. Try again when it's done.")]
    ProjectBranchPublishing,
    #[error("This project has no branch of Sonata's yet. The next delivery starts one.")]
    ProjectBranchNone,
    #[error("These changes no longer wait for you to keep or discard them.")]
    DeliveryTurnNotHeld,
    #[error(
        "The project's branch changed after this delivery stopped, so Sonata didn't discard its changes. Ask whoever \
         set up this project to look at it."
    )]
    DeliveryDiscardMoved,
    #[error("Sonata could not discard this delivery's changes: {error}")]
    DeliveryDiscardFailed { error: String },
    /// Keep on a delivery whose Discard began and did not finish: it may have moved the branch back already, so only
    /// Discard goes on.
    #[error(
        "Sonata already began to discard these changes and didn't finish, so it can't keep them. Discard them again \
         to finish."
    )]
    DeliveryDiscardUnfinished,
    /// Delivery setup doesn't allow draft pull requests, the branch is not the project's ready branch in Delivery
    /// setup's repository, or no delivery on it succeeded.
    #[error(
        "Sonata opens a draft pull request for the project's branch only when Delivery setup allows draft pull \
         requests and a delivery on the branch succeeded."
    )]
    PublicationBranchNotAllowed,
    /// No delivery that succeeded on the branch has a passed verdict on a clean commit stamped on it.
    #[error("No check passed on a commit of this branch with all its work committed, so Sonata didn't publish it.")]
    PublicationBranchUnreviewed,
    #[error("Sonata is already publishing this branch's pull request.")]
    PublicationBranchUnderway,
    #[error("The pull request for this branch was merged: {url}. Start a new branch for the next deliveries.")]
    PublicationBranchMerged { url: String },
    #[error(
        "The pull request for this branch was closed: {url}. Reopen it, or start a new branch for the next deliveries."
    )]
    PublicationBranchClosed { url: String },
    /// Git rejected the push of the branch as not a fast-forward: the forge's branch has commits Sonata's lacks.
    #[error(
        "The remote's copy of this branch has commits that Sonata's branch doesn't have, so Sonata pushed nothing. Ask \
         whoever set up this project to look at it."
    )]
    PublicationNotFastForward,
    /// An update of the branch's pull request stopped for a reason Sonata words in `error`.
    #[error("Sonata could not update the draft pull request: {error}")]
    PublicationUpdateFailed { error: String },
    /// As `PublicationProgramFailed`, for an update of the branch's pull request.
    #[error("Sonata could not update the draft pull request: {program} said {said}")]
    PublicationUpdateProgramFailed { program: String, said: String, error: String },
    #[error("lesson {0} not found")]
    LessonNotFound(String),
    #[error("the lesson is empty")]
    LessonEmpty,
    /// Over `max` characters once on one line (`envelope::flat`).
    #[error("a lesson is one line of at most {max} characters")]
    LessonTooLong { max: usize },
}

/// `params` with the model an effort refusal names, when it names one, and the `model` context that has the app say
/// it in the sentence about a model (`errors.<code>_model`).
fn naming_model(mut params: Value, model: &Option<String>) -> Value {
    if let Some(model) = model {
        params["model"] = json!(model);
        params["context"] = json!("model");
    }
    params
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::NameRequired => "nameRequired",
            Refusal::ProviderUnavailable(_) => "providerUnavailable",
            Refusal::ModelFormat(_) => "modelFormat",
            Refusal::EffortUnknown { .. } => "effortUnknown",
            Refusal::EffortNotOffered { .. } => "effortNotOffered",
            Refusal::MessageEmpty => "messageEmpty",
            Refusal::Attachment(AttachmentError::NotFound(_)) => "fileNotFound",
            Refusal::Attachment(AttachmentError::NotAFile(_)) => "fileIsFolder",
            Refusal::Attachment(AttachmentError::TooLarge { .. }) => "fileTooLarge",
            Refusal::Attachment(AttachmentError::Copy { .. }) => "fileCopyFailed",
            Refusal::BotNotFound(_) => "botNotFound",
            Refusal::SessionNotFound(_) => "sessionNotFound",
            Refusal::SessionStarting => "sessionStarting",
            Refusal::SessionArchived(_) => "sessionArchived",
            Refusal::MessageNotFound(_) => "messageNotFound",
            Refusal::AttachmentNotFound { .. } => "attachmentNotFound",
            Refusal::AlreadyDelivering => "alreadyDelivering",
            Refusal::NotQueued => "notQueued",
            Refusal::NotInterrupted => "notInterrupted",
            Refusal::NotWorking => "notWorking",
            Refusal::StopFailed(_) => "stopFailed",
            Refusal::NotWaiting => "notWaiting",
            Refusal::NotRunning => "notRunning",
            Refusal::AnswerFailed(_) => "answerFailed",
            Refusal::SnapshotFailed(_) => "snapshotFailed",
            Refusal::BotStarting => "botStarting",
            Refusal::DatabaseTooNew => "databaseTooNew",
            Refusal::HopLimitRange { .. } => "hopLimitRange",
            Refusal::BotsFolderLocked => "botsFolderLocked",
            Refusal::BadFolder(_) => "badFolder",
            Refusal::BotFolderOutside(_) => "botFolderOutside",
            Refusal::SkillNameRequired => "skillNameRequired",
            Refusal::SkillDescriptionRequired => "skillDescriptionRequired",
            Refusal::SkillNotFound(_) => "skillNotFound",
            Refusal::SkillInUse(_) => "skillInUse",
            Refusal::SkillNoFile(_) => "skillNoFile",
            Refusal::SkillBadFrontmatter(_) => "skillBadFrontmatter",
            Refusal::SkillTooLarge { .. } => "skillTooLarge",
            Refusal::TaskNameRequired => "taskNameRequired",
            Refusal::TaskNameTooLong { .. } => "taskNameTooLong",
            Refusal::TaskNameTaken(_) => "taskNameTaken",
            Refusal::TaskPromptRequired => "taskPromptRequired",
            Refusal::TaskEveryRange { .. } => "taskEveryRange",
            Refusal::TaskTimeInvalid(_) => "taskTimeInvalid",
            Refusal::TaskStartInvalid(_) => "taskStartInvalid",
            Refusal::TaskNotFound(_) => "taskNotFound",
            Refusal::WorkflowNameRequired => "workflowNameRequired",
            Refusal::WorkflowNameTooLong { .. } => "workflowNameTooLong",
            Refusal::WorkflowNameTaken(_) => "workflowNameTaken",
            Refusal::WorkflowWhenTooLong { .. } => "workflowWhenTooLong",
            Refusal::WorkflowNoSteps => "workflowNoSteps",
            Refusal::WorkflowTooManySteps { .. } => "workflowTooManySteps",
            Refusal::WorkflowStepNameRequired => "workflowStepNameRequired",
            Refusal::WorkflowStepNameTooLong { .. } => "workflowStepNameTooLong",
            Refusal::WorkflowStepNameReserved => "workflowStepNameReserved",
            Refusal::WorkflowStepNameTaken(_) => "workflowStepNameTaken",
            Refusal::WorkflowStepNoBot { .. } => "workflowStepNoBot",
            Refusal::WorkflowStepInstructionsRequired { .. } => "workflowStepInstructionsRequired",
            Refusal::WorkflowNoStart => "workflowNoStart",
            Refusal::WorkflowArrowTarget { .. } => "workflowArrowTarget",
            Refusal::WorkflowOutcomeRequired { .. } => "workflowOutcomeRequired",
            Refusal::WorkflowOutcomeTooLong { .. } => "workflowOutcomeTooLong",
            Refusal::WorkflowOutcomeLine { .. } => "workflowOutcomeLine",
            Refusal::WorkflowOutcomeTaken { .. } => "workflowOutcomeTaken",
            Refusal::WorkflowTooManyArrows { .. } => "workflowTooManyArrows",
            Refusal::WorkflowUnreachable { .. } => "workflowUnreachable",
            Refusal::WorkflowBadDefinition => "workflowBadDefinition",
            Refusal::WorkflowApprovalStart => "workflowApprovalStart",
            Refusal::WorkflowApprovalArrows { .. } => "workflowApprovalArrows",
            Refusal::WorkflowApprovalToDone { .. } => "workflowApprovalToDone",
            Refusal::WorkflowVerdictArrow { .. } => "workflowVerdictArrow",
            Refusal::WorkflowReviewTarget { .. } => "workflowReviewTarget",
            Refusal::WorkflowReviewArrows { .. } => "workflowReviewArrows",
            Refusal::WorkflowReviewRounds { .. } => "workflowReviewRounds",
            Refusal::WorkflowIndependentTarget { .. } => "workflowIndependentTarget",
            Refusal::WorkflowVendorUnknown { .. } => "workflowVendorUnknown",
            Refusal::WorkflowSameVendor { .. } => "workflowSameVendor",
            Refusal::WorkflowStepRoleAndBot { .. } => "workflowStepRoleAndBot",
            Refusal::WorkflowCoverageNeedsReceipt { .. } => "workflowCoverageNeedsReceipt",
            Refusal::WorkflowProofNeedsReceipt { .. } => "workflowProofNeedsReceipt",
            Refusal::WorkflowSameRole { .. } => "workflowSameRole",
            Refusal::WorkflowNeedsDelivery { .. } => "workflowNeedsDelivery",
            Refusal::ReviewSkipNotAllowed => "reviewSkipNotAllowed",
            Refusal::WorkflowNotFound(_) => "workflowNotFound",
            Refusal::WorkflowRunNotFound(_) => "workflowRunNotFound",
            Refusal::WorkflowRunNotPaused => "workflowRunNotPaused",
            Refusal::WorkflowReviewRequired => "workflowReviewRequired",
            Refusal::WorkflowOwnVerdict => "workflowOwnVerdict",
            Refusal::WorkflowNoteRequired => "workflowNoteRequired",
            Refusal::WorkflowNoApproval => "workflowNoApproval",
            Refusal::WorkflowCommentRequired => "workflowCommentRequired",
            Refusal::WorkflowNothingToSendBack => "workflowNothingToSendBack",
            Refusal::WorkflowNoDecision => "workflowNoDecision",
            Refusal::WorkflowAnswerRequired => "workflowAnswerRequired",
            Refusal::WorkflowOutcomeUnknown(_) => "workflowOutcomeUnknown",
            Refusal::MasterMissing => "masterMissing",
            Refusal::ConfigFileTooLarge { .. } => "configFileTooLarge",
            Refusal::ConfigFileNotYaml { .. } => "configFileNotYaml",
            Refusal::ConfigFileWrongFormat => "configFileWrongFormat",
            Refusal::ConfigFileTooNew { .. } => "configFileTooNew",
            Refusal::ConfigFileTwoMasters => "configFileTwoMasters",
            Refusal::ConfigFileRepeats(_) => "configFileRepeats",
            Refusal::ConfigExportTooLarge { .. } => "configExportTooLarge",
            Refusal::ConfigBackupTooLarge { .. } => "configBackupTooLarge",
            Refusal::SkillSlugInvalid(_) => "skillSlugInvalid",
            Refusal::SkillPathInvalid(_) => "skillPathInvalid",
            Refusal::SkillPathRepeated(_) => "skillPathRepeated",
            Refusal::SkillPathConflict(_) => "skillPathConflict",
            Refusal::SkillFileContent(_) => "skillFileContent",
            Refusal::SkillNameNotSlug(_) => "skillNameNotSlug",
            Refusal::SkillFolderTaken(_) => "skillFolderTaken",
            Refusal::BotColorInvalid(_) => "botColorInvalid",
            Refusal::ProviderUnknown(_) => "providerUnknown",
            Refusal::ImportProviderRequired(_) => "importProviderRequired",
            Refusal::ImportProviderSource(_) => "importProviderSource",
            Refusal::ImportTemplateConflicts => "importTemplateConflicts",
            Refusal::ConfigProviderMissing(_) => "configProviderMissing",
            Refusal::SkillUnknown(_) => "skillUnknown",
            Refusal::ImportDependsOn(_) => "importDependsOn",
            Refusal::LanguageUnknown(_) => "languageUnknown",
            Refusal::DeliveryGitMissing => "deliveryGitMissing",
            Refusal::DeliveryRepositoryNotGit { .. } => "deliveryRepositoryNotGit",
            Refusal::DeliveryRepositoryInsideSonata => "deliveryRepositoryInsideSonata",
            Refusal::DeliveryBaseBranchUnknown { .. } => "deliveryBaseBranchUnknown",
            Refusal::DeliveryWorkflowOwnCopy { .. } => "deliveryWorkflowOwnCopy",
            Refusal::DeliveryWorkflowGone => "deliveryWorkflowGone",
            Refusal::DeliveryGuideInvalid => "deliveryGuideInvalid",
            Refusal::DeliveryTestCommandLines => "deliveryTestCommandLines",
            Refusal::DeliveryRoleMissing { .. } => "deliveryRoleMissing",
            Refusal::DeliveryRoleVendorUnknown { .. } => "deliveryRoleVendorUnknown",
            Refusal::DeliveryReviewerSameVendor { .. } => "deliveryReviewerSameVendor",
            Refusal::DeliveryTesterSameVendor { .. } => "deliveryTesterSameVendor",
            Refusal::DeliveryRolesBreakWorkflow { .. } => "deliveryRolesBreakWorkflow",
            Refusal::DeliveryRoleNotSet { .. } => "deliveryRoleNotSet",
            Refusal::DeliveryRemoteUnknown { .. } => "deliveryRemoteUnknown",
            Refusal::DeliveryRemoteUnsupported { .. } => "deliveryRemoteUnsupported",
            Refusal::DeliveryTargetRequired => "deliveryTargetRequired",
            Refusal::DeliveryCopyFailed { .. } => "deliveryCopyFailed",
            Refusal::DeliveryProofNeedsCopies { .. } => "deliveryProofNeedsCopies",
            Refusal::DeliveryProofStartedWithoutCopy { .. } => "deliveryProofStartedWithoutCopy",
            Refusal::DeliveryNotSet => "deliveryNotSet",
            Refusal::DeliveryCheckRunning => "deliveryCheckRunning",
            Refusal::DeliveryCheckNoBot => "deliveryCheckNoBot",
            Refusal::DeliveryForgeMissing { .. } => "deliveryForgeMissing",
            Refusal::DeliveryForgeSignedOut { .. } => "deliveryForgeSignedOut",
            Refusal::PublicationNotAllowed => "publicationNotAllowed",
            Refusal::PublicationBranchMoved => "publicationBranchMoved",
            Refusal::PublicationUnreviewed => "publicationUnreviewed",
            Refusal::PublicationRemoteChanged { .. } => "publicationRemoteChanged",
            Refusal::PublicationClosed { .. } => "publicationClosed",
            Refusal::PublicationAmbiguous => "publicationAmbiguous",
            Refusal::PublicationUnderway => "publicationUnderway",
            Refusal::PublicationFailed { .. } => "publicationFailed",
            Refusal::PublicationProgramFailed { .. } => "publicationProgramFailed",
            Refusal::ProjectBranchBusy { .. } => "projectBranchBusy",
            Refusal::ProjectBranchHeld { .. } => "projectBranchHeld",
            Refusal::ProjectBranchPublishing => "projectBranchPublishing",
            Refusal::ProjectBranchNone => "projectBranchNone",
            Refusal::DeliveryTurnNotHeld => "deliveryTurnNotHeld",
            Refusal::DeliveryDiscardMoved => "deliveryDiscardMoved",
            Refusal::DeliveryDiscardFailed { .. } => "deliveryDiscardFailed",
            Refusal::DeliveryDiscardUnfinished => "deliveryDiscardUnfinished",
            Refusal::PublicationBranchNotAllowed => "publicationBranchNotAllowed",
            Refusal::PublicationBranchUnreviewed => "publicationBranchUnreviewed",
            Refusal::PublicationBranchUnderway => "publicationBranchUnderway",
            Refusal::PublicationBranchMerged { .. } => "publicationBranchMerged",
            Refusal::PublicationBranchClosed { .. } => "publicationBranchClosed",
            Refusal::PublicationNotFastForward => "publicationNotFastForward",
            Refusal::PublicationUpdateFailed { .. } => "publicationUpdateFailed",
            Refusal::PublicationUpdateProgramFailed { .. } => "publicationUpdateProgramFailed",
            Refusal::LessonNotFound(_) => "lessonNotFound",
            Refusal::LessonEmpty => "lessonEmpty",
            Refusal::LessonTooLong { .. } => "lessonTooLong",
        }
    }

    pub fn params(&self) -> Value {
        match self {
            Refusal::ProviderUnavailable(provider) => json!({ "provider": provider }),
            Refusal::ModelFormat(model) => json!({ "model": model }),
            Refusal::EffortUnknown { provider, model, effort, levels } => {
                naming_model(json!({ "provider": provider, "effort": effort, "levels": levels }), model)
            }
            Refusal::EffortNotOffered { provider, model } => naming_model(json!({ "provider": provider }), model),
            Refusal::Attachment(AttachmentError::NotFound(path) | AttachmentError::NotAFile(path)) => {
                json!({ "path": path })
            }
            Refusal::Attachment(AttachmentError::TooLarge { path, mb }) => {
                json!({ "path": path, "mb": mb.to_string() })
            }
            Refusal::Attachment(AttachmentError::Copy { path, error }) => json!({ "path": path, "error": error }),
            Refusal::StopFailed(error) | Refusal::AnswerFailed(error) | Refusal::SnapshotFailed(error) => {
                json!({ "error": error })
            }
            Refusal::HopLimitRange { min, max } => json!({ "min": min.to_string(), "max": max.to_string() }),
            Refusal::BadFolder(path) | Refusal::BotFolderOutside(path) => json!({ "path": path }),
            Refusal::SkillInUse(handles) => {
                let bots: Vec<String> = handles.iter().map(|h| format!("@{h}")).collect();
                json!({ "bots": bots.join(", ") })
            }
            Refusal::SkillNoFile(path) => json!({ "path": path }),
            Refusal::SkillBadFrontmatter(reason) => json!({ "reason": reason }),
            Refusal::SkillTooLarge { mb } => json!({ "mb": mb.to_string() }),
            Refusal::LanguageUnknown(code) => json!({ "language": code }),
            Refusal::TaskNameTooLong { max } => json!({ "max": max.to_string() }),
            Refusal::TaskNameTaken(name) => json!({ "name": name }),
            Refusal::TaskEveryRange { min, max } => json!({ "min": min.to_string(), "max": max.to_string() }),
            Refusal::TaskTimeInvalid(time) => json!({ "time": time }),
            Refusal::TaskStartInvalid(date) => json!({ "date": date }),
            Refusal::WorkflowNameTooLong { max } => json!({ "max": max.to_string() }),
            Refusal::WorkflowNameTaken(name) | Refusal::WorkflowStepNameTaken(name) => json!({ "name": name }),
            Refusal::WorkflowWhenTooLong { max } => json!({ "max": max.to_string() }),
            Refusal::WorkflowTooManySteps { max } => json!({ "max": max.to_string() }),
            Refusal::WorkflowStepNameTooLong { step, max }
            | Refusal::WorkflowOutcomeTooLong { step, max }
            | Refusal::WorkflowTooManyArrows { step, max } => {
                json!({ "step": step, "max": max.to_string() })
            }
            Refusal::WorkflowStepNoBot { step }
            | Refusal::WorkflowStepInstructionsRequired { step }
            | Refusal::WorkflowArrowTarget { step }
            | Refusal::WorkflowOutcomeRequired { step }
            | Refusal::WorkflowOutcomeLine { step }
            | Refusal::WorkflowUnreachable { step }
            | Refusal::WorkflowApprovalArrows { step }
            | Refusal::WorkflowApprovalToDone { step }
            | Refusal::WorkflowReviewTarget { step }
            | Refusal::WorkflowIndependentTarget { step }
            | Refusal::WorkflowStepRoleAndBot { step }
            | Refusal::WorkflowCoverageNeedsReceipt { step }
            | Refusal::WorkflowProofNeedsReceipt { step } => json!({ "step": step }),
            Refusal::WorkflowOutcomeTaken { step, outcome } | Refusal::WorkflowVerdictArrow { step, outcome } => {
                json!({ "step": step, "outcome": outcome })
            }
            Refusal::WorkflowReviewArrows { step, maker } => json!({ "step": step, "maker": maker }),
            Refusal::WorkflowReviewRounds { step, max } => json!({ "step": step, "max": max.to_string() }),
            Refusal::WorkflowVendorUnknown { step, bot } => json!({ "step": step, "bot": bot }),
            Refusal::WorkflowSameVendor { step, other, vendor } => {
                json!({ "step": step, "other": other, "vendor": vendor })
            }
            Refusal::WorkflowSameRole { step, other, role } => {
                json!({ "step": step, "other": other, "role": role.as_str() })
            }
            Refusal::WorkflowNeedsDelivery { workflow } => json!({ "workflow": workflow }),
            Refusal::WorkflowOutcomeUnknown(outcome) => json!({ "outcome": outcome }),
            Refusal::ConfigFileTooLarge { mb } => json!({ "mb": mb.to_string() }),
            Refusal::ConfigFileNotYaml { line, reason } => json!({ "line": line.to_string(), "reason": reason }),
            Refusal::ConfigFileTooNew { version } => json!({ "version": version.to_string() }),
            Refusal::ConfigFileRepeats(name) => json!({ "name": name }),
            Refusal::ConfigExportTooLarge { mb } => json!({ "mb": mb.to_string() }),
            Refusal::ConfigBackupTooLarge { mb } => json!({ "mb": mb.to_string() }),
            Refusal::SkillSlugInvalid(slug) => json!({ "slug": slug }),
            Refusal::SkillPathInvalid(path) => json!({ "path": path }),
            Refusal::SkillPathRepeated(path) => json!({ "path": path }),
            Refusal::SkillPathConflict(path) => json!({ "path": path }),
            Refusal::SkillFileContent(path) => json!({ "path": path }),
            Refusal::SkillNameNotSlug(slug) => json!({ "slug": slug }),
            Refusal::SkillFolderTaken(slug) => json!({ "slug": slug }),
            Refusal::BotColorInvalid(color) => json!({ "color": color }),
            Refusal::ProviderUnknown(provider) => json!({ "provider": provider }),
            Refusal::ImportProviderRequired(handle) => json!({ "handle": handle }),
            Refusal::ImportProviderSource(handle) | Refusal::ConfigProviderMissing(handle) => {
                json!({ "handle": handle })
            }
            Refusal::SkillUnknown(slug) => json!({ "slug": slug }),
            Refusal::ImportDependsOn(name) => json!({ "name": name }),
            Refusal::DeliveryRepositoryNotGit { path } => json!({ "path": path }),
            Refusal::DeliveryBaseBranchUnknown { branch } => json!({ "branch": branch }),
            Refusal::DeliveryWorkflowOwnCopy { workflow }
            | Refusal::DeliveryProofNeedsCopies { workflow }
            | Refusal::DeliveryProofStartedWithoutCopy { workflow } => json!({ "workflow": workflow }),
            Refusal::DeliveryRoleMissing { role } | Refusal::DeliveryRoleNotSet { role } => {
                json!({ "role": role.as_str() })
            }
            Refusal::DeliveryRoleVendorUnknown { bot } => json!({ "bot": bot }),
            Refusal::DeliveryReviewerSameVendor { vendor } | Refusal::DeliveryTesterSameVendor { vendor } => {
                json!({ "vendor": vendor })
            }
            Refusal::DeliveryRolesBreakWorkflow { workflow, step, other, vendor } => {
                json!({ "workflow": workflow, "step": step, "other": other, "vendor": vendor })
            }
            Refusal::DeliveryRemoteUnknown { remote } | Refusal::DeliveryRemoteUnsupported { remote } => {
                json!({ "remote": remote })
            }
            Refusal::DeliveryCopyFailed { error }
            | Refusal::PublicationFailed { error }
            | Refusal::DeliveryDiscardFailed { error }
            | Refusal::PublicationUpdateFailed { error } => json!({ "error": error }),
            Refusal::DeliveryForgeMissing { cli } => json!({ "cli": cli }),
            Refusal::DeliveryForgeSignedOut { cli, host } => json!({ "cli": cli, "host": host }),
            Refusal::PublicationRemoteChanged { remote } => json!({ "remote": remote }),
            Refusal::PublicationClosed { url }
            | Refusal::PublicationBranchMerged { url }
            | Refusal::PublicationBranchClosed { url } => json!({ "url": url }),
            Refusal::PublicationProgramFailed { program, said, error }
            | Refusal::PublicationUpdateProgramFailed { program, said, error } => {
                json!({ "program": program, "said": said, "error": error })
            }
            Refusal::ProjectBranchBusy { task } | Refusal::ProjectBranchHeld { task } => json!({ "task": task }),
            Refusal::LessonTooLong { max } => json!({ "max": max.to_string() }),
            _ => json!({}),
        }
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn examples() -> Vec<Refusal> {
        vec![
            Refusal::NameRequired,
            Refusal::ProviderUnavailable("cursor".into()),
            Refusal::ModelFormat("sonnet".into()),
            Refusal::EffortUnknown {
                provider: "grok".into(),
                model: Some("grok-4.5".into()),
                effort: "xhigh".into(),
                levels: "low, medium, high".into(),
            },
            Refusal::EffortNotOffered { provider: "opencode".into(), model: None },
            Refusal::MessageEmpty,
            Refusal::Attachment(AttachmentError::NotFound("/a.md".into())),
            Refusal::Attachment(AttachmentError::NotAFile("/a".into())),
            Refusal::Attachment(AttachmentError::TooLarge { path: "/a.pdf".into(), mb: 120 }),
            Refusal::Attachment(AttachmentError::Copy { path: "/a.md".into(), error: "denied".into() }),
            Refusal::BotNotFound("01JBOT".into()),
            Refusal::SessionNotFound("01JSES".into()),
            Refusal::SessionStarting,
            Refusal::SessionArchived("01JSES".into()),
            Refusal::MessageNotFound("01JMSG".into()),
            Refusal::AttachmentNotFound { message: "01JMSG".into(), index: 1 },
            Refusal::AlreadyDelivering,
            Refusal::NotQueued,
            Refusal::NotInterrupted,
            Refusal::NotWorking,
            Refusal::StopFailed("x".into()),
            Refusal::NotWaiting,
            Refusal::NotRunning,
            Refusal::AnswerFailed("x".into()),
            Refusal::SnapshotFailed("x".into()),
            Refusal::BotStarting,
            Refusal::DatabaseTooNew,
            Refusal::HopLimitRange { min: 1, max: 100 },
            Refusal::BotsFolderLocked,
            Refusal::BadFolder("relative".into()),
            Refusal::BotFolderOutside("/a".into()),
            Refusal::SkillNameRequired,
            Refusal::SkillDescriptionRequired,
            Refusal::SkillNotFound("01JSKILL".into()),
            Refusal::SkillInUse(vec!["researcher".into(), "writer".into()]),
            Refusal::SkillNoFile("/a/skill".into()),
            Refusal::SkillBadFrontmatter("no description".into()),
            Refusal::SkillTooLarge { mb: 50 },
            Refusal::TaskNameRequired,
            Refusal::TaskNameTooLong { max: 40 },
            Refusal::TaskNameTaken("Wiki update".into()),
            Refusal::TaskPromptRequired,
            Refusal::TaskEveryRange { min: 1, max: 365 },
            Refusal::TaskTimeInvalid("25:00".into()),
            Refusal::TaskStartInvalid("2027-13-01".into()),
            Refusal::TaskNotFound("01JTASK".into()),
            Refusal::LanguageUnknown("pt".into()),
            Refusal::WorkflowNameRequired,
            Refusal::WorkflowNameTooLong { max: 40 },
            Refusal::WorkflowNameTaken("Ticket to merge request".into()),
            Refusal::WorkflowWhenTooLong { max: 300 },
            Refusal::WorkflowNoSteps,
            Refusal::WorkflowTooManySteps { max: 30 },
            Refusal::WorkflowStepNameRequired,
            Refusal::WorkflowStepNameTooLong { step: "Review".into(), max: 40 },
            Refusal::WorkflowStepNameReserved,
            Refusal::WorkflowStepNameTaken("Review".into()),
            Refusal::WorkflowStepNoBot { step: "Review".into() },
            Refusal::WorkflowStepInstructionsRequired { step: "Review".into() },
            Refusal::WorkflowNoStart,
            Refusal::WorkflowArrowTarget { step: "Review".into() },
            Refusal::WorkflowOutcomeRequired { step: "Review".into() },
            Refusal::WorkflowOutcomeTooLong { step: "Review".into(), max: 60 },
            Refusal::WorkflowOutcomeLine { step: "Review".into() },
            Refusal::WorkflowOutcomeTaken { step: "Review".into(), outcome: "approved".into() },
            Refusal::WorkflowTooManyArrows { step: "Review".into(), max: 6 },
            Refusal::WorkflowUnreachable { step: "Test".into() },
            Refusal::WorkflowBadDefinition,
            Refusal::WorkflowApprovalStart,
            Refusal::WorkflowApprovalArrows { step: "Approve spec".into() },
            Refusal::WorkflowApprovalToDone { step: "Approve spec".into() },
            Refusal::WorkflowVerdictArrow { step: "Review".into(), outcome: "approved".into() },
            Refusal::WorkflowReviewTarget { step: "Review".into() },
            Refusal::WorkflowReviewArrows { step: "Review".into(), maker: "Write".into() },
            Refusal::WorkflowReviewRounds { step: "Review".into(), max: 5 },
            Refusal::WorkflowIndependentTarget { step: "Review".into() },
            Refusal::WorkflowVendorUnknown { step: "Review".into(), bot: "reviewer".into() },
            Refusal::WorkflowSameVendor { step: "Review".into(), other: "Write".into(), vendor: "Anthropic".into() },
            Refusal::WorkflowStepRoleAndBot { step: "Write".into() },
            Refusal::WorkflowCoverageNeedsReceipt { step: "Check".into() },
            Refusal::WorkflowProofNeedsReceipt { step: "Reproduce the defect".into() },
            Refusal::WorkflowSameRole { step: "Review".into(), other: "Write".into(), role: DeliveryRole::Writer },
            Refusal::WorkflowNeedsDelivery { workflow: "Dev: Feature".into() },
            Refusal::ReviewSkipNotAllowed,
            Refusal::WorkflowNotFound("01JWORKFLOW".into()),
            Refusal::WorkflowRunNotFound("01JRUN".into()),
            Refusal::WorkflowRunNotPaused,
            Refusal::WorkflowOwnVerdict,
            Refusal::WorkflowReviewRequired,
            Refusal::WorkflowNoteRequired,
            Refusal::WorkflowNoApproval,
            Refusal::WorkflowCommentRequired,
            Refusal::WorkflowNothingToSendBack,
            Refusal::WorkflowNoDecision,
            Refusal::WorkflowAnswerRequired,
            Refusal::WorkflowOutcomeUnknown("maybe".into()),
            Refusal::MasterMissing,
            Refusal::ConfigFileTooLarge { mb: 256 },
            Refusal::ConfigFileNotYaml { line: 3, reason: "mapping values are not allowed here".into() },
            Refusal::ConfigFileWrongFormat,
            Refusal::ConfigFileTooNew { version: 2 },
            Refusal::ConfigFileTwoMasters,
            Refusal::ImportProviderRequired("dev-writer".into()),
            Refusal::ImportProviderSource("local-only".into()),
            Refusal::ImportTemplateConflicts,
            Refusal::ConfigProviderMissing("writer".into()),
            Refusal::ConfigFileRepeats("@research".into()),
            Refusal::ConfigExportTooLarge { mb: 256 },
            Refusal::ConfigBackupTooLarge { mb: 256 },
            Refusal::SkillSlugInvalid("My Skill".into()),
            Refusal::SkillPathInvalid("../x".into()),
            Refusal::SkillPathRepeated("notes.md".into()),
            Refusal::SkillPathConflict("docs".into()),
            Refusal::SkillFileContent("notes.md".into()),
            Refusal::SkillNameNotSlug("review".into()),
            Refusal::SkillFolderTaken("review".into()),
            Refusal::BotColorInvalid("red".into()),
            Refusal::ProviderUnknown("gemini".into()),
            Refusal::SkillUnknown("review".into()),
            Refusal::ImportDependsOn("@research".into()),
            Refusal::DeliveryGitMissing,
            Refusal::DeliveryRepositoryNotGit { path: "/code/shop/src".into() },
            Refusal::DeliveryRepositoryInsideSonata,
            Refusal::DeliveryBaseBranchUnknown { branch: "develop".into() },
            Refusal::DeliveryWorkflowOwnCopy { workflow: "Dev: Deliver batch".into() },
            Refusal::DeliveryWorkflowGone,
            Refusal::DeliveryGuideInvalid,
            Refusal::DeliveryTestCommandLines,
            Refusal::DeliveryRoleMissing { role: DeliveryRole::Reviewer },
            Refusal::DeliveryRoleVendorUnknown { bot: "local".into() },
            Refusal::DeliveryReviewerSameVendor { vendor: "Anthropic".into() },
            Refusal::DeliveryTesterSameVendor { vendor: "Anthropic".into() },
            Refusal::DeliveryRolesBreakWorkflow {
                workflow: "Dev: Feature".into(),
                step: "Review".into(),
                other: "Write".into(),
                vendor: "Anthropic".into(),
            },
            Refusal::DeliveryRoleNotSet { role: DeliveryRole::Writer },
            Refusal::DeliveryRemoteUnknown { remote: "upstream".into() },
            Refusal::DeliveryRemoteUnsupported { remote: "origin".into() },
            Refusal::DeliveryTargetRequired,
            Refusal::DeliveryCopyFailed { error: "the repository has no branch main".into() },
            Refusal::DeliveryProofNeedsCopies { workflow: "Dev: Fix a defect".into() },
            Refusal::DeliveryProofStartedWithoutCopy { workflow: "Dev: Fix a defect".into() },
            Refusal::DeliveryNotSet,
            Refusal::DeliveryCheckRunning,
            Refusal::DeliveryCheckNoBot,
            Refusal::DeliveryForgeMissing { cli: "gh".into() },
            Refusal::DeliveryForgeSignedOut { cli: "gh".into(), host: "github.com".into() },
            Refusal::PublicationNotAllowed,
            Refusal::PublicationBranchMoved,
            Refusal::PublicationUnreviewed,
            Refusal::PublicationRemoteChanged { remote: "origin".into() },
            Refusal::PublicationClosed { url: "https://github.com/acme/shop/pull/7".into() },
            Refusal::PublicationAmbiguous,
            Refusal::PublicationUnderway,
            Refusal::PublicationFailed { error: "the remote rejected the push".into() },
            Refusal::PublicationProgramFailed {
                program: "Git".into(),
                said: "“The secret scan found a key”".into(),
                error: "The secret scan found a key".into(),
            },
            Refusal::ProjectBranchBusy { task: "Export notes as CSV".into() },
            Refusal::ProjectBranchHeld { task: "Export notes as CSV".into() },
            Refusal::ProjectBranchPublishing,
            Refusal::ProjectBranchNone,
            Refusal::DeliveryTurnNotHeld,
            Refusal::DeliveryDiscardMoved,
            Refusal::DeliveryDiscardFailed { error: "git update-ref failed: cannot lock ref".into() },
            Refusal::DeliveryDiscardUnfinished,
            Refusal::PublicationBranchNotAllowed,
            Refusal::PublicationBranchUnreviewed,
            Refusal::PublicationBranchUnderway,
            Refusal::PublicationBranchMerged { url: "https://github.com/acme/shop/pull/7".into() },
            Refusal::PublicationBranchClosed { url: "https://github.com/acme/shop/pull/7".into() },
            Refusal::PublicationNotFastForward,
            Refusal::PublicationUpdateFailed { error: "could not write the pull request's description".into() },
            Refusal::PublicationUpdateProgramFailed {
                program: "gh".into(),
                said: "“HTTP 422: Validation Failed”".into(),
                error: "gh pr edit: HTTP 422: Validation Failed".into(),
            },
            Refusal::LessonNotFound("01JLESSON".into()),
            Refusal::LessonEmpty,
            Refusal::LessonTooLong { max: 200 },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_its_own_code() {
        let mut codes: Vec<&str> = Refusal::examples().iter().map(Refusal::code).collect();
        let all = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), all, "two kinds share a code");
    }

    #[test]
    fn an_effort_refusal_names_the_model_whose_levels_it_gives_else_the_tool() {
        let unknown = |model: Option<&str>| Refusal::EffortUnknown {
            provider: "codex".into(),
            model: model.map(str::to_string),
            effort: "ultra".into(),
            levels: "low, medium, high, xhigh, max".into(),
        };
        assert_eq!(
            unknown(Some("gpt-6-luna")).params(),
            json!({ "provider": "codex", "model": "gpt-6-luna", "context": "model", "effort": "ultra",
                    "levels": "low, medium, high, xhigh, max" })
        );
        assert_eq!(
            unknown(Some("gpt-6-luna")).to_string(),
            "gpt-6-luna has no effort level ultra: use low, medium, high, xhigh, max, or default for the CLI's own setting"
        );
        assert_eq!(
            unknown(None).params(),
            json!({ "provider": "codex", "effort": "ultra", "levels": "low, medium, high, xhigh, max" })
        );
        assert!(unknown(None).to_string().starts_with("codex has no effort level ultra: use low"));
        let none = |model: Option<&str>| Refusal::EffortNotOffered {
            provider: "grok".into(),
            model: model.map(str::to_string),
        };
        assert_eq!(
            none(Some("grok-code")).params(),
            json!({ "provider": "grok", "model": "grok-code", "context": "model" })
        );
        assert_eq!(none(Some("grok-code")).to_string(), "grok-code has no effort setting: leave it at default");
        assert_eq!(none(None).to_string(), "grok has no effort setting: leave it at default");
    }

    #[test]
    fn params_are_objects_of_strings() {
        for refusal in Refusal::examples() {
            let params = refusal.params();
            let object = params.as_object().unwrap_or_else(|| panic!("{} params are not an object", refusal.code()));
            assert!(object.values().all(Value::is_string), "{}: {params}", refusal.code());
        }
        assert_eq!(
            Refusal::Attachment(AttachmentError::TooLarge { path: "/a.pdf".into(), mb: 120 }).params(),
            json!({ "path": "/a.pdf", "mb": "120" })
        );
        assert_eq!(
            Refusal::SkillInUse(vec!["researcher".into(), "writer".into()]).params(),
            json!({ "bots": "@researcher, @writer" })
        );
    }

    #[test]
    fn a_gate_refusal_names_what_the_ui_shows() {
        let step = || "Review".to_string();
        let cases = [
            (Refusal::WorkflowApprovalStart, json!({})),
            (Refusal::WorkflowApprovalArrows { step: step() }, json!({ "step": "Review" })),
            (Refusal::WorkflowApprovalToDone { step: step() }, json!({ "step": "Review" })),
            (
                Refusal::WorkflowVerdictArrow { step: step(), outcome: "ok".into() },
                json!({ "step": "Review", "outcome": "ok" }),
            ),
            (Refusal::WorkflowReviewTarget { step: step() }, json!({ "step": "Review" })),
            (
                Refusal::WorkflowReviewArrows { step: step(), maker: "Write".into() },
                json!({ "step": "Review", "maker": "Write" }),
            ),
            (Refusal::WorkflowReviewRounds { step: step(), max: 5 }, json!({ "step": "Review", "max": "5" })),
            (Refusal::WorkflowIndependentTarget { step: step() }, json!({ "step": "Review" })),
            (
                Refusal::WorkflowVendorUnknown { step: step(), bot: "reviewer".into() },
                json!({ "step": "Review", "bot": "reviewer" }),
            ),
            (
                Refusal::WorkflowSameVendor { step: step(), other: "Write".into(), vendor: "Anthropic".into() },
                json!({ "step": "Review", "other": "Write", "vendor": "Anthropic" }),
            ),
        ];
        for (refusal, params) in cases {
            assert_eq!(refusal.params(), params, "{}", refusal.code());
        }
    }

    #[test]
    fn a_role_refusal_names_the_role_by_its_word() {
        let cases = [
            (
                Refusal::WorkflowStepRoleAndBot { step: "Write".into() },
                "workflowStepRoleAndBot",
                json!({ "step": "Write" }),
            ),
            (
                Refusal::WorkflowSameRole { step: "Check".into(), other: "Write".into(), role: DeliveryRole::Writer },
                "workflowSameRole",
                json!({ "step": "Check", "other": "Write", "role": "writer" }),
            ),
            (
                Refusal::DeliveryRolesBreakWorkflow {
                    workflow: "Dev: Feature".into(),
                    step: "Check".into(),
                    other: "Write".into(),
                    vendor: "Anthropic".into(),
                },
                "deliveryRolesBreakWorkflow",
                json!({ "workflow": "Dev: Feature", "step": "Check", "other": "Write", "vendor": "Anthropic" }),
            ),
            (Refusal::DeliveryRoleNotSet { role: DeliveryRole::Qa }, "deliveryRoleNotSet", json!({ "role": "qa" })),
            (
                Refusal::WorkflowNeedsDelivery { workflow: "Dev: Feature".into() },
                "workflowNeedsDelivery",
                json!({ "workflow": "Dev: Feature" }),
            ),
        ];
        let examples = Refusal::examples();
        for (refusal, code, params) in cases {
            assert_eq!((refusal.code(), refusal.params()), (code, params));
            assert!(examples.iter().any(|e| e.code() == code), "{code} has no example for the locale check");
        }
    }

    #[test]
    fn a_proof_refusal_names_the_workflow_in_the_sentence_a_task_fails_with() {
        let refusal = Refusal::DeliveryProofNeedsCopies { workflow: "Dev: Fix a defect".into() };
        assert_eq!(
            (refusal.code(), refusal.params()),
            ("deliveryProofNeedsCopies", json!({ "workflow": "Dev: Fix a defect" }))
        );
        assert_eq!(
            refusal.to_string(),
            "Dev: Fix a defect proves the defect with commits in Sonata's copy of the code. Turn on “Work in a \
             separate copy of the code” in Delivery setup to run it."
        );
        assert!(Refusal::examples().iter().any(|e| e.code() == "deliveryProofNeedsCopies"));
        let started = Refusal::DeliveryProofStartedWithoutCopy { workflow: "Dev: Fix a defect".into() };
        assert_eq!(
            (started.code(), started.params()),
            ("deliveryProofStartedWithoutCopy", json!({ "workflow": "Dev: Fix a defect" }))
        );
        assert!(Refusal::examples().iter().any(|e| e.code() == "deliveryProofStartedWithoutCopy"));
    }

    #[test]
    fn a_branch_refusal_names_the_delivery_and_the_error_the_ui_shows() {
        let task = "Export notes as CSV";
        let cases = [
            (Refusal::ProjectBranchBusy { task: task.into() }, "projectBranchBusy", json!({ "task": task })),
            (Refusal::ProjectBranchHeld { task: task.into() }, "projectBranchHeld", json!({ "task": task })),
            (Refusal::ProjectBranchPublishing, "projectBranchPublishing", json!({})),
            (Refusal::ProjectBranchNone, "projectBranchNone", json!({})),
            (Refusal::DeliveryTurnNotHeld, "deliveryTurnNotHeld", json!({})),
            (Refusal::DeliveryDiscardMoved, "deliveryDiscardMoved", json!({})),
            (Refusal::DeliveryDiscardFailed { error: "x".into() }, "deliveryDiscardFailed", json!({ "error": "x" })),
            (Refusal::DeliveryDiscardUnfinished, "deliveryDiscardUnfinished", json!({})),
        ];
        let examples = Refusal::examples();
        for (refusal, code, params) in cases {
            assert_eq!((refusal.code(), refusal.params()), (code, params));
            assert!(examples.iter().any(|e| e.code() == code), "{code} has no example for the locale check");
        }
        assert_eq!(
            Refusal::ProjectBranchBusy { task: task.into() }.to_string(),
            "Sonata can't start a new branch while “Export notes as CSV” is working on this one. Try again when it's done."
        );
        assert_eq!(
            Refusal::ProjectBranchHeld { task: task.into() }.to_string(),
            "Keep or discard the changes of “Export notes as CSV” before you start a new branch."
        );
        assert_eq!(
            Refusal::DeliveryDiscardFailed { error: "x".into() }.to_string(),
            "Sonata could not discard this delivery's changes: x"
        );
    }

    #[test]
    fn a_branch_publication_refusal_names_the_pull_request_and_the_words_the_ui_shows() {
        let url = "https://github.com/acme/shop/pull/7";
        let cases = [
            (Refusal::PublicationBranchNotAllowed, "publicationBranchNotAllowed", json!({})),
            (Refusal::PublicationBranchUnreviewed, "publicationBranchUnreviewed", json!({})),
            (Refusal::PublicationBranchUnderway, "publicationBranchUnderway", json!({})),
            (Refusal::PublicationBranchMerged { url: url.into() }, "publicationBranchMerged", json!({ "url": url })),
            (Refusal::PublicationBranchClosed { url: url.into() }, "publicationBranchClosed", json!({ "url": url })),
            (Refusal::PublicationNotFastForward, "publicationNotFastForward", json!({})),
            (
                Refusal::PublicationUpdateFailed { error: "x".into() },
                "publicationUpdateFailed",
                json!({ "error": "x" }),
            ),
            (
                Refusal::PublicationUpdateProgramFailed {
                    program: "glab".into(),
                    said: "“unknown flag”".into(),
                    error: "glab mr update: unknown flag".into(),
                },
                "publicationUpdateProgramFailed",
                json!({ "program": "glab", "said": "“unknown flag”", "error": "glab mr update: unknown flag" }),
            ),
        ];
        let examples = Refusal::examples();
        for (refusal, code, params) in cases {
            assert_eq!((refusal.code(), refusal.params()), (code, params));
            assert!(examples.iter().any(|e| e.code() == code), "{code} has no example for the locale check");
        }
        assert_eq!(
            Refusal::PublicationBranchMerged { url: url.into() }.to_string(),
            "The pull request for this branch was merged: https://github.com/acme/shop/pull/7. Start a new branch for \
             the next deliveries."
        );
        assert_eq!(
            Refusal::PublicationBranchClosed { url: url.into() }.to_string(),
            "The pull request for this branch was closed: https://github.com/acme/shop/pull/7. Reopen it, or start a \
             new branch for the next deliveries."
        );
        assert_eq!(
            Refusal::PublicationUpdateProgramFailed {
                program: "glab".into(),
                said: "“unknown flag”".into(),
                error: "glab mr update: unknown flag".into()
            }
            .to_string(),
            "Sonata could not update the draft pull request: glab said “unknown flag”"
        );
        assert_eq!(
            Refusal::PublicationBranchNotAllowed.to_string(),
            "Sonata opens a draft pull request for the project's branch only when Delivery setup allows draft pull \
             requests and a delivery on the branch succeeded."
        );
    }

    #[test]
    fn the_english_text_stays_for_logs() {
        assert_eq!(Refusal::NotInterrupted.to_string(), "only an interrupted message can be retried");
        assert_eq!(
            Refusal::Attachment(AttachmentError::NotFound("/x".into())).to_string(),
            "/x does not exist",
            "attachment refusals read like the bridge's"
        );
    }
}
