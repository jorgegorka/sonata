import PartsPanel, { usePartsPlans } from "./PartsPanel";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ask } from "@tauri-apps/plugin-dialog";
import type {
  Orchestration, BotView, DeliveryGlance, DeliveryNow, Lesson, Message, PartNow, ProblemReport, RecordedReceipt, RoundView, RunGlance, TurnHold,
  TurnWaitsFor, WorkItem, Workflow,
} from "../api";
import { hasRoutes } from "../delivery";
import { errorMessage } from "../errors";
import { opensPrograms } from "../files";
import { useProject, useProjectApi } from "../projectContext";
import type { Translate } from "../state";
import { pauseText } from "../workflows";
import { useLessons } from "./useLessons";
import { useProblems, type ProblemsOf } from "./useProblems";
import { useProjectOverview } from "./useProjectOverview";
import { Button, Icon, PageHeader, withCode, withNode } from "./ui";
import { MessageLink } from "./MessageLink";
import LessonsPanel, { SuggestedLessons } from "./LessonsPanel";
import ProblemsPanel, { DeliveryProblems } from "./ProblemsPanel";
import ProjectBranchPanel from "./ProjectBranchPanel";
import PublicationPanel from "./PublicationPanel";
import ReceiptDetails from "./ReceiptDetails";
import WorkflowPause from "./WorkflowPause";

interface Props {
  dashboard?: React.ReactNode;
  activePlanIds?: string[];
  actions?: React.ReactNode;
  workflows: Workflow[];
  /** The project's bots, which name the bot that wrote a finished delivery's result. */
  bots: BotView[];
  onBoard: () => void;
  /** Opens the workflows page, where the Development pack is installed. */
  onWorkflows: () => void;
  /** Opens the task form for a new delivery. */
  onNew: () => void;
  onDeliverySetup: () => void;
  onOpenTask: (item: WorkItem) => void;
  onError: (e: unknown) => void;
}

type Api = ReturnType<typeof useProjectApi>;

const MARKS = { done: "✓", current: "●", ahead: "○", stopped: "■" } as const;
const STOPPED = ["failed", "blocked", "cancelled"];
const finished = (d: DeliveryGlance) => d.now.kind === "done" || d.now.kind === "stopped";

/** A finished delivery's result the user opened. `message` is undefined while it loads, null when its chat no longer
 * has it. */
interface Opened { api: Api; delivery: DeliveryGlance; message?: Message | null; receipts: RecordedReceipt[] }

/** Whether the project's Delivery setup is saved; null until it is read. A failed read counts as saved: the task form
 * says what a route still needs. */
function useSetUp(onError: (e: unknown) => void): boolean | null {
  const api = useProjectApi();
  const [saved, setSaved] = useState<{ api: Api; saved: boolean } | null>(null);
  const errorRef = useRef(onError); errorRef.current = onError;
  useEffect(() => {
    let live = true;
    api.getDeliverySettings().then(view => { if (live) setSaved({ api, saved: view?.settings != null }); })
      .catch((e: unknown) => { if (live) { setSaved({ api, saved: true }); errorRef.current(e); } });
    return () => { live = false; };
  }, [api]);
  return saved?.api === api ? saved.saved : null;
}

/** A step at work: its name, and its round in a review loop. */
function stepText(step: string, round: RoundView | null, t: Translate): string {
  return round ? t("overview.now.round", { step, round: round.round, max: round.max }) : t("overview.now.working", { step });
}

function nowText(now: DeliveryNow, t: Translate): string {
  switch (now.kind) {
    case "not_started": return t("overview.now.not_started");
    case "working": return stepText(now.step, now.round, t);
    // `round` is the one under way, toward which the bot makes the changes; the review that asked was the round before.
    case "changes_requested": return t("overview.now.changes_requested", { asked: now.round - 1, max: now.max });
    case "question": return now.round ? t("overview.now.questionRound", { step: now.step, round: now.round.round, max: now.round.max })
      : t("overview.now.question", { step: now.step });
    // The bot is named by its handle alone: the dialog's words stay in its terminal, and the task's board card shows them.
    case "dialog": return now.round ? t("overview.now.dialogRound", { bot: now.handle, step: now.step, round: now.round.round, max: now.round.max })
      : t("overview.now.dialog", { bot: now.handle, step: now.step });
    // A bot whose terminal is not running: the task's chat says so, and restarts it.
    case "stuck": return now.round ? t("overview.now.stuckRound", { bot: now.handle, step: now.step, round: now.round.round, max: now.round.max })
      : t("overview.now.stuck", { bot: now.handle, step: now.step });
    case "approval": return t(now.changed ? "overview.now.approvalChanged" : "overview.now.approval");
    case "paused": return pauseText(now.glance, t);
    case "done": return t("overview.now.done");
    case "stopped": return t(`overview.now.stopped_${STOPPED.includes(now.outcome) ? now.outcome : "failed"}`);
    // The part that waits for the PM, then where it stands: where its bot asks, waits on a dialog or can't go on, or what
    // its run waits for.
    case "part_needs_you": {
      const own = now.part.now;
      if (own.kind === "question") return t("overview.now.partQuestion", partWords(now.part, stepText(own.step, own.round, t)));
      if (own.kind === "dialog") return t("overview.now.partDialog", { ...partWords(now.part, stepText(own.step, own.round, t)), bot: own.handle });
      if (own.kind === "stuck") return t("overview.now.partStuck", { ...partWords(now.part, stepText(own.step, own.round, t)), bot: own.handle });
      return t("overview.now.partWaits", partWords(now.part, nowText(own, t)));
    }
    case "waits_turn": {
      const { key, holder } = waits(now);
      return t(key, { title: holder?.title ?? "" }) + aheadText(now.ahead, t);
    }
  }
}

type WaitsTurn = Extract<DeliveryNow, { kind: "waits_turn" }>;
/** Why a delivery waits for its turn: the sentences that name the delivery that holds it, by its title, and the two that
 * name none. */
const WAITS: Record<TurnWaitsFor, string> = {
  working: "overview.now.waitsTurn", needs_you: "overview.now.waitsTurnNeedsYou", keep_or_discard: "overview.now.waitsHeld",
  tidying: "overview.now.waitsTidying", branch: "overview.now.waitsBranch", queue: "overview.now.waitsQueue",
};

/** The sentence a delivery that waits for its turn reads, and the holder it names, if it names one. */
function waits(now: WaitsTurn): { key: string; holder: WorkItem | null } {
  const names = now.waits_for !== "branch" && now.waits_for !== "queue";
  return names && now.holder ? { key: WAITS[now.waits_for], holder: now.holder }
    : { key: WAITS[names ? "queue" : now.waits_for], holder: null };
}

/** How many of the project's deliveries wait before this one, after its line. */
function aheadText(ahead: number, t: Translate): string {
  return ahead > 0 ? ` · ${t("overview.now.ahead", { count: ahead })}` : "";
}

function partWords(part: PartNow, now: string) {
  return { number: part.number, total: part.total, title: part.task.title, now };
}

/** The part that runs: its number and title, then where it stands, as a delivery's own state reads. */
function partText(part: PartNow, t: Translate): string {
  return t("overview.part", partWords(part, nowText(part.now, t)));
}

/** What a delivery's card answers: its own state, or that of its part that waits for the PM; the task the PM answers
 * it on; and the run pause the card shows. */
function answered(delivery: DeliveryGlance): { shown: DeliveryNow; on: WorkItem; pause: RunGlance | null } {
  const part = delivery.now.kind === "part_needs_you" ? delivery.now.part : null;
  const shown = part?.now ?? delivery.now, on = part?.task ?? delivery.task;
  return { shown, on, pause: (shown.kind === "approval" ? on.waiting : shown.kind === "paused" ? shown.glance : null) ?? null };
}

/** What a task in a list is doing, in the board's words. A delivery waits for its turn on the project's branch; a part, for
 * the other parts of its delivery. */
function taskStatus(item: WorkItem, t: Translate): string {
  if (item.turn_held) return t("board.turnHeld");
  if (item.waiting?.pause) return pauseText(item.waiting, t);
  if (item.waiting_turn) return t(item.orchestration_id ? "board.waitingTurn" : "board.waitingLine");
  if (item.outcome && STOPPED.includes(item.outcome)) return t(`orchestration.state.${item.outcome}`);
  return t(`overview.taskStatus.${item.state}`);
}

export default function ProjectOverview({ dashboard, activePlanIds, actions, workflows, bots, onBoard, onWorkflows, onNew, onDeliverySetup, onOpenTask, onError }: Props) {
  const { t } = useTranslation(); const project = useProject(); const api = useProjectApi();
  const { data, error, reload } = useProjectOverview();
  const { plans, reload: reloadPlans } = usePartsPlans(onError, activePlanIds);
  const { lessons, answered: lessonsAnswered } = useLessons(onError);
  const { problems, of: problemsOf, answered: problemsAnswered } = useProblems(data?.deliveries.map(d => d.task.id) ?? null, onError);
  const setUp = useSetUp(onError);
  const [focus, setFocus] = useState<string | null>(null);
  const summary = (label: string, count: number) => {
    const content = <><strong>{count}</strong><span>{t("overview." + label)}</span></>;
    const className = label === "needsYou" && count ? "has-attention" : "";
    return dashboard ? <button className={className} aria-pressed={focus === label}
      onClick={() => setFocus(focus === label ? null : label)}>{content}</button>
      : <div className={className}>{content}</div>;
  };
  const deliveries = data?.deliveries.filter(d => !focus || !finished(d)) ?? [];
  const [opened, setOpened] = useState<Opened | null>(null);
  const shown = opened?.api === api ? opened : null;
  const author = bots.find(b => b.id === shown?.message?.sender);
  const routes = hasRoutes(workflows);
  const primary = !routes ? <Button variant="primary" onClick={onWorkflows}><Icon name="plus" />{t("overview.setup")}</Button>
    : setUp === false ? <Button variant="primary" onClick={onDeliverySetup}><Icon name="settings" />{t("overview.setupDelivery")}</Button>
    : setUp ? <Button variant="primary" onClick={onNew}><Icon name="plus" />{t("overview.newDelivery")}</Button> : null;
  const openResult = (delivery: DeliveryGlance) => {
    const ref = delivery.result;
    if (!ref) return;
    setOpened({ api, delivery, receipts: [] });
    const same = (o: Opened | null) => o?.api === api && o.delivery.task.id === delivery.task.id;
    Promise.all([api.getSessionMessages(ref.session_id), api.receiptRecords(ref.message_id)]).then(([messages, receipts]) =>
      setOpened(o => same(o) ? { api, delivery, message: messages.find(m => m.id === ref.message_id) ?? null, receipts } : o),
    ).catch((e: unknown) => { setOpened(o => same(o) ? null : o); onError(e); });
  };
  // A run that waits for the user is answered on its delivery's card; the side column only names its task.
  const onCards = new Set(data?.deliveries.flatMap(d => [answered(d).pause?.run_id, d.parts?.waiting?.run_id]) ?? []);
  const taskRow = (item: WorkItem, resolve = false) => <li key={item.id} className="overview-task">
    <div><button className="link-button" onClick={() => onOpenTask(item)}>{item.title}</button><span className="muted">{taskStatus(item, t)}</span>
      {resolve && item.waiting?.pause && (focus === "needsYou" || !onCards.has(item.waiting.run_id)) && <WorkflowPause key={item.waiting.run_id} glance={item.waiting} onError={onError} headline={false} />}
    </div>
  </li>;
  return <section className="page project-overview">
    <PageHeader title={t(dashboard ? "hub.dashboard" : "overview.title")} description={t("overview.intro", { project: project?.name ?? "" })} actions={<>
      <Button onClick={onBoard}><Icon name="board" />{t("overview.openBoard")}</Button>
      {primary}{actions}
    </>} />
    {dashboard}
    {routes && setUp === false && <p className="overview-note muted">{t("overview.needsSetup")}</p>}
    {error != null && <div className="error" role="alert">{t("overview.loadFailed")} {errorMessage(t, error)} <button onClick={reload}>{t("work.retry")}</button></div>}
    {!data && error == null && <p role="status">{t("overview.loading")}</p>}
    {data && <>
      <div className="overview-summary" aria-label={t("overview.summary")}>
        {summary("activeDeliveries", data.deliveries.filter(d => !finished(d)).length)}
        {summary("needsYou", data.needs_you.length)}
        {summary("waitingToStart", data.waiting.length)}
      </div>
      <div className={focus ? "overview-layout filtered" : "overview-layout"}>
        {(!focus || focus === "activeDeliveries") && <div className="overview-deliveries">
          <ProjectBranchPanel branch={data.branch ?? null} earlier={data.earlier_branches ?? []} onChanged={reload} onError={onError} />
          <div className="overview-section-heading"><h2>{t("overview.deliveries")}</h2></div>
          {deliveries.length === 0
            ? <div className="overview-empty"><Icon name="workflow" /><h2>{t("overview.emptyTitle")}</h2><p>{t("overview.emptyHint")}</p>{primary}</div>
            : <ul className="delivery-list">{deliveries.map(d =>
              <DeliveryCard key={d.task.id} plans={plans.filter(run => d.task.session_ids.includes(run.session_id))} onPlansChanged={reloadPlans} delivery={d} lessons={lessons} onLessons={lessonsAnswered}
                problems={ownProblems(problems, problemsOf, d)} onOpenTask={onOpenTask} onResult={openResult} onChanged={reload}
                onError={onError} />)}</ul>}
          {!focus && data.earlier.length > 0 && <details className="overview-earlier"><summary>{t("overview.earlier")}</summary>
            <p className="muted">{t("overview.earlierHint")}</p>
            <ul className="overview-task-list">{data.earlier.map(earlier => {
              const root = earlier.tasks.find(w => w.id === earlier.root_task_id);
              return <li key={earlier.root_task_id} className="overview-task"><div>
                {root ? <button className="link-button" onClick={() => onOpenTask(root)}>{earlier.title}</button> : <strong>{earlier.title}</strong>}
                {root && <span className="muted">{taskStatus(root, t)}</span>}
                <ul className="overview-task-list">{earlier.tasks.filter(w => w !== root).map(w => taskRow(w))}</ul>
              </div></li>;
            })}</ul>
          </details>}
        </div>}
        {focus !== "activeDeliveries" && <aside className="overview-attention">
          {focus !== "waitingToStart" && <><h2>{t("overview.needsYou")}</h2>
          {data.needs_you.length > 0 ? <ul className="overview-task-list">{data.needs_you.map(item => taskRow(item, true))}</ul> : <p className="muted">{t("overview.noAttention")}</p>}</>}
          {focus !== "needsYou" && <><h2>{t("overview.waitingToStart")}</h2>
          {data.waiting.length > 0 ? <ul className="overview-task-list">{data.waiting.map(item => taskRow(item))}</ul> : <p className="muted">{t("overview.noPending")}</p>}</>}
        </aside>}
      </div>
      {shown && <section className="overview-results"><div className="overview-section-heading"><h2>{shown.delivery.task.title}</h2><Button onClick={() => setOpened(null)}>{t("board.close")}</Button></div>
        {/* The result is the bot's words: named as its own, and shown in its block as the chat shows them. */}
        {shown.message?.body && <figure className="overview-result">
          <figcaption>{author ? t("overview.resultFrom", { bot: author.handle }) : t("overview.resultFromBot")}</figcaption>
          <blockquote className="markdown">
            <ReactMarkdown remarkPlugins={[remarkGfm]} components={{ a: MessageLink }}>{shown.message.body}</ReactMarkdown>
          </blockquote>
        </figure>}
        {shown.message?.attachments.map((file, index) => <Button key={index} variant="ghost" onClick={() => void api.openAttachment(shown.message!.id, index, opensPrograms(file.name)).catch(onError)}><Icon name="attach" />{file.name}</Button>)}
        {shown.message !== undefined && <ReceiptDetails receipts={shown.receipts} messageId={shown.delivery.result?.message_id} onError={onError} />}
        <Button onClick={() => onOpenTask(shown.delivery.task)}>{t("overview.openConversation")}</Button>
      </section>}
      <ProblemsPanel problems={problems} of={problemsOf} deliveries={data.deliveries} workflows={workflows} onAnswer={problemsAnswered}
        onOpenTask={onOpenTask} onError={onError} />
      {!dashboard && <LessonsPanel lessons={lessons} onAnswer={lessonsAnswered} onError={onError} />}
    </>}
  </section>;
}

/** The open problem reports of `delivery`, its own and its parts', the last reported first. A report the user dismissed
 * leaves at once: `problems` is the list the dismissal answered with. */
function ownProblems(problems: ProblemReport[] | null, of: ProblemsOf, delivery: DeliveryGlance): ProblemReport[] {
  const own = of.get(delivery.task.id);
  return own?.size ? problems?.filter(p => own.has(p.id)) ?? [] : [];
}

/** A delivery: its route's steps, where it stands, and what it waits for the user to answer. `lessons` is the project's
 * Lessons list, which says which of the lessons its reviews suggested still wait for the user. `problems`: what its bots,
 * and its parts' bots, reported broken and the user hasn't dismissed. */
function DeliveryCard({ plans, onPlansChanged, delivery, lessons, onLessons, problems, onOpenTask, onResult, onChanged, onError }: {
  plans: Orchestration[]; onPlansChanged: () => void; delivery: DeliveryGlance; lessons: Lesson[] | null; onLessons: (lessons: Lesson[]) => void; problems: ProblemReport[];
  onOpenTask: (item: WorkItem) => void; onResult: (d: DeliveryGlance) => void; onChanged: () => void; onError: (e: unknown) => void;
}) {
  const { t } = useTranslation();
  const api = useProjectApi();
  const { task, now, parts, copy } = delivery;
  const turn = delivery.turn ?? null;
  // A part that waits for the PM stands for its delivery: the card shows the part's state and answers it on its task.
  const { shown, on, pause: asks } = answered(delivery);
  const running = now.kind === "part_needs_you" ? null : parts?.running;
  return <li className="delivery-card">
    <div className="delivery-heading"><h3>{task.title}</h3><span className="muted">{delivery.route}</span></div>
    <ol className="delivery-steps">{delivery.steps.map((step, i) =>
      <li key={i} className={`delivery-step ${step.state}`} aria-current={step.state === "current" ? "step" : undefined}>
        <span aria-hidden="true">{MARKS[step.state]}</span>{step.name}
      </li>)}
    </ol>
    <p className={`delivery-now ${shown.kind}`}>{now.kind === "waits_turn" ? <WaitsLine now={now} onOpenTask={onOpenTask} /> : nowText(now, t)}
      {now.kind === "done" && now.verified && <span> · {t("overview.now.verified", { passed: now.verified.passed, total: now.verified.total })}</span>}
    </p>
    {/* A pass that Sonata accepted while checks fail as they did before the change: said plainly, never hidden. */}
    {delivery.failed_before.map(passed => <p key={passed.step} className="delivery-failed-before">
      {t("overview.failedBefore", { step: passed.step, count: passed.checks.length, checks: passed.checks.join(", ") })}
    </p>)}
    {/* The review the task asked to skip: Sonata skipped it on the writer's own passing test run, said plainly. */}
    {delivery.review_skipped && <p className="delivery-review-skipped">{t("overview.reviewSkipped", { bot: delivery.review_skipped })}</p>}
    {/* A defect fixed test first, from what Sonata recorded; a fix that also changed the test says so. The command and
      the files are the bots' words: shown as code, exactly as recorded, never as part of the sentence. */}
    {delivery.proof && <p className="delivery-proof">{withCode(t, "overview.testFirst", "command", [delivery.proof.command])}</p>}
    {delivery.proof && delivery.proof.changed_test.length > 0 && <p className="delivery-proof">
      {withCode(t, "overview.testChanged", "files", delivery.proof.changed_test)}
    </p>}
    {asks?.pause ? <WorkflowPause key={asks.run_id} glance={asks} onError={onError} headline={false} />
      : shown.kind === "approval" && shown.files.length > 0 && <p className="muted">{shown.files.join(", ")}</p>}
    {/* The question is the bot's words: quoted and named as its own, never as Sonata's. */}
    {shown.kind === "question" && <figure className="delivery-question">
      <figcaption>{t("overview.asks", { handle: shown.handle })}</figcaption>
      <blockquote>{shown.question}</blockquote>
    </figure>}
    {plans.map(run => <PartsPanel key={run.id} run={run} deliveryId={delivery.task.id} onChanged={onPlansChanged} onError={onError} />)}
    {parts && <div className="delivery-parts"><p>{t("overview.parts", { done: parts.done, total: parts.total })}</p>
      {/* The part that runs, unless the headline already names it. */}
      {running && <p className="delivery-part">{partText(running, t)}</p>}
      {parts.waiting?.pause && parts.waiting.run_id !== asks?.run_id && <WorkflowPause key={parts.waiting.run_id} glance={parts.waiting}
        onError={onError} headline={running?.task.workflow_run_id !== parts.waiting.run_id} />}
    </div>}
    {/* What a bot reported broken is its words: quoted under its handle, cut to one line; the Overview's list has it all. */}
    <DeliveryProblems problems={problems} />
    {copy.kind === "failed" && <>
      <p className="error">{t("overview.copyFailed")}</p>
      {/* Sonata's own error names folders and Git; it stays for whoever sets up the project to read. */}
      {copy.error && <details><summary>{t("overview.copyFailedDetails")}</summary><p className="muted">{copy.error}</p></details>}
    </>}
    {copy.kind === "removing" && <p className="delivery-copy muted">{t("overview.copyRemoving")}</p>}
    {copy.kind === "handing_on" && <p className="delivery-copy muted">{t("overview.copyHandingOn")}</p>}
    {(copy.kind === "kept" || copy.kind === "hand_on_failed") && <>
      <p className="delivery-copy warning-text">{t(copy.kind === "kept" ? "overview.copyKept" : "overview.copyHandOnFailed")}</p>
      {/* Why Sonata kept it, or couldn't tidy up after it, names Git and folders, and where it is helps whoever set up the
        project find it. */}
      <details><summary>{t("overview.copyKeptDetails")}</summary>
        {copy.error && <p className="muted">{copy.error}</p>}
        {copy.path && <p className="muted">{withCode(t, "overview.copyKeptFolder", "folder", [copy.path])}</p>}
      </details>
    </>}
    {/* Changes a delivery left on the project's branch when it stopped: only the PM keeps or discards them. */}
    {turn?.state === "held" && <HeldChanges task={task} hold={turn.hold} leftovers={turn.leftovers ?? null}
      discarding={turn.discarding} onChanged={onChanged} />}
    {turn?.state === "kept" && <p className="delivery-copy muted">{t("overview.kept")}</p>}
    {turn?.state === "discarded" && <p className="delivery-copy muted">{t("overview.discarded")}</p>}
    {/* A lesson a review suggested is a bot's words: quoted under its handle, and sent to bots only once the PM keeps it. */}
    <SuggestedLessons suggested={delivery.lessons} listed={lessons} onAnswer={onLessons} onError={onError} />
    {/* The PM opens a finished delivery's draft pull request, never Sonata on its own. */}
    {/* A delivery on the project's branch has none of its own: the branch's pull request is above the deliveries. */}
    <PublicationPanel key={task.id} publishable={delivery.publishable} publication={delivery.publication}
      publish={confirmCreate => api.publishDelivery(task.id, confirmCreate)} onError={onError} />
    <div className="actions start">
      {/* The task's board card and chat already answer a bot's question, and the dialog in a bot's terminal, so the
          Overview takes the PM there; and to the task whose chat restarts a bot that can't go on. */}
      {shown.kind === "question" || shown.kind === "dialog" ? <Button variant="primary" onClick={() => onOpenTask(on)}>{t("overview.answer")}</Button>
        : shown.kind === "stuck" ? <Button variant="primary" onClick={() => onOpenTask(on)}>{t("overview.openTask")}</Button>
        : <Button onClick={() => onOpenTask(task)}>{t("overview.openTask")}</Button>}
      {delivery.result && finished(delivery) && <Button variant="ghost" onClick={() => onResult(delivery)}>{t("overview.viewResult")}</Button>}
    </div>
  </li>;
}

/** Why a delivery waits for its turn on the project's branch. The delivery it waits for is named by its title, which opens
 * its task, as a part's state names the part. */
function WaitsLine({ now, onOpenTask }: { now: WaitsTurn; onOpenTask: (item: WorkItem) => void }) {
  const { t } = useTranslation();
  const { key, holder } = waits(now);
  const line = holder ? withNode(t, key, "title", <button className="link-button" onClick={() => onOpenTask(holder)}>{holder.title}</button>)
    : t(key);
  return <>{line}{aheadText(now.ahead, t)}</>;
}

/** A delivery that stopped after changing the code: its changes wait on the project's branch, and later deliveries wait,
 * until the PM keeps or discards them here. Discarding asks first; keeping asks too when a bot rewrote earlier
 * deliveries' changes. Work it left that isn't on the branch, which Sonata saved aside (`leftovers`), is said plainly, so
 * that the PM chooses knowing Keep doesn't keep it; the ref is for whoever set up the project, under Details. A bot that
 * left the code on another branch already says Sonata saved that work. Once a Discard began and did not finish
 * (`discarding`), the changes may already be off the branch and Keep no longer applies: the card says so and offers
 * Discard alone. A refusal shows under the buttons. */
function HeldChanges({ task, hold, leftovers, discarding, onChanged }: {
  task: WorkItem; hold: TurnHold | null; leftovers: string | null; discarding: boolean; onChanged: () => void;
}) {
  const { t } = useTranslation();
  const api = useProjectApi();
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState<unknown>(null);
  const run = async (question: string | null, label: string, change: () => Promise<void>) => {
    if (busy) return;
    if (question && !await ask(question, { title: label, kind: "warning", okLabel: label, cancelLabel: t("createBot.cancel") })) return;
    setBusy(true);
    setRefused(null);
    try {
      await change();
      onChanged();
    } catch (error) {
      setRefused(error);
    } finally {
      setBusy(false);
    }
  };
  const keep = () => run(hold === "rewritten" ? t("overview.keepConfirmRewritten", { title: task.title }) : null, t("overview.keep"),
    () => api.keepDeliveryChanges(task.id));
  const discard = () => run(t("overview.discardConfirm", { title: task.title }), t("overview.discard"),
    () => api.discardDeliveryChanges(task.id));
  return <div className="delivery-held">
    {discarding ? <p className="warning-text">{t("overview.heldDiscarding")}</p> : <>
      <p className="warning-text">{t("overview.held")}</p>
      {hold === "rewritten" && <p className="warning-text">{t("overview.heldRewritten")}</p>}
      {hold === "moved" && <p className="warning-text">{t("overview.heldMoved")}</p>}
      {leftovers && hold !== "moved" && <p className="warning-text">{t("overview.heldLeftovers")}</p>}
    </>}
    {leftovers && <details><summary>{t("overview.copyKeptDetails")}</summary>
      <p className="muted">{withCode(t, "overview.heldLeftoversRef", "ref", [leftovers])}</p>
    </details>}
    <div className="actions start">
      {!discarding && <Button disabled={busy} onClick={() => void keep()}>{t("overview.keep")}</Button>}
      <Button disabled={busy} onClick={() => void discard()}>{t("overview.discard")}</Button>
    </div>
    {refused != null && <p className="error-text" role="alert">{errorMessage(t, refused)}</p>}
  </div>;
}
