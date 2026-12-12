import { createSignal, createMemo } from "solid-js";
import i18n, { t } from "./i18n";
import { Icon } from "./ui";

import { Markdown } from "./Markdown";
import type { JSX } from "@solidjs/web";
import { useProjectApi } from "./context";

import { answerBody } from "../answer";
import { USER, type BotView, type Glance, type SessionActivity, type SessionView } from "../api";
import { elapsed, latestStep, trailOf, trailView, type BoardTask, type CardKind } from "../board";
import { avatarTextColor } from "../colors";
import { opensPrograms } from "../files";

import { formatReset } from "../limits";
import { handleOf, sessionLabel, type Translate } from "../state";
import { glanceLine, pauseText } from "../workflows";
import { taskTitleTooltip } from "../workItems";
import { createAction } from "./actions";
import WorkflowPause from "./WorkflowPause";
import RestoreTaskButton from "./RestoreTaskButton";
import { OrchestrationSummary } from "./OrchestrationCard";

interface Props {
  children?: JSX.Element;
  task: BoardTask;
  bots: BotView[];
  sessions: SessionView[];
  activity: Record<string, SessionActivity>;
  glances: Record<string, Glance>;
  now: Date;
  onOpen: () => void;
  onMarkDone: () => void;
  onError: (e: unknown) => void;
  onOrchestrationTask?: (key: string) => void;
}

export type Tone = "running" | "waits" | "blocked" | "done";

export function toneOf(kind: CardKind): Tone {
  if (kind === "question" || kind === "workflow") return "waits";
  if (kind === "dialog" || kind === "cut_off") return "blocked";
  return kind === "finished" || kind === "done" ? "done" : "running";
}

export function answerTarget(task: BoardTask): { botId: string; sessionId: string } {
  return { botId: task.holder.bot_id, sessionId: task.holder.id };
}

function ago(since: string, now: Date, t: Translate): string {
  const { unit, n } = elapsed(since, now);
  if (unit === "now") return t("board.now");
  return t(unit === "min" ? "board.minutes" : unit === "h" ? "board.hours" : "board.days", { n });
}

const NAMES_RUN = new Set<CardKind>(["starting", "working", "background"]);

/** A card that waits on its paused run says what the run waits for. */
export const saysPause = (task: BoardTask) => task.kind === "workflow" && task.workflow?.pause != null;

export function stateText(task: BoardTask, now: Date, t: Translate): string {
  const run = task.workflow;
  if (run !== null && saysPause(task)) return pauseText(run, t);
  if (run !== null && (task.kind === "workflow" || (run.status === "running" && NAMES_RUN.has(task.kind)))) {
    return glanceLine(run, t);
  }
  const time = task.since === null ? null : ago(task.since, now, t);
  const timed = (key: string, untimed: string) => (time === null ? t(untimed) : t(key, { time }));
  switch (task.kind) {
    case "orchestration":
      return task.orchestration?.taskKey
        ? t(
            `orchestration.state.${task.orchestration.run.tasks.find((t) => t.spec.key === task.orchestration?.taskKey)?.state ?? "running"}`,
          )
        : t("orchestration.coordinating");
    case "question":
      return timed("board.asks", "sidebar.waitingForYou");
    case "dialog":
    case "cut_off":
      return timed("board.blocked", "status.needs_attention");
    case "working":
      return timed("board.working", "status.working");
    case "finished":
    case "done":
      return timed("board.done", "status.idle");
    case "run_waits":
      if (run?.handle) return t("board.workflowWaits", { handle: run.handle });
      return run === null ? "" : glanceLine(run, t);
    case "limited":
      return task.limit?.resets_at
        ? t("board.limitedUntil", { time: formatReset(task.limit.resets_at, now, i18n.language) })
        : t("board.limited");
    default:
      return t(`board.${task.kind}`);
  }
}

const bare = (bots: BotView[], botId: string) => bots.find((b) => b.id === botId)?.handle ?? botId;

export default function TaskCard(props: Props) {
  const tone = () =>
    props.task.kind === "orchestration" && props.task.column === "needs_you" ? "waits" : toneOf(props.task.kind);
  const title = createMemo(() => sessionLabel(props.task.root, props.sessions, props.bots, t));
  return (
    <article class={`task-card ${props.task.column}`}>
      <div class="task-card-head">
        <button
          class="task-title"
          title={taskTitleTooltip(title(), props.task.workItem?.instructions)}
          onClick={props.onOpen}
        >
          {title()}
        </button>
        {props.task.recurring !== null && (
          <span class="task-chip" title={props.task.recurring}>
            {t("board.recurring")}
          </span>
        )}
        {props.task.unread && (
          <span class="unread-dot" role="img" aria-label={t("board.unread")} title={t("board.unread")} />
        )}
      </div>
      <div class="task-meta">
        <Trail task={props.task} bots={props.bots} />
        <span class={saysPause(props.task) ? `task-state ${tone()} pause` : `task-state ${tone()}`}>
          <span class={`state-dot ${tone()}`} aria-hidden="true" />
          {stateText(props.task, props.now, t)}
        </span>
      </div>
      {props.children}
      {props.task.orchestration && !props.task.orchestration.taskKey && (
        <OrchestrationSummary
          run={props.task.orchestration.run}
          onTask={props.onOrchestrationTask}
          onError={props.onError}
        />
      )}
      {props.task.column === "running" && <RunningBody {...props} />}
      {props.task.kind === "question" && <QuestionBody {...props} />}
      {props.task.kind === "dialog" && <DialogBody {...props} />}
      {props.task.kind === "cut_off" && <CutOffBody {...props} />}
      {props.task.column !== "done" && props.task.workflow?.status === "paused" && (
        <WorkflowPause glance={props.task.workflow} onError={props.onError} headline={!saysPause(props.task)} />
      )}
      {props.task.needing.length > 1 && (
        <p class="task-more muted">{t("board.moreNeeding", { n: props.task.needing.length - 1 })}</p>
      )}
      {(props.task.column === "finished" || props.task.column === "done") && <FinishedBody {...props} />}
    </article>
  );
}

function Trail(props: { task: BoardTask; bots: BotView[] }) {
  const trail = () => trailView(trailOf(props.task), props.task.holder.id);
  return (
    <ol class="trail">
      {trail().shown.map(({ session, n }) => {
        const bot = props.bots.find((b) => b.id === session.bot_id);
        const handle = handleOf(props.bots, session.bot_id) ?? t("thread.deletedBot");
        const holds = session.id === props.task.holder.id;
        return (
          <li class="trail-entry">
            <span class={holds ? "trail-who holder" : "trail-who"} aria-current={holds ? "true" : undefined}>
              {bot && (
                <span
                  class="avatar small"
                  style={{ background: bot.color, color: avatarTextColor(bot.color) }}
                  aria-hidden="true"
                >
                  {bot.display_name.slice(0, 1).toUpperCase()}
                </span>
              )}
              {n === null ? handle : `${handle} · ${n}`}
            </span>
          </li>
        );
      })}
      {trail().more > 0 && <li class="trail-entry trail-more">{t("board.more", { n: trail().more })}</li>}
    </ol>
  );
}

function RunningBody(props: Props) {
  const api = useProjectApi();

  const { busy, act } = createAction(props.onError);
  const provider = () => props.bots.find((b) => b.id === props.task.holder.bot_id)?.provider;
  const request = () =>
    props.task.kind === "background" ? "" : (props.activity[props.task.holder.id]?.working_on?.text ?? "");
  const step = createMemo(() => latestStep(props.task, props.activity, props.glances));
  const sent = () => {
    const value = step();
    return value?.kind === "sent" ? value : null;
  };
  const handle = (botId: string) => handleOf(props.bots, botId) ?? t("thread.deletedBot");
  return (
    <>
      {request() !== "" && <p class="task-request">{request()}</p>}
      {step()?.kind === "screen" && (
        <p class="task-step screen">
          <span class="task-step-glyph" aria-hidden="true">
            ▸
          </span>
          <span class="task-step-text">{step()!.text}</span>
        </p>
      )}
      {step()?.kind === "sent" && (
        <p class="task-step">
          <span class="task-step-who">
            {`${handle(sent()!.from.bot_id)} → ${sent()!.recipient === USER ? t("message.you") : handle(sent()!.recipient)}`}
          </span>
          <span class="task-step-text">{step()!.text}</span>
        </p>
      )}
      {props.task.kind === "limited" && provider() !== undefined && (
        <div class="task-actions">
          <button class="push" disabled={busy()} onClick={() => act(() => api.tryUsageLimitNow(provider()!))}>
            {t("board.tryNow")}
          </button>
        </div>
      )}
    </>
  );
}

function QuestionBody(props: Props) {
  const api = useProjectApi();

  const [answer, setAnswer] = createSignal("");
  const { busy, act } = createAction(props.onError);
  let box!: HTMLTextAreaElement;
  const question = () => props.activity[props.task.holder.id]?.question ?? null;
  const placeholder = () => t("board.answerPlaceholder", { handle: bare(props.bots, props.task.holder.bot_id) });

  function send(option?: string) {
    const sent = answer();
    const body = option === undefined ? sent.trim() : answerBody(option, sent);
    if (busy() || !body) return;
    box?.blur();
    const { botId, sessionId } = answerTarget(props.task);
    act(() =>
      api.sendMessage(botId, sessionId, body).then(() => {
        setAnswer((current) => {
          const after = current.startsWith(sent) ? current.slice(sent.length).trimStart() : current;
          return after.trim() === "" ? "" : after;
        });
        return api.markSessionSeen(sessionId);
      }),
    );
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      send();
    }
  }

  return (
    <>
      {question() !== null && <p class="task-question">{question()}</p>}
      {props.task.holder.waiting_options.length > 0 && (
        <div class="answer-options">
          {props.task.holder.waiting_options.map((option) => (
            <button disabled={busy()} onClick={() => send(option)}>
              {answer().trim() ? t("chat.optionWithComment", { option }) : option}
            </button>
          ))}
        </div>
      )}
      <div class="task-answer">
        <textarea
          ref={box}
          rows={2}
          spellcheck="false"
          autocorrect="off"
          autocapitalize="off"
          value={answer()}
          onInput={(e) => setAnswer(e.currentTarget.value)}
          onKeyDown={onKeyDown}
          placeholder={placeholder()}
          aria-label={placeholder()}
        />

        <button class="primary" disabled={busy() || !answer().trim()} onClick={() => send()}>
          {t("board.send")}
        </button>
      </div>
    </>
  );
}

function DialogBody(props: Props) {
  const api = useProjectApi();

  const { busy, act } = createAction(props.onError);
  const id = () => props.task.holder.id;
  const tail = () => props.glances[id()]?.tail ?? null;
  return (
    <>
      {tail() !== null && <pre class="task-tail">{tail()}</pre>}
      <div class="task-actions">
        <button disabled={busy()} onClick={() => act(() => api.answerDialog(id(), "continue"))}>
          {t("attention.continue")}
        </button>
        <button disabled={busy()} onClick={() => act(() => api.answerDialog(id(), "cancel"))}>
          {t("attention.cancel")}
        </button>
        <button class="primary" disabled={busy()} onClick={() => act(() => api.restartSession(id()))}>
          {t("attention.restart")}
        </button>
      </div>
    </>
  );
}

function CutOffBody(props: Props) {
  const api = useProjectApi();

  const { busy, act } = createAction(props.onError);
  const cut = () => props.activity[props.task.holder.id]?.cut_off ?? null;
  const handle = () => bare(props.bots, props.task.holder.bot_id);
  return (
    <div class="task-actions">
      <p class="task-what">
        {t(cut()?.sender === USER ? "board.cutOffTurn" : "board.cutOffSent", { handle: handle() })}
      </p>
      {cut() && (
        <button class="push" disabled={busy()} onClick={() => act(() => api.retryMessage(cut()!.message_id))}>
          {t("message.retry")}
        </button>
      )}
    </div>
  );
}

function FinishedBody(props: Props) {
  const api = useProjectApi();

  const reply = () => props.activity[props.task.root.id]?.last_reply ?? null;
  return (
    <>
      {reply() !== null && reply()!.raw && <p class="task-reply muted">{t("message.rawOutput")}</p>}
      {reply() !== null && !reply()!.raw && reply()!.text !== "" && (
        <p class="task-reply">
          <Markdown surface="card" text={reply()!.text} />
        </p>
      )}
      {props.task.owes !== null && (
        <p class="task-owes">{t("board.owes", { handle: bare(props.bots, props.task.owes.bot_id) })}</p>
      )}
      {reply() !== null && reply()!.files.length > 0 && (
        <ul class="task-files">
          {reply()!.files.map((name, i) => (
            <li>
              <button
                class="chip task-file"
                title={name}
                onClick={() =>
                  void api.openAttachment(reply()!.message_id, i, opensPrograms(name)).catch(props.onError)
                }
              >
                <Icon name="attach" />
                <span>{name}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      <div class="task-actions">
        <button class="push" onClick={props.onOpen}>
          {t("board.open")}
        </button>
        {props.task.column === "done" ? (
          <RestoreTaskButton workItemId={props.task.workItem?.id} taskId={props.task.id} onError={props.onError} />
        ) : (
          <button onClick={props.onMarkDone}>{t("board.markDone")}</button>
        )}
      </div>
    </>
  );
}
