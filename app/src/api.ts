import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { onOmarchyTheme, readOmarchyTheme, type OmarchyPalette } from "./omarchyTheme";

export type { OmarchyPalette };

export type Provider = "claude" | "codex" | "cursor" | "grok" | "opencode" | "antigravity";
export type BotStatus = "offline" | "starting" | "idle" | "working" | "needs_attention" | "limited";
export type MessageKind = "text" | "raw_fallback" | "system";
export type MessageStatus = "queued" | "delivered" | "cancelled" | "interrupted" | "failed" | "retried";
export type DialogAnswer = "continue" | "cancel";

export interface Project {
  id: string;
  name: string;
  default_directory: string | null;
  default_provider: Provider;
  master_id: string | null;
  archived_at: string | null;
  created_at: string;
  updated_at: string;
}
export interface ProjectInput {
  name: string;
  default_directory: string | null;
  default_provider: Provider;
}

export interface Bot {
  project_id: string;
  id: string;
  handle: string;
  display_name: string;
  color: string;
  provider: Provider;
  model: string | null;
  /** The effort level, as its tool's CLI names it; none: the CLI's own setting. */
  effort?: string | null;
  instructions: string;
  config_version: number;
  skill_ids: string[];
  created_at: string;
  updated_at: string;
}

export interface BotView extends Bot {
  status: BotStatus;
}

export interface CardLine {
  text: string;
  at: string;
}

export interface SentLine {
  recipient: string;
  text: string;
  at: string;
}

export interface CutOff {
  message_id: string;
  sender: string;
  at: string;
}

export interface Reply {
  message_id: string;
  text: string;
  files: string[];
  at: string;
  raw: boolean;
}

export interface SessionActivity {
  session_id: string;
  working_on: CardLine | null;
  queued: number;
  question: string | null;
  last_sent: SentLine | null;
  cut_off: CutOff | null;
  last_reply: Reply | null;
  last_for_user_at: string | null;
  run_of: string | null;
  workflow: RunGlance | null;
}

export interface Glance {
  session_id: string;
  step: string | null;
  background_work: boolean;
  tail: string | null;
}

export interface SessionView {
  project_id: string;
  id: string;
  bot_id: string;
  number: number;
  title: string | null;
  provider_session_id: string | null;
  session_config_version: number | null;
  opened_by: string | null;
  created_at: string;
  last_activity_at: string;
  archived_at: string | null;
  waiting_question_id: string | null;
  waiting_options: string[];
  waiting_since: string | null;
  open_request_id: string | null;
  seen_at: string | null;
  status: BotStatus;
}

export interface Attachment {
  name: string;
  path: string;
  sha256?: string | null;
  /** Where the file is in its delivery's copy of the code, `/`-separated. */
  repo_path?: string;
}
export type ReceiptStage = "define_spec" | "review_spec" | "review_plan" | "break_down_spec" | "implement_change" | "review_change" | "verify_completion" | "prepare_pr" | "deliver_batch" | "qa_probe";
/** `failed_before`: the check fails as it did before the change, as the setup check recorded it; checks only.
 * `failed_as_expected`: a new test fails because of the defect it shows, at a step that proves one; checks only. */
export type EvidenceStatus = "passed" | "failed" | "skipped" | "blocked" | "failed_before" | "failed_as_expected";
export interface ReceiptCheck {
  name: string; status: EvidenceStatus; command?: string | null; exit_code?: number | null;
  evidence: string[]; reason?: string | null;
}
export interface ReceiptCoverage {
  spec_id: string; requirement_id: string; status: EvidenceStatus; evidence: string[]; reason?: string | null;
}
export interface ReceiptCandidate { repository: string; worktree: string; branch: string; base_sha: string; head_sha: string; dirty: boolean }
/** What Sonata checked of a test-first proof of a defect when a step that proves one passed. `changed_again`: the test's
 * files that the fix changed again; absent when it changed none. */
export interface ReceiptProof {
  proves: Proof; command: string; failed_at: string; passes_at?: string | null; changed_again?: string[];
}
/** What Sonata recorded about a receipt handed in at a workflow step; never from the bot. */
export interface ReceiptStamp {
  run_id: string; step: string; scope_key?: string | null; review_round?: number | null; candidate?: ReceiptCandidate | null;
  proof?: ReceiptProof | null;
}
export interface QualityEvidence {
  findings: {id:string; severity:string; scenario:string; requirement?:string; location:string; consequence:string; correction:string; evidence:string[]}[];
  responses: {id:string; status:string; reason:string; scenario:string; regressions:string; evidence:string[]}[];
  scenarios: {id:string; surface:string; expected:string; observed:string; journey:string; console:string; network:string; logs:string; contents:string; status:string; evidence:string[]}[];
  risk?: {category:string; reason:string};
  diagnosis?:string;
  no_live_reason?:string;
}
export interface RecordedReceipt {
  id: string; submitted_at: string; bot_id: string; session_id: string; provider: Provider; model: string | null;
  report: {
    quality?: QualityEvidence;
    version: number; stage: ReceiptStage; verdict: "passed" | "changes_needed" | "blocked" | "failed";
    /** Required in version 1; a version 2 receipt may leave it out. */
    candidate?: ReceiptCandidate | null;
    specs: { id: string; file: string }[]; scope_key?: string | null; review_round?: number | null;
    checks: ReceiptCheck[]; coverage: ReceiptCoverage[]; limitations: string[];
  };
  artifacts: { reference: string; attachment: Attachment }[];
  stamp?: ReceiptStamp | null;
}
export interface ReceiptArtifactState { receipt_id: string; index: number; available: boolean }


export interface Message {
  id: string;
  thread_id: string;
  sender: string;
  recipient: string;
  sender_session: string | null;
  recipient_session: string | null;
  kind: MessageKind;
  body: string;
  attachments: Attachment[];
  receipts?: RecordedReceipt[];
  system_code: string | null;
  system_params: Record<string, string> | null;
  status: MessageStatus;
  chain_id: string;
  hop: number;
  in_reply_to: string | null;
  created_at: string;
  delivered_at: string | null;
  task_id: string | null;
  task_name: string | null;
  task_since: string | null;
  workflow_mark: WorkflowMark | null;
  workflow_request: boolean;
}

export interface ThreadSummary {
  id: string;
  participant_a: string;
  participant_b: string;
  session_a: string | null;
  session_b: string | null;
  last_message_at: string;
}

export interface SentMessage {
  session: SessionView;
  message: Message;
}

export interface UsageLimit {
  provider: Provider;
  resets_at: string | null;
}

export type OrchestrationTaskState = "waiting" | "running" | "awaiting_review" | "succeeded" | "failed" | "blocked" | "cancelled";
export interface OrchestrationTask {
  spec: { key: string; title: string; instructions: string; acceptance_criteria: string[];
    executor: { kind: "bot"; handle: string } | { kind: "workflow"; name: string }; depends_on: string[]; files: string[] };
  state: OrchestrationTaskState;
  session_id: string | null;
  workflow_run_id: string | null;
  request_message_id: string | null;
  result_message_id: string | null;
  result: string | null;
  attachments: Attachment[];
  receipts?: RecordedReceipt[];
  inputs?: Attachment[];
  review: string | null;
  archived_at: string | null;
}
export interface OrchestrationExecution extends OrchestrationTask { session_ids: string[] }
export interface PlanFinding {
  severity: "critical" | "major" | "suggestion";
  tasks: string[]; requirements: string[];
  problem: string; consequence: string; evidence: string; recommendation: string;
}
export interface PlanReview {
  phase: "drafting" | "validating" | "reviewing" | "revising" | "blocked" | "review_limit_reached" | "awaiting_approval" | "approved";
  config: { max_rounds: number }; round: number;
  requirements: Record<string, string>; accepted: string[]; assignments: Record<string, string[]>;
  error: string | null;
  history: {
    number: number; reviewer: string; started_at: string; session_id: string; writer_response: string;
    tasks: Pick<OrchestrationTask, "spec">[];
    result: { message_id: string; receipt: RecordedReceipt; report: { summary: string; findings: PlanFinding[] } } | null;
  }[];
}
export interface Orchestration {
  id: string; project_id: string; session_id: string; request_message_id: string;
  title: string; goal: string; revision: number; status: "active" | "completed" | "cancelled";
  control?: { plan_review?: PlanReview; approved: boolean; changes_requested?: boolean; materialized: boolean; legacy: boolean; mode: "one" | "all" | null; released_task: string | null };
  tasks: OrchestrationTask[]; executions: OrchestrationExecution[];
  approvable_tasks?: string[];
  /** Of approvable_tasks, those whose result no bot review passed. */
  unreviewed_tasks?: string[];
  final_message_id: string | null; final_report: string | null; final_files: Attachment[]; final_receipts?: RecordedReceipt[];
  created_at: string; ended_at: string | null;
}

export type PartsAction = { kind: "approve_plan" | "pause" | "retry_plan_review" }
  | { kind: "revise_plan"; comment: string }
  | { kind: "start"; mode: "one" | "all" }
  | { kind: "approve_task"; task: string; result_message_id: string }
  | { kind: "revise_task"; task: string; result_message_id: string; comment: string };

export interface WorkItem {
  id: string; project_id: string; parent_id: string | null; title: string; instructions: string;
  state: "pending" | "working" | "needs_you" | "finished" | "done"; outcome: string | null;
  primary_session_id: string | null; session_ids: string[]; workflow_run_id: string | null;
  orchestration_id: string | null; execution: OrchestrationTask | null; manual_start: boolean;
  created_at: string; finished_at: string | null; archived_at: string | null;
  result_message_id: string | null; depends_on: string[];
  /** What the task's workflow run waits for, while it is paused. */
  waiting?: RunGlance;
  /** A part of a delivery, ready to start, that waits while another part of the delivery runs; or a delivery, started,
   * that waits for its turn on the project's branch. */
  waiting_turn?: boolean;
  /** A delivery that stopped after changing the code: its changes wait for the user to keep or discard them, and the
   * project's later deliveries wait until then. */
  turn_held?: boolean;
  /** The review the task asked for when it was created; it can't change once it starts. */
  review_depth: ReviewDepth;
}
/** How much review a task asks for: `none` skips a scaled loop's review when the writer's own test run stands in for it,
 * where Delivery setup allows it; `one` is one reviewer, the default. */
export type ReviewDepth = "none" | "one";
export interface NewWorkItem {
  parent_id: string | null; title?: string; instructions: string;
  executor: { kind: "bot"; handle: string } | { kind: "workflow"; name: string };
  manual_start: boolean; depends_on: string[]; files?: string[];
  /** Absent for one reviewer. */
  review_depth?: ReviewDepth;
}

/** How many approved requirements a delivery's last check covered, of how many there are. */
export interface Verified { passed: number; total: number }
/** A step on a delivery's card: done, the one it is at, still ahead, or where a delivery that ended stopped. */
export interface StepMark { name: string; state: "done" | "current" | "ahead" | "stopped" }
/** Where a delivery stands. `question` is a bot's question that waits for the user's answer, in the bot's words on one
 * line; `dialog` is a dialog in the terminal of the bot `handle` that waits for the user, without its words; `stuck`: the
 * bot `handle` can't go on, its terminal not running (it failed to start), and the user sees why on the task; `paused`
 * covers every pause but an approval; `stopped` is failed, blocked or cancelled. `part_needs_you`: the delivery is at a
 * step that runs parts, and the part that runs waits for the user (its `now` is `question`, `dialog`, `stuck`,
 * `approval` or `paused`), who answers on the part's task. */
export type DeliveryNow =
  | { kind: "not_started" }
  | { kind: "working"; step: string; round: RoundView | null }
  | { kind: "changes_requested"; step: string; round: number; max: number }
  | { kind: "question"; step: string; round: RoundView | null; handle: string; question: string }
  | { kind: "dialog"; step: string; round: RoundView | null; handle: string }
  | { kind: "stuck"; step: string; round: RoundView | null; handle: string }
  | { kind: "approval"; step: string; files: string[]; changed: boolean }
  | { kind: "paused"; glance: RunGlance }
  | { kind: "done"; verified: Verified | null }
  | { kind: "stopped"; outcome: string }
  | { kind: "part_needs_you"; part: PartNow }
  | { kind: "waits_turn"; holder: WorkItem | null; waits_for: TurnWaitsFor; ahead: number };
/** Why a delivery waits for its turn on the project's branch: the delivery that holds the turn works on the code, waits
 * for the user, waits for the user to keep or discard its changes, or is over while Sonata tidies up after it; or no
 * delivery holds it, and Sonata can't use the branch now (`branch`) or older deliveries go first (`queue`). */
export type TurnWaitsFor = "working" | "needs_you" | "keep_or_discard" | "tidying" | "branch" | "queue";
/** A part of a delivery: its place among the delivery's parts in plan order, of how many, its board task, and where its
 * run stands, read as a delivery's own `now` is. */
export interface PartNow { number: number; total: number; task: WorkItem; now: DeliveryNow }
/** The parts a delivery's step started: how many succeeded, of how many, the part whose run is on, and a part whose run
 * waits for the user. */
export interface Parts { done: number; total: number; running: PartNow | null; waiting: RunGlance | null }
/** `removing`: the delivery ended and its copy is still there, until Sonata removes it. `kept`: the delivery ended and
 * Sonata couldn't, or wouldn't, remove its copy, which stays at `path`; `error` says why, and later passes try again.
 * `handing_on`: the delivery on the project's branch is over, and Sonata tidies the branch up for the next one;
 * `hand_on_failed`: it couldn't, so later deliveries wait, `error` says why, `path` is the branch's folder, and a later
 * pass tries again. */
export type CopyState = { kind: "preparing" } | { kind: "ready" } | { kind: "failed"; error: string } | { kind: "removing" }
  | { kind: "kept"; error: string; path: string } | { kind: "removed" } | { kind: "none" } | { kind: "handing_on" }
  | { kind: "hand_on_failed"; error: string; path: string };
/** Where a delivery's turn on the project's branch stands. `held`: it stopped after changing the code, and its changes
 * wait for the user to keep or discard them; `kept` and `discarded` say which the user chose. */
export type TurnState = "waiting" | "holding" | "adopted" | "held" | "done" | "kept" | "discarded" | "failed";
/** Why a delivery's changes are held: it stopped after committing (`unfinished`), a bot also rewrote earlier deliveries'
 * changes (`rewritten`), or left the code on another branch (`moved`). */
export type TurnHold = "unfinished" | "rewritten" | "moved";
/** A delivery's turn on the project's branch. `leftovers`: the ref (`refs/sonata/leftovers/<task>`) under which the turn's
 * end saved aside work the delivery left that isn't on the branch; Keep doesn't keep it. `discarding`: a Discard of the
 * held changes began and did not finish, so only Discard goes on, and later deliveries wait until it does. */
export interface TurnGlance { state: TurnState; hold: TurnHold | null; leftovers: string | null; discarding: boolean }
/** A delivery: its root task, its route's steps and where it stands. `result` names the chat and message of the last
 * result of a finished delivery, loaded only when the user asks. */
export interface DeliveryGlance {
  task: WorkItem; route: string; steps: StepMark[]; now: DeliveryNow; parts: Parts | null; copy: CopyState;
  result: { message_id: string; session_id: string } | null;
  /** The steps whose latest result passed with checks that already failed before the change; the names are the bot's. */
  failed_before: { step: string; checks: string[] }[];
  /** Delivery setup allows draft pull requests, the delivery succeeded, and it has a branch of its own: the card may offer
   * to open its draft pull request. The engine checks the rest when asked. */
  publishable: boolean;
  /** What Sonata's last attempt to open its draft pull request did; null when it never tried. */
  publication: DeliveryPublication | null;
  /** The lessons its reviews, and its parts' reviews, suggested that wait for the user to keep or discard. */
  lessons: Lesson[];
  /** The handle of the bot whose own test run stood in for the review the task asked to skip; null when none was. */
  review_skipped: string | null;
  /** The test that showed the defect failing before the fix and passing after it, as Sonata recorded it; null until a
   * step proved it passes. */
  proof: ProofView | null;
  /** Its turn on the project's branch; null for a delivery that never asked for one. */
  turn: TurnGlance | null;
}
/** A defect fixed test first: the test's command, without quote marks; the commits where it failed and where it
 * passes; and the test's files the fix changed again, if any. */
export interface ProofView { command: string; failed_at: string; passes_at: string; changed_test: string[] }
/** What became of a lesson: a bot proposed it, and the user kept, discarded or retired it. Only kept lessons reach bots. */
export type LessonState = "proposed" | "kept" | "discarded" | "retired";
/** A short note for the bots of the project's later deliveries. `text` is the words of `author`: a bot's handle, or
 * `USER` once the user wrote or edited it (`edited`). `sent`: it reaches bots now, being kept and among the newest
 * `LESSONS_SENT` kept. The `work_item_id` to `result_message` fields say which review suggested it; null for the user's. */
export interface Lesson {
  id: string; project_id: string; text: string; author: string; state: LessonState; edited: boolean;
  work_item_id: string | null; run_id: string | null; step_id: string | null; round: number | null;
  result_message: string | null; created_at: string; decided_at: string | null; sent: boolean;
}
/** The most kept lessons that reach a delivery's bots, the newest (`LESSONS_SENT` in the engine's `model.rs`). */
export const LESSONS_SENT = 10;
/** What a bot reported broken around it with `sbot problem`, until the user dismisses it. `text` is the bot's words, at
 * most 500 characters; `handle` the bot's handle then, and `bot_id` null once the bot is deleted. The `session_id` to
 * `visit_id` fields say where it was first reported: the chat, and the task, run, step (its id in the run's definition)
 * and visit it worked in; each null outside one. `work_items`: that task, then each task above it up to the one with no
 * parent, so a delivery has the reports that list its task; empty without a task. `count`: how often the same bot
 * reported the same text in that run or chat. */
export interface ProblemReport {
  id: string; project_id: string; text: string; bot_id: string | null; handle: string;
  session_id: string | null; work_item_id: string | null; run_id: string | null; step_id: string | null;
  visit_id: string | null; work_items: string[]; count: number; first_at: string; last_at: string;
}
/** Where Sonata's attempt to open a delivery's draft pull request stands. `pushing` and `creating`: an attempt is under
 * way. `created`: Sonata opened it. `found`: an open one was there already, and Sonata pushed nothing. `uncertain`: Sonata
 * can't tell whether it was opened. `failed`: the attempt stopped before it opened anything. */
export type PublicationState = "pushing" | "creating" | "created" | "found" | "uncertain" | "failed";
/** Where Sonata's attempt to open or update the draft pull request of a project's branch stands: a delivery's states, and
 * `editing` while it rewrites the description after a push, `updated` once it brought the pull request up to date, and
 * `closed` or `merged` when the forge lists the branch's pull request so and none open. */
export type BranchPublicationState = PublicationState | "editing" | "updated" | "closed" | "merged";
/** A delivery's draft pull request, as Sonata's last attempt left it. The engine writes every field; no bot's words are in
 * it. `repository` is the forge's `host/owner/repo`; `url` is the pull request opened or found, or the closed one that
 * stopped the attempt; `error` is why it stopped, an `errors.<code>` text. `behind`: the open pull request Sonata found
 * doesn't have the commit Sonata's last check passed. `confirm_create`, only in `publishDelivery`'s answer: the last
 * attempt was uncertain, Sonata found no pull request for the branch, and opens one only when asked again with
 * `confirmCreate`. */
export interface DeliveryPublication {
  work_item_id: string; project_id: string; forge: Forge; repository: string; remote: string; remote_url: string;
  branch: string; target: string; head_sha: string | null; title: string | null; body_sha256: string | null;
  state: PublicationState; url: string | null; error: DeliveryProblem | null; behind: boolean;
  created_at: string; updated_at: string; confirm_create?: boolean;
}
/** The draft pull request of a project's branch, as Sonata's last attempt to open or update it left it. The engine writes
 * every field; no bot's words are in it. `unpublished` counts the finished deliveries on the branch that the pull request
 * lacks. `confirm_create`, only in `publishProjectBranch`'s answer, is read as a delivery's. `unchanged`, only in that
 * answer too: the pull request already had every finished delivery, so the attempt pushed and rewrote nothing, and `state`
 * stays what the last attempt that changed it said. */
export interface BranchPublication {
  branch_id: string; project_id: string; forge: Forge; repository: string; remote: string; remote_url: string;
  branch: string; target: string; number: string | null; opened: boolean; head_sha: string | null; head_turn: string | null;
  title: string | null; body_sha256: string | null; state: BranchPublicationState; url: string | null;
  error: DeliveryProblem | null; behind: boolean; created_at: string; updated_at: string; unpublished: number;
  confirm_create?: boolean; unchanged?: boolean;
}
/** The branch a project's deliveries take turns on, as the Overview's branch panel shows it. `branch` and `path` are for
 * whoever set up the project, under Details; `problem` is Sonata's own error, which names folders and Git. `deliveries`
 * counts the finished ones that changed the code on it; one that works on it now is not counted until its turn ends.
 * `working`: the title of the delivery that works on it now, null when none does. `busy`: a delivery holds the turn or
 * waits for Keep or Discard, so Start a new branch is refused. */
export interface ProjectBranchView {
  id: string; branch: string; base_branch: string; path: string;
  status: "creating" | "ready" | "retiring" | "retired" | "failed"; problem: string | null; deliveries: number;
  working: string | null; busy: boolean; publishable: boolean; publication: BranchPublication | null;
}
/** A branch the project left for a new one: the finished deliveries on it, counted as a current branch's are, and its
 * pull request, null when Sonata never tried to open one; it has an address only once one was opened or found. `branch`
 * is for whoever set up the project, under Details. `retired_at` is null while Sonata still puts it away. */
export interface EarlierBranch {
  id: string; branch: string; retired_at: string | null; deliveries: number; publication: BranchPublication | null;
}
/** A delivery's draft pull request as its task shows it, read as the Overview's card reads it. */
export interface PublicationView { publishable: boolean; publication: DeliveryPublication | null }
/** A delivery made with an earlier Development pack, to read only: its tasks, the root first. */
export interface EarlierDelivery { title: string; root_task_id: string; tasks: WorkItem[] }
/** `needs_you`: the tasks that wait for the user, as the board shows them, but a delivery that waits only through the part
 * that runs is listed by that part alone; and the deliveries whose changes wait for the user to keep or discard them.
 * `branch` is the project's branch its deliveries take turns on, null when it has none. */
export interface ProjectOverview {
  deliveries: DeliveryGlance[]; earlier: EarlierDelivery[]; needs_you: WorkItem[]; waiting: WorkItem[];
  branch: ProjectBranchView | null; earlier_branches: EarlierBranch[];
}

/** A Delivery role: the bot that writes the code, the one that reviews it, or the one that tests the result. */
export type DeliveryRole = "writer" | "reviewer" | "qa";
/** How a project delivers code, set up once per project. Role values are bot ids of the project. */
export interface DeliveryRoles { writer: string | null; reviewer: string | null; qa: string | null }
export type Forge = "github" | "gitlab";
/** Permission to open draft pull requests. The engine records `remote_url`, `repository` and `allowed_at`. */
export interface Publication {
  forge: Forge; remote: string; target: string; remote_url: string; repository: string; allowed_at: string;
}
export interface DeliverySettings {
  repository: string; base_branch: string; separate_copies: boolean; workflows: string[];
  qa_guide?: Record<string,string>;
  test_command: string; test_environment: string; browser_qa: boolean; roles: DeliveryRoles;
  publication?: Publication;
  /** Tasks may ask for no review of a small change, where the writer's own test run stands in for it. Absent when off. */
  allow_no_review?: boolean;
}
export interface PublicationInput { forge: Forge; remote: string; target: string }
export interface DeliverySettingsInput extends Omit<DeliverySettings, "publication"> {
  publication: PublicationInput | null;
}
/** A rule of the saved settings that a later bot or workflow edit broke: an `errors.<code>` text. */
export interface DeliveryProblem { code: string; params: Record<string, string> }
export type SetupStatus = "not_checked" | "checking" | "passed" | "problems" | "outdated";
export type CheckItemName = "startup" | "shutdown" | "sign_in" | "journeys" | "diagnostics" | "documentation" | "repository" | "copy" | "roles" | "publication" | "forge" | "tests" | "browser";
/**
 * One thing the setup check looked at. `problems` are rules it found broken (`errors.<code>` texts); `detail` is
 * Git's or the bot's own words, shown as is; `missing` means the check task did not report this check.
 * `already_failing`: the tests ran here and some fail already, a notice that deliveries rely on, not a problem.
 * `warning`: passes, with advice the admin may act on (`problems`): the AI company rules the role bots break.
 */
export interface CheckItem {
  name: CheckItemName; result: "passed" | "failed" | "skipped" | "already_failing" | "warning"; detail: string | null;
  problems: DeliveryProblem[]; evidence: Attachment[]; missing?: boolean;
}
/** An MCP server the user added to their own setup of a bot's CLI, by name only: that CLI's bots can use its tools. */
export interface McpServer { name: string; provider: Provider }
/**
 * The last setup check, in item order. While its task runs (`checking`), `tests` and `browser` are not in `items`
 * unless they were skipped; `task_id` is the "Check delivery setup" task on the board. `mcp_servers`, when the check
 * found any, are the user's own MCP servers for the delivery bots' CLIs: a notice, not a problem. `reported_by` is the
 * handle of the bot whose words the `tests` and `browser` items quote, while that bot is there.
 */
export interface SetupCheck {
  status: SetupStatus; checked_at: string | null; items: CheckItem[]; task_id: string | null; mcp_servers?: McpServer[];
  reported_by?: string;
}
export interface DeliveryView {
  settings: DeliverySettings | null; problems: DeliveryProblem[]; check: SetupCheck; copies: number;
}

/** `project_id` names the project an event belongs to; it is null or absent when the event may touch any project. */
export type UiEvent = { project_id?: string | null } & (
  | { type: "message_added"; message: Message }
  | { type: "message_updated"; message: Message }
  | { type: "bot_status"; bot_id: string; status: BotStatus }
  | { type: "session_status"; session_id: string; bot_id: string; status: BotStatus }
  | { type: "session_added"; session: SessionView }
  | { type: "session_updated"; session: SessionView }
  | { type: "session_removed"; session_id: string; bot_id: string; thread_ids: string[] }
  | { type: "paused"; paused: boolean }
  | { type: "usage_limits"; limits: UsageLimit[] }
  | { type: "projects_changed" }
  | { type: "skills_changed" }
  | { type: "bot_added"; bot: BotView }
  | { type: "bot_updated"; bot: BotView }
  | { type: "tasks_changed" }
  | { type: "workflows_changed" }
  | { type: "work_items_changed"; project_id: string | null }
  | { type: "orchestration_changed"; project_id: string; run_id: string }
  | { type: "lessons_changed"; project_id: string }
  | { type: "problems_changed"; project_id: string }
  | {
      type: "workflow_run_changed";
      project_id: string | null;
      run_id: string;
      name: string;
      status: RunStatus;
      pause: PauseReason | null;
      step: string | null;
      session_ids: string[];
      /** The question the run waits for the user to answer. */
      question?: string;
      /** The Delivery role the step takes its bot from. */
      role?: DeliveryRole;
    }

);

/** Whether `event` belongs to a project other than `projectId`. An event with no project may touch any project. */
export function ofOtherProject(event: UiEvent, projectId: string | undefined): boolean {
  return !!projectId && !!event.project_id && event.project_id !== projectId;
}

export interface Task {
  project_id: string;
  id: string;
  name: string;
  bot_id: string;
  prompt: string;
  every_days: number;
  at: string;
  starts_on: string;
  enabled: boolean;
  next_run_at: string | null;
  last_run_at: string | null;
  last_run_session: string | null;
  skipped_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface NewTask {
  name: string;
  bot_id: string;
  prompt: string;
  every_days: number;
  at: string;
  starts_on: string | null;
}

export interface WorkflowPos {
  x: number;
  y: number;
}

export interface WorkflowArrow {
  to: string;
  outcome: string | null;
}

export type StepKind = "bot" | "approval";

/** What a passed verdict proves of a defect: its new test fails first, or passes after the fix. */
export type Proof = "fails_first" | "passes_after";

/** A verdict step's rule: `receipt` moves the run on only with test evidence. `covers_approved`, which needs a
 * receipt, moves it on with passed only once the receipt covers every requirement the user approved in the run.
 * `proves`: a passed verdict proves a defect from its receipt and the commits; absent when it proves none. */
export interface VerdictRule {
  evidence: "none" | "receipt";
  covers_approved?: boolean;
  proves?: Proof;
}

/** The step a review step checks, and the rounds before the run asks the user. `lessons`: from round 2 on, the review
 * step may suggest a lesson with a passed verdict, for the user to keep; absent when it may not. `scaled`: a task may ask
 * to skip this review; absent when it may not. */
export interface ReviewLoop {
  maker: string;
  max_rounds: number;
  lessons?: boolean;
  scaled?: boolean;
}

/** The gate fields are absent on a step without gates; an approval step has `bot_id` "". A step with a `role` takes
 * the bot the Delivery setup chose for it, and has `bot_id` "" in a saved workflow. */
export interface WorkflowStep {
  quality?: "plan" | "implement" | "review" | "verify" | "reproduce" | "confirm" | "fix" | "specify" | "review_spec";
  automatic_child_review?: boolean;
  plan_review?: { role: "reviewer"; max_rounds: number; instructions: string };
  id: string;
  name: string;
  bot_id: string;
  instructions: string;
  arrows: WorkflowArrow[];
  pos: WorkflowPos | null;
  kind?: StepKind;
  verdict?: VerdictRule | null;
  review?: ReviewLoop | null;
  independent_of?: string[];
  role?: DeliveryRole;
}

export interface WorkflowDef {
  version: number;
  start: string | null;
  steps: WorkflowStep[];
  start_pos: WorkflowPos | null;
  done_pos: WorkflowPos | null;
}

export interface Workflow {
  project_id: string;
  id: string;
  name: string;
  when_to_use: string;
  def: WorkflowDef;
  created_at: string;
  updated_at: string;
}

export interface NewWorkflow {
  name: string;
  when_to_use: string;
  def: WorkflowDef;
}

export type RunStatus = "running" | "paused" | "finished" | "stopped";

/** A step's verdict on its own or another step's work. */
export type Verdict = "passed" | "changes_needed" | "blocked" | "failed";

/** The user's answer at an approval step. */
export type ApprovalAnswer = "approved" | "changes_requested";

export type PauseReason =
  | { kind: "visit_cap"; step_id: string }
  | { kind: "no_result"; step_id: string }
  | { kind: "bot_missing"; step_id: string }
  /** The approval step waits for the user, also to approve a changed file again. */
  | { kind: "approval"; step_id: string }
  /** The result of `step_id` asked the user a question only they can settle. */
  | { kind: "decision"; step_id: string; decision_id: string }
  /** The review step still asked for changes once its rounds were used up. */
  | { kind: "review_rounds"; step_id: string; rounds: number }
  /** The step reported a verdict that has no arrow. */
  | { kind: "verdict"; step_id: string; verdict: Verdict }
  /** The step cannot start: its bot's AI company is the other step's, or unknown. */
  | { kind: "not_independent"; step_id: string; other_step_id: string };

export interface WorkflowRun {
  project_id: string;
  id: string;
  workflow_id: string | null;
  name: string;
  def: WorkflowDef;
  request: string;
  request_files: string[];
  opener_session: string | null;
  /** The handle of the bot that wrote the request ("" once it was already gone); null when the user did. */
  request_by: string | null;
  root_session: string | null;
  status: RunStatus;
  pause: PauseReason | null;
  extra_visits: Record<string, number>;
  created_at: string;
  ended_at: string | null;
}

export interface Visit {
  id: string;
  run_id: string;
  ord: number;
  step_id: string;
  n: number;
  session_id: string | null;
  request_message: string;
  result_message: string | null;
  outcome: string | null;
  verdict: Verdict | null;
  reminded: boolean;
  started_at: string;
  ended_at: string | null;
}

/** A run with its visits, in order, and the ids of the review visits the
 * user went on past with Continue anyway. */
export interface RunView {
  run: WorkflowRun;
  visits: Visit[];
  overrides: string[];
}

/** A review loop's round; `step` is the review step's name. */
export interface RoundView {
  step: string;
  round: number;
  max: number;
}

/** Where two bots that should use different AI companies stand now: both
 * still use `vendor`; Sonata can't tell the company of the bot with handle
 * `bot` ("" for a removed bot); or they differ now. Only a run an earlier
 * version of Sonata paused on them has one, and Check again opens its step
 * whatever they use. */
export type IndependenceNow =
  | { kind: "same_company"; vendor: string }
  | { kind: "unknown"; bot: string }
  | { kind: "fixed" };

/** Two steps that should use different AI companies, by name, that an
 * earlier version of Sonata paused a run on; their bots' handles ("" for a
 * removed bot) and where they stand now. */
export interface IndependenceView {
  step: string;
  other: string;
  bot: string;
  other_bot: string;
  now: IndependenceNow;
}

export interface ApprovedFile {
  name: string;
  sha256: string;
}

/** What the user approves: `artifacts` are the attachments of
 * `request_message_id`, in order; `changed` names the files that changed
 * since the user last approved them, and `removed` those removed from the
 * code since. No artifacts: the text of the result `result_message_id`. */
export interface ApprovalView {
  inferred?: string[];
  approval_id: string;
  step: string;
  instructions: string;
  request_message_id: string;
  artifacts: ApprovedFile[];
  changed: string[];
  removed: string[];
  source_step: string | null;
  result_message_id: string | null;
}

/** A question a step's result asked the user; the result explains it. */
export interface DecisionView {
  decision_id: string;
  step: string;
  handle: string;
  question: string;
  options: string[];
  result_message_id: string;
}

/** The step a request for changes at the approval that stands sends the work back to, with its bot's handle ("" for a
 * removed bot). */
export interface SendBackView {
  step: string;
  handle: string;
}

export interface RunGlance {
  mandatory_review?: boolean;
  run_id: string;
  name: string;
  status: RunStatus;
  step: string | null;
  handle: string | null;
  visit: number;
  pause: PauseReason | null;
  outcomes: string[];
  holder: string | null;
  /** The open or held step reports a verdict: the user cannot pick an outcome for it. */
  gated: boolean;
  round: RoundView | null;
  independence: IndependenceView | null;
  approval: ApprovalView | null;
  decision: DecisionView | null;
  /** The Delivery role the step the run is at takes its bot from. Check again gives such a step whose bot was
   * deleted the bot its role has now. */
  role: DeliveryRole | null;
  /** Where the user may send the work back while a step's blocked or failed verdict holds the run after an approval. */
  send_back: SendBackView | null;
}

export type MarkRole = "request" | "reminder" | "result" | "finished";

export interface WorkflowMark {
  run_id: string;
  visit_id: string;
  workflow: string;
  step: string;
  visit: number;
  role: MarkRole;
  outcome: string | null;
  verdict?: Verdict;
}

export interface CreateBotInput {
  display_name: string;
  color: string;
  provider?: Provider | null;
  model: string | null;
  /** None: the CLI's own setting. */
  effort?: string | null;
  instructions: string;
  skill_ids: string[];
}

export type SkillSource = "written" | "imported";

export interface Skill {
  id: string;
  slug: string;
  name: string;
  description: string;
  source: SkillSource;
  created_at: string;
  updated_at: string;
}

export interface SkillView extends Skill {
  used_by: string[];
}

export interface SkillInput {
  name: string;
  description: string;
  body: string;
}

export const USER = "user";

export interface ProviderStatus {
  provider: Provider;
  path: string | null;
  version: string | null;
  logged_in: boolean | null;
}

export interface HerdrStatus {
  path: string;
  version: string | null;
  protocol: number | null;
  error: string | null;
}

export interface AppSettings {
  automatic_updates: boolean;
  hop_limit: number;
  bots_root: string;
  logs_dir: string;
  bots_exist: boolean;
  setup_done: boolean;
  onboarding_pending: boolean;
  language: string;
  language_resolved: string;
  language_system: string;
  project_folder: string | null;
}

export interface Placement {
  x: number;
  y: number;
  width: number;
  height: number;
  viewport_width: number;
  viewport_height: number;
}

export interface PageState {
  url: string;
  title: string;
  loading: boolean;
}

export interface PickedElement {
  url: string;
  title: string;
  selector: string;
  tag: string;
  text: string;
  html: string;
}

export interface BrowserPick {
  comment: string;
  element: PickedElement;
}

export interface PickStrings {
  hint: string;
  placeholder: string;
  keys: string;
  send: string;
  sending: string;
  failed: string;
  noTarget: string;
  tooLong: string;
}

export interface PickBoxState {
  target: string | null;
  strings: PickStrings | null;
  status: "idle" | "sending" | "failed";
  generation: number;
}

export type ImportMode = "add_new" | "add_and_replace";
export type ItemStatus =
  | { kind: "new" }
  | { kind: "unchanged" }
  | { kind: "different" }
  | { kind: "invalid"; code: string; params: Record<string, string> };
export interface PlannedItem {
  name: string;
  target: string;
  status: ItemStatus;
}
export interface ImportProvider { provider: Provider; model: string | null }
export type ImportProviders = Record<string, ImportProvider>;
export interface ImportProviderChoice { handle: string; provider: Provider | null; model: string | null }
export interface ImportPreview {
  providers?: ImportProviderChoice[];
  can_add_new?: boolean;
  can_replace?: boolean;
  token: string;
  skills: PlannedItem[];
  bots: PlannedItem[];
  workflows: PlannedItem[];
}
export interface ExportSummary {
  bots: number;
  skills: number;
  workflows: number;
}
export interface ImportReport {
  written: { kind: "skill" | "bot" | "workflow"; name: string; replaced: boolean }[];
  backup: { file_name: string; kept_at: string | null } | null;
  error: { code: string; params: Record<string, string> } | null;
}
export type ImportOutcome = { outcome: "changed"; preview: ImportPreview } | { outcome: "done"; report: ImportReport };

export type BuiltinPack = "development-delivery";
export interface BuiltinPackPreview {
  preview: ImportPreview;
  changes: {
    kind: "skill" | "bot" | "workflow";
    name: string;
    changed_fields: string[];
    changed_files: string[];
    affected_projects: string[];
  }[];
  /** Workflows of an earlier version of the pack in this project, which installing removes. */
  retired: string[];
  /** Handles of an earlier version's helpers that the pack no longer uses; they are kept, with their chats. */
  unused: string[];
  /** Unfinished tasks that run the retired workflows; `project` names another project that shares the skill. */
  old_tasks: { id: string; title: string; project: string | null }[];
  workflow_id: string | null;
}
export type BuiltinPackOutcome =
  | { outcome: "changed"; preview: BuiltinPackPreview }
  | { outcome: "done"; report: ImportReport; preview: BuiltinPackPreview };

export type DependencyChoice = "keep_local" | "replace";
export interface WorkflowImportRequest {
  providers?: ImportProviders;
  workflow: string;
  workflow_choice: DependencyChoice | null;
  new_name: string | null;
  bots: Record<string, DependencyChoice>;
  skills: Record<string, DependencyChoice>;
}
export interface WorkflowFileEntry {
  name: string;
  when_to_use: string;
  steps: number;
}
export interface WorkflowImportItem extends PlannedItem {
  kind: "workflow" | "bot" | "skill";
  action: "add" | "replace" | "reuse" | "choose" | "blocked";
  can_keep: boolean;
  required_by: string[];
  changed_fields: string[];
  changed_files: string[];
  used_by_bots: string[];
  used_by_workflows: string[];
}
export interface WorkflowImportPreview {
  providers?: ImportProviderChoice[];
  token: string;
  items: WorkflowImportItem[];
  can_import: boolean;
}
export type WorkflowImportOutcome =
  { outcome: "changed" | "blocked"; preview: WorkflowImportPreview } | { outcome: "done"; report: ImportReport };

export interface OnboardingProfile { job: string; tasks: string }
export interface OnboardingProgress {
  profile: OnboardingProfile;
  stage: "profile" | "workspace" | "suggestions" | "ready";
  project: ProjectInput | null;
  selected: string[];
  skip: boolean;
}
export interface OnboardingBot {
  handle: string; name: string; color: string; provider: Provider;
  model: string | null; checkout: boolean; master: boolean; skills: string[]; instructions: string;
}
export interface OnboardingSkill {
  slug: string; name: string; description: string;
  files: { path: string; text?: string; executable?: boolean; base64?: string }[];
}
export interface OnboardingWorkflow {
  name: string; when_to_use: string;
  definition: { version: number; start: string | null; steps: {
    id: string; name: string; bot: string | null; instructions: string;
    arrows: { to: string; outcome: string | null }[];
  }[] };
}
export interface OnboardingConfig {
  bots: OnboardingBot[]; skills: OnboardingSkill[]; workflows: OnboardingWorkflow[];
}
export interface OnboardingProposal extends Omit<OnboardingConfig, "workflows"> {
  workflows: (OnboardingWorkflow & { expected_output: string; requirements: string[] })[];
}
export interface OnboardingState {
  progress: OnboardingProgress;
  status: "idle" | "generating" | "ready" | "applying" | "partial" | "complete" | "failed" | "cancelled";
  generation: string | null; session_id: string | null; message_id: string | null;
  proposal: OnboardingProposal | null; bundle: OnboardingConfig | null;
  error: { code: string; params?: Record<string, string> } | null;
}
export interface OnboardingCreated { kind: "skill" | "bot" | "workflow"; id: string; name: string }
export interface OnboardingPreview {
  token: string; selected: string[]; config: OnboardingConfig; created: OnboardingCreated[];
}
export interface OnboardingApplyResult { state: OnboardingState; created: OnboardingCreated[]; changed: boolean }

import type { Change, HubData, Roadmap, RunRow, RunDetail, Filter, Specification } from "./hub/types";

export function projectApi(projectId?: string) {
  const invoke = <T>(command: string, args?: Record<string, unknown>): Promise<T> =>
    tauriInvoke<T>(command, { ...(projectId ? { projectId } : {}), ...args });
  return {
  /** The project these calls read and change; undefined when they name none. */
  projectId,
  getOnboarding: () => invoke<OnboardingState>("get_onboarding"),
  saveOnboarding: (progress: OnboardingProgress) => invoke<OnboardingState>("save_onboarding", { progress }),
  generateOnboarding: () => invoke<OnboardingState>("generate_onboarding"),
  cancelOnboarding: () => invoke<OnboardingState>("cancel_onboarding"),
  previewOnboarding: (selected: string[]) => invoke<OnboardingPreview>("preview_onboarding", { selected }),
  applyOnboarding: (selected: string[], token: string) => invoke<OnboardingApplyResult>("apply_onboarding", { selected, token }),
  finishOnboarding: () => invoke<void>("finish_onboarding"),
  listProjects: () => invoke<Project[]>("list_projects"),
  createProject: (input: ProjectInput) => invoke<Project>("create_project", { input }),
  updateProject: (projectId: string, input: ProjectInput) => invoke<Project>("update_project", { projectId, input }),
  archiveProject: (projectId: string) => invoke<Project>("archive_project", { projectId }),
  restoreProject: (projectId: string) => invoke<Project>("restore_project", { projectId }),
  finishProjectSetup: (input: ProjectInput) => invoke<Project>("finish_project_setup", { input }),
  listBots: () => invoke<BotView[]>("list_bots"),
  createBot: (input: CreateBotInput) => invoke<Bot>("create_bot", { input }),
  listSessions: () => invoke<SessionView[]>("list_sessions"),
  listWorkItems: () => invoke<WorkItem[]>("list_work_items"),
  projectHub: () => invoke<HubData>("project_hub"),
  projectRoadmap: () => invoke<Roadmap>("project_roadmap"),
  changeRoadmap: (change: Change) => invoke<string>("change_roadmap", { change }),
  workflowHistory: (filter: Filter) => invoke<RunRow[]>("workflow_history", { filter }),
  runDetail: (runId: string) => invoke<RunDetail>("run_detail", { runId }),
  hubMessage: (messageId: string) => invoke<Message | null>("hub_message", { messageId }),
  specificationText: (spec: Specification) => invoke<string | null>("specification_text", {
    runId: spec.run, messageId: spec.message, index: spec.index,
  }),
  planDetail: (planId: string) => invoke<Orchestration>("plan_detail", { planId }),
  projectOverview: () => invoke<ProjectOverview>("project_overview"),
  getDeliverySettings: () => invoke<DeliveryView>("get_delivery_settings"),
  saveDeliverySettings: (input: DeliverySettingsInput) => invoke<DeliveryView>("save_delivery_settings", { input }),
  /** `title` names the check task on the board, in the user's language. */
  checkDeliverySetup: (title: string) => invoke<DeliveryView>("check_delivery_setup", { title }),
  /** Opens the finished delivery `taskId`'s draft pull request, from the PM's button. With `confirmCreate`, the PM
   * confirmed opening one after an uncertain attempt found none. */
  publishDelivery: (taskId: string, confirmCreate: boolean) =>
    invoke<DeliveryPublication>("publish_delivery", { taskId, confirmCreate }),
  getDeliveryPublication: (taskId: string) => invoke<PublicationView>("get_delivery_publication", { taskId }),
  /** Keeps the changes of the held delivery `taskId`: later deliveries build on them. */
  keepDeliveryChanges: (taskId: string) => invoke<void>("keep_delivery_changes", { taskId }),
  /** Takes the changes of the held delivery `taskId` off the project's branch. */
  discardDeliveryChanges: (taskId: string) => invoke<void>("discard_delivery_changes", { taskId }),
  /** Puts the project's branch `branchId` away: the next delivery starts a new one from the base branch. */
  startNewProjectBranch: (branchId: string) => invoke<void>("start_new_project_branch", { branchId }),
  /** Opens or updates the draft pull request of the project's branch `branchId`, from the PM's button; `confirmCreate`
   * as `publishDelivery`'s. */
  publishProjectBranch: (branchId: string, confirmCreate: boolean) =>
    invoke<BranchPublication>("publish_project_branch", { branchId, confirmCreate }),
  /** The project's lessons in the Lessons list's order. Each change answers with the whole list again. */
  lessons: () => invoke<Lesson[]>("list_lessons"),
  /** Adds a lesson the user wrote; it is kept at once. */
  addLesson: (text: string) => invoke<Lesson[]>("add_lesson", { text }),
  keepLesson: (lessonId: string) => invoke<Lesson[]>("keep_lesson", { lessonId }),
  discardLesson: (lessonId: string) => invoke<Lesson[]>("discard_lesson", { lessonId }),
  retireLesson: (lessonId: string) => invoke<Lesson[]>("retire_lesson", { lessonId }),
  /** Gives lesson `lessonId` the user's `text`: from then on it is the user's. */
  editLesson: (lessonId: string, text: string) => invoke<Lesson[]>("edit_lesson", { lessonId, text }),
  deleteLesson: (lessonId: string) => invoke<Lesson[]>("delete_lesson", { lessonId }),
  /** The project's open problem reports, the last reported first: all of them, or with `taskId` those of that task and
   * its subtasks. */
  problems: (taskId?: string) => invoke<ProblemReport[]>("list_problems", { taskId: taskId ?? null }),
  /** Dismisses the open problem report `problemId`; answers with the project's open reports. */
  dismissProblem: (problemId: string) => invoke<ProblemReport[]>("dismiss_problem", { problemId }),
  createWorkItem: (input: NewWorkItem, feature?: string) => invoke<WorkItem>("create_work_item", { input, ...(feature ? { feature } : {}) }),
  startWorkItem: (taskId: string) => invoke<void>("start_work_item", { taskId }),
  controlParts: (runId: string, revision: number, action: PartsAction) =>
    invoke<Orchestration>("control_parts", { runId, revision, action }),
  archiveWorkItem: (taskId: string, archived: boolean) => invoke<void>("archive_work_item", { taskId, archived }),
  cancelWorkItem: (taskId: string) => invoke<void>("cancel_work_item", { taskId }),
  listOrchestrations: () => invoke<Orchestration[]>("list_orchestrations"),
  cancelOrchestration: (runId: string, task: string | null = null) => invoke<void>("cancel_orchestration", { runId, task }),
  archiveOrchestrationTask: (runId: string, task: string, archived: boolean) => invoke<void>("archive_orchestration_task", { runId, task, archived }),
  getSessionMessages: (sessionId: string) => invoke<Message[]>("get_session_messages", { sessionId }),
  sendMessage: (botId: string, sessionId: string | null, body: string, files: string[] = []) =>
    invoke<SentMessage>("send_message", { botId, sessionId, body, files }),
  cancelMessage: (messageId: string) => invoke<Message>("cancel_message", { messageId }),
  retryMessage: (messageId: string) => invoke<Message>("retry_message", { messageId }),
  stopTurn: (sessionId: string) => invoke<void>("stop_turn", { sessionId }),
  answerDialog: (sessionId: string, answer: DialogAnswer) => invoke<void>("answer_dialog", { sessionId, answer }),
  sessionSnapshot: (sessionId: string) => invoke<string | null>("session_snapshot", { sessionId }),
  sessionTerminal: (sessionId: string) => invoke<string | null>("session_terminal", { sessionId }),
  restartSession: (sessionId: string) => invoke<void>("restart_session", { sessionId }),
  stopSession: (sessionId: string) => invoke<void>("stop_session", { sessionId }),
  removeSession: (sessionId: string) => invoke<string[]>("remove_session", { sessionId }),
  renameSession: (sessionId: string, name: string) => invoke<SessionView>("rename_session", { sessionId, name }),
  sessionActivity: (sessionIds: string[]) => invoke<SessionActivity[]>("session_activity", { sessionIds }),
  sessionGlances: (sessionIds: string[]) => invoke<Glance[]>("session_glances", { sessionIds }),
  markSessionSeen: (sessionId: string) => invoke<void>("mark_session_seen", { sessionId }),
  archiveSession: (sessionId: string) => invoke<string[]>("archive_session", { sessionId }),
  restoreSession: (sessionId: string) => invoke<string[]>("restore_session", { sessionId }),
  getPaused: () => invoke<boolean>("get_paused"),
  setPaused: (paused: boolean) => invoke<void>("set_paused", { paused }),
  usageLimits: () => invoke<UsageLimit[]>("usage_limits"),
  tryUsageLimitNow: (provider: Provider) => invoke<void>("try_usage_limit_now", { provider }),
  listBotThreads: () => invoke<ThreadSummary[]>("list_bot_threads"),
  getThreadMessages: (threadId: string) => invoke<Message[]>("get_thread_messages", { threadId }),
  receiptRecords: (messageId: string) => invoke<RecordedReceipt[]>("receipt_records", { messageId }),
  receiptArtifacts: (messageId: string) => invoke<ReceiptArtifactState[]>("receipt_artifacts", { messageId }),
  openReceiptArtifact: (messageId: string, receiptId: string, index: number, reveal: boolean) =>
    invoke<void>("open_receipt_artifact", { messageId, receiptId, index, reveal }),
  openAttachment: (messageId: string, index: number, reveal: boolean) =>
    invoke<void>("open_attachment", { messageId, index, reveal }),
  updateBot: (botId: string, input: CreateBotInput) => invoke<Bot>("update_bot", { botId, input }),
  deleteBot: (botId: string) => invoke<void>("delete_bot", { botId }),
  openBotFolder: (botId: string) => invoke<void>("open_bot_folder", { botId }),
  openBotsFolder: () => invoke<void>("open_bots_folder"),
  openLogsFolder: () => invoke<void>("open_logs_folder"),
  openProjectFolder: () => invoke<void>("open_project_folder"),
  listSkills: () => invoke<SkillView[]>("list_skills"),
  createSkill: (input: SkillInput) => invoke<Skill>("create_skill", { input }),
  importSkill: (path: string) => invoke<Skill>("import_skill", { path }),
  getSkillBody: (skillId: string) => invoke<string>("get_skill_body", { skillId }),
  updateSkill: (skillId: string, input: SkillInput) => invoke<Skill>("update_skill", { skillId, input }),
  deleteSkill: (skillId: string) => invoke<void>("delete_skill", { skillId }),
  openSkillsFolder: () => invoke<void>("open_skills_folder"),
  listTasks: () => invoke<Task[]>("list_tasks"),
  createTask: (input: NewTask) => invoke<Task>("create_task", { input }),
  updateTask: (taskId: string, input: NewTask) => invoke<Task>("update_task", { taskId, input }),
  setTaskEnabled: (taskId: string, enabled: boolean) => invoke<Task>("set_task_enabled", { taskId, enabled }),
  deleteTask: (taskId: string) => invoke<void>("delete_task", { taskId }),
  runTaskNow: (taskId: string) => invoke<SessionView>("run_task_now", { taskId }),

  listWorkflows: () => invoke<Workflow[]>("list_workflows"),
  createWorkflow: (input: NewWorkflow) => invoke<Workflow>("create_workflow", { input }),
  updateWorkflow: (workflowId: string, input: NewWorkflow) =>
    invoke<Workflow>("update_workflow", { workflowId, input }),
  deleteWorkflow: (workflowId: string) => invoke<void>("delete_workflow", { workflowId }),
  requestWorkflow: (body: string) => invoke<SentMessage>("request_workflow", { body }),
  getWorkflowRun: (runId: string) => invoke<RunView>("get_workflow_run", { runId }),
  anotherRound: (runId: string) => invoke<void>("another_round", { runId }),
  pickOutcome: (runId: string, outcome: string | null) => invoke<void>("pick_outcome", { runId, outcome }),
  answerApproval: (runId: string, approvalId: string, answer: ApprovalAnswer, comment: string | null) =>
    invoke<void>("answer_approval", { runId, approvalId, answer, comment }),
  answerDecision: (runId: string, decisionId: string, answer: string) =>
    invoke<void>("answer_decision", { runId, decisionId, answer }),
  retryStep: (runId: string, note: string | null) => invoke<void>("retry_step", { runId, note }),
  continueAnyway: (runId: string, note: string) => invoke<void>("continue_anyway", { runId, note }),
  sendBack: (runId: string, note: string) => invoke<void>("send_back", { runId, note }),
  remindStep: (runId: string) => invoke<void>("remind_step", { runId }),
  stopRun: (runId: string) => invoke<void>("stop_run", { runId }),
  getSettings: () => invoke<AppSettings>("get_settings"),
  setAutomaticUpdates: (enabled: boolean) => invoke<void>("set_automatic_updates", { enabled }),
  setHopLimit: (limit: number) => invoke<void>("set_hop_limit", { limit }),
  setLanguage: (choice: string) => invoke<string>("set_language", { choice }),
  setBrowserShown: (shown: boolean) => invoke<void>("set_browser_shown", { shown }),
  setBotsRoot: (path: string) => invoke<void>("set_bots_root", { path }),
  setProjectFolder: (path: string) => invoke<string[]>("set_project_folder", { path }),
  exportWorkflowConfig: (workflowId: string, path: string) =>
    invoke<ExportSummary>("export_workflow_config", { workflowId, path }),
  workflowsInConfig: (path: string) => invoke<WorkflowFileEntry[]>("workflows_in_config", { path }),
  previewWorkflowImport: (path: string, request: WorkflowImportRequest) =>
    invoke<WorkflowImportPreview>("preview_workflow_import", { path, request }),
  importWorkflowConfig: (path: string, request: WorkflowImportRequest, token: string) =>
    invoke<WorkflowImportOutcome>("import_workflow_config", { path, request, token }),
  exportConfig: (path: string) => invoke<ExportSummary>("export_config", { path }),
  previewConfigImport: (path: string, providers: ImportProviders = {}) => invoke<ImportPreview>("preview_config_import", { path, providers }),
  importConfig: (path: string, mode: ImportMode, token: string, providers: ImportProviders = {}) =>
    invoke<ImportOutcome>("import_config", { path, mode, token, providers }),
  previewBuiltinPack: (pack: BuiltinPack, providers: ImportProviders = {}) =>
    invoke<BuiltinPackPreview>("preview_builtin_pack", { pack, providers }),
  installBuiltinPack: (pack: BuiltinPack, mode: ImportMode, token: string, providers: ImportProviders) =>
    invoke<BuiltinPackOutcome>("install_builtin_pack", { pack, mode, token, providers }),
  finishSetup: (projectFolder: string | null) => invoke<void>("finish_setup", { projectFolder }),
  detectProviders: () => invoke<ProviderStatus[]>("detect_providers"),
  /** The effort levels a bot of `provider` with `model` (null: the tool's default) can have, lowest first: the model's
   * own, from the tool's list of models, when the engine can read it, else the tool's fixed levels. */
  effortLevels: (provider: Provider, model: string | null) => invoke<string[]>("effort_levels", { provider, model }),
  herdrStatus: () => invoke<HerdrStatus>("herdr_status"),
  omarchyTheme: () => readOmarchyTheme(),
  onOmarchyTheme: (handler: (palette: OmarchyPalette | null) => void) => onOmarchyTheme(handler),
  onOpenSettings: (handler: () => void): Promise<UnlistenFn> => listen("open-settings", () => handler()),
  onOpenAbout: (handler: () => void): Promise<UnlistenFn> => listen("open-about", () => handler()),
  onToggleBrowser: (handler: () => void): Promise<UnlistenFn> => listen("toggle-browser", () => handler()),
  browserOpen: (url: string, rect: Placement) => invoke<PageState>("browser_open", { url, rect }),
  browserNavigate: (address: string, rect: Placement) => invoke<void>("browser_navigate", { address, rect }),
  browserShow: (rect: Placement) => invoke<PageState | null>("browser_show", { rect }),
  browserBack: () => invoke<void>("browser_back"),
  browserForward: () => invoke<void>("browser_forward"),
  browserReload: () => invoke<void>("browser_reload"),
  browserPlace: (rect: Placement) => invoke<void>("browser_place", { rect }),
  browserClose: () => invoke<void>("browser_close"),
  onBrowserState: (handler: (page: PageState) => void): Promise<UnlistenFn> =>
    listen<PageState>("browser-state", (e) => handler(e.payload)),
  browserPickStart: (strings: PickStrings, target: string | null) =>
    invoke<void>("browser_pick_start", { strings, target }),
  browserPickStop: () => invoke<void>("browser_pick_stop"),
  browserPickTarget: (target: string | null) => invoke<void>("browser_pick_target", { target }),
  browserPickResult: (ok: boolean) => invoke<void>("browser_pick_result", { ok }),
  onBrowserPick: (handler: (pick: BrowserPick) => void): Promise<UnlistenFn> =>
    listen<BrowserPick>("browser-pick", (e) => handler(e.payload)),
  onBrowserPickMode: (handler: (active: boolean) => void): Promise<UnlistenFn> =>
    listen<{ active: boolean }>("browser-pick-mode", (e) => handler(e.payload.active)),
  onTogglePick: (handler: () => void): Promise<UnlistenFn> => listen("toggle-pick", () => handler()),
  onBrowserPickRefused: (handler: () => void): Promise<UnlistenFn> => listen("browser-pick-refused", () => handler()),
  onUiEvent: (handler: (event: UiEvent) => void): Promise<UnlistenFn> =>
    listen<UiEvent>("ui-event", (e) => handler(e.payload)),
};

}
export const api = projectApi();
