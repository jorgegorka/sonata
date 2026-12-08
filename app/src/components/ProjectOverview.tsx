import { Fragment, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import type { BotView, DeliveryGlance, DeliveryNow, Lesson, Message, PartNow, RecordedReceipt, RoundView, RunGlance, WorkItem, Workflow } from "../api";
import { hasRoutes } from "../delivery";
import { errorMessage } from "../errors";
import { opensPrograms } from "../files";
import { useProject, useProjectApi } from "../projectContext";
import type { Translate } from "../state";
import { pauseText } from "../workflows";
import { useLessons } from "./useLessons";
import { useProjectOverview } from "./useProjectOverview";
import { Button, Icon, PageHeader } from "./ui";
import { MessageLink } from "./MessageLink";
import LessonsPanel, { SuggestedLessons } from "./LessonsPanel";
import PublicationPanel from "./PublicationPanel";
import ReceiptDetails from "./ReceiptDetails";
import WorkflowPause from "./WorkflowPause";

interface Props {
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
  }
}

function partWords(part: PartNow, now: string) {
  return { number: part.number, total: part.total, title: part.task.title, now };
}

/** The part that runs: its number and title, then where it stands, as a delivery's own state reads. */
function partText(part: PartNow, t: Translate): string {
  return t("overview.part", partWords(part, nowText(part.now, t)));
}

/** Stands in for a bot's text in a translated sentence while the sentence is split; no translation holds it. */
const SLOT = "\u0000";

/** The sentence `key` with the bot's `texts` in place of its `{{name}}`, each in a code element, which marks it as the
 * bot's and keeps its characters as they are. The sentence around them is the app's own, split at the slot, so nothing
 * in a bot's text can add to it or read as part of it. */
function withCode(t: Translate, key: string, name: string, texts: string[]) {
  const [before, after = ""] = t(key, { [name]: SLOT }).split(SLOT);
  return <>{before}{texts.map((text, i) => <Fragment key={i}>{i > 0 && ", "}<code>{text}</code></Fragment>)}{after}</>;
}

/** What a delivery's card answers: its own state, or that of its part that waits for the PM; the task the PM answers
 * it on; and the run pause the card shows. */
function answered(delivery: DeliveryGlance): { shown: DeliveryNow; on: WorkItem; pause: RunGlance | null } {
  const part = delivery.now.kind === "part_needs_you" ? delivery.now.part : null;
  const shown = part?.now ?? delivery.now, on = part?.task ?? delivery.task;
  return { shown, on, pause: (shown.kind === "approval" ? on.waiting : shown.kind === "paused" ? shown.glance : null) ?? null };
}

/** What a task in a list is doing, in the board's words. */
function taskStatus(item: WorkItem, t: Translate): string {
  if (item.waiting?.pause) return pauseText(item.waiting, t);
  if (item.waiting_turn) return t("board.waitingTurn");
  if (item.outcome && STOPPED.includes(item.outcome)) return t(`orchestration.state.${item.outcome}`);
  return t(`overview.taskStatus.${item.state}`);
}

export default function ProjectOverview({ workflows, bots, onBoard, onWorkflows, onNew, onDeliverySetup, onOpenTask, onError }: Props) {
  const { t } = useTranslation(); const project = useProject(); const api = useProjectApi();
  const { data, error, reload } = useProjectOverview();
  const { lessons, answered: lessonsAnswered } = useLessons(onError);
  const setUp = useSetUp(onError);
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
      {resolve && item.waiting?.pause && !onCards.has(item.waiting.run_id) && <WorkflowPause key={item.waiting.run_id} glance={item.waiting} onError={onError} headline={false} />}
    </div>
  </li>;
  return <section className="page project-overview">
    <PageHeader title={t("overview.title")} description={t("overview.intro", { project: project?.name ?? "" })} actions={<>
      <Button onClick={onBoard}><Icon name="board" />{t("overview.openBoard")}</Button>
      {primary}
    </>} />
    {routes && setUp === false && <p className="overview-note muted">{t("overview.needsSetup")}</p>}
    {error != null && <div className="error" role="alert">{t("overview.loadFailed")} {errorMessage(t, error)} <button onClick={reload}>{t("work.retry")}</button></div>}
    {!data && error == null && <p role="status">{t("overview.loading")}</p>}
    {data && <>
      <div className="overview-summary" aria-label={t("overview.summary")}>
        <div><strong>{data.deliveries.filter(d => !finished(d)).length}</strong><span>{t("overview.activeDeliveries")}</span></div>
        <div className={data.needs_you.length ? "has-attention" : ""}><strong>{data.needs_you.length}</strong><span>{t("overview.needsYou")}</span></div>
        <div><strong>{data.waiting.length}</strong><span>{t("overview.waitingToStart")}</span></div>
      </div>
      <div className="overview-layout">
        <div className="overview-deliveries">
          <div className="overview-section-heading"><h2>{t("overview.deliveries")}</h2></div>
          {data.deliveries.length === 0
            ? <div className="overview-empty"><Icon name="workflow" /><h2>{t("overview.emptyTitle")}</h2><p>{t("overview.emptyHint")}</p>{primary}</div>
            : <ul className="delivery-list">{data.deliveries.map(d =>
              <DeliveryCard key={d.task.id} delivery={d} lessons={lessons} onLessons={lessonsAnswered} onOpenTask={onOpenTask}
                onResult={openResult} onError={onError} />)}</ul>}
          {data.earlier.length > 0 && <details className="overview-earlier"><summary>{t("overview.earlier")}</summary>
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
        </div>
        <aside className="overview-attention">
          <h2>{t("overview.needsYou")}</h2>
          {data.needs_you.length > 0 ? <ul className="overview-task-list">{data.needs_you.map(item => taskRow(item, true))}</ul> : <p className="muted">{t("overview.noAttention")}</p>}
          <h2>{t("overview.waitingToStart")}</h2>
          {data.waiting.length > 0 ? <ul className="overview-task-list">{data.waiting.map(item => taskRow(item))}</ul> : <p className="muted">{t("overview.noPending")}</p>}
        </aside>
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
      <LessonsPanel lessons={lessons} onAnswer={lessonsAnswered} onError={onError} />
    </>}
  </section>;
}

/** A delivery: its route's steps, where it stands, and what it waits for the user to answer. `lessons` is the project's
 * Lessons list, which says which of the lessons its reviews suggested still wait for the user. */
function DeliveryCard({ delivery, lessons, onLessons, onOpenTask, onResult, onError }: {
  delivery: DeliveryGlance; lessons: Lesson[] | null; onLessons: (lessons: Lesson[]) => void; onOpenTask: (item: WorkItem) => void;
  onResult: (d: DeliveryGlance) => void; onError: (e: unknown) => void;
}) {
  const { t } = useTranslation();
  const { task, now, parts, copy } = delivery;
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
    <p className={`delivery-now ${shown.kind}`}>{nowText(now, t)}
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
    {parts && <div className="delivery-parts"><p>{t("overview.parts", { done: parts.done, total: parts.total })}</p>
      {/* The part that runs, unless the headline already names it. */}
      {running && <p className="delivery-part">{partText(running, t)}</p>}
      {parts.waiting?.pause && parts.waiting.run_id !== asks?.run_id && <WorkflowPause key={parts.waiting.run_id} glance={parts.waiting}
        onError={onError} headline={running?.task.workflow_run_id !== parts.waiting.run_id} />}
    </div>}
    {copy.kind === "failed" && <>
      <p className="error">{t("overview.copyFailed")}</p>
      {/* Sonata's own error names folders and Git; it stays for whoever sets up the project to read. */}
      {copy.error && <details><summary>{t("overview.copyFailedDetails")}</summary><p className="muted">{copy.error}</p></details>}
    </>}
    {copy.kind === "removing" && <p className="delivery-copy muted">{t("overview.copyRemoving")}</p>}
    {copy.kind === "kept" && <>
      <p className="delivery-copy warning-text">{t("overview.copyKept")}</p>
      {/* Why Sonata kept it names Git and folders, and where it is helps whoever set up the project find it. */}
      <details><summary>{t("overview.copyKeptDetails")}</summary>
        {copy.error && <p className="muted">{copy.error}</p>}
        <p className="muted">{withCode(t, "overview.copyKeptFolder", "folder", [copy.path])}</p>
      </details>
    </>}
    {/* A lesson a review suggested is a bot's words: quoted under its handle, and sent to bots only once the PM keeps it. */}
    <SuggestedLessons suggested={delivery.lessons} listed={lessons} onAnswer={onLessons} onError={onError} />
    {/* The PM opens a finished delivery's draft pull request, never Sonata on its own. */}
    <PublicationPanel key={task.id} taskId={task.id} publishable={delivery.publishable} publication={delivery.publication} onError={onError} />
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
