import { createEffect } from "solid-js";
import PartsPanel, { usePartsPlans } from "./PartsPanel";
import WorkItemReceipts from "./WorkItemReceipts";
import { mayPublish, TaskPublication } from "./PublicationPanel";
import { api, type SessionActivity, type Glance } from "../api";
import type { Translate } from "../state";
import { hasWorkGoingOn, type BoardTask } from "../board";
import WorkItemForm, { type TaskCreation } from "./WorkItemForm";
import { createMemo, createSignal, For, onSettled, Show, type Accessor } from "solid-js";
import { ask } from "@tauri-apps/plugin-dialog";
import type { UsageLimit, WorkItem } from "../api";
import { FOLD_DAYS } from "../board";
import { pendingReason, taskTitleTooltip } from "../workItems";
import { errorMessage } from "../errors";
import { createAction } from "./actions";
import { createActivity, createBoardModel, type BoardRow } from "./boardModel";
import { useProject } from "./context";
import { t } from "./i18n";
import TaskCard from "./TaskCard";
import { Button, Icon, PageHeader } from "./ui";

import TaskDrawer from "./TaskDrawer";
import type { ConversationActions } from "./Conversation";

interface Props extends ConversationActions {
  paused: boolean;
  limits: UsageLimit[];

  opening?: { sessionId?: string; itemId?: string } | null;
  onOpened?: () => void;
  creation: TaskCreation | null;
  onCloseCreation: () => void;
  onCreate: (parent?: WorkItem) => void;
}

const labels = {
  pending: "work.pending",
  running: "board.running",
  needs_you: "board.needsYou",
  finished: "board.finished",
  done: "board.doneColumn",
};
type Column = keyof typeof labels;

export async function markDone(
  task: BoardTask,
  activity: Record<string, SessionActivity>,
  glances: Record<string, Glance>,
  name: string,
  t: Translate,
): Promise<void> {
  if (task.workItem) {
    await api.archiveWorkItem(task.workItem.id, true);
    return;
  }
  if (task.orchestration?.taskKey) {
    await api.archiveOrchestrationTask(task.orchestration.run.id, task.orchestration.taskKey, true);
    return;
  }
  if (task.orchestration?.run.status === "active") return;
  if (hasWorkGoingOn(task, activity, glances)) {
    const confirmed = await ask(t("board.markDoneConfirm", { name }), {
      title: t("board.markDone"),
      kind: "warning",
      okLabel: t("board.markDone"),
      cancelLabel: t("createBot.cancel"),
    });
    if (!confirmed) return;
  }
  await api.archiveSession(task.id);
}

export interface BoardData {
  activity: Record<string, SessionActivity>;
  glances: Record<string, Glance>;
  attentionSince: Record<string, string>;
}

export default function Board(props: Props) {
  const [done, setDone] = createSignal(false);
  const project = useProject();
  const data = createActivity(project, done, props.onError);
  return (
    <WorkBoard
      {...props}
      data={{ activity: data.activity, glances: data.glances, attentionSince: data.attention }}
      loaded={project.loaded()}
      showArchived={setDone}
    />
  );
}

export function WorkBoard(
  props: Props & { data: BoardData; now?: Date; loaded?: boolean; showArchived?: (done: boolean) => void },
) {
  const project = useProject();
  const { api, items } = project;
  const { plans, reload } = usePartsPlans(props.onError);
  const { busy, act } = createAction(props.onError);
  const [pending, setPending] = createSignal(false);
  const [done, setDone] = createSignal(false);
  const [selected, setSelected] = createSignal<string | null>(null);
  const [now, setNow] = createSignal(props.now ?? new Date());
  onSettled(() => {
    const interval = setInterval(() => setNow(new Date()), 30_000);
    return () => clearInterval(interval);
  });
  const data = { ...props.data, attention: props.data.attentionSince };
  const model = createBoardModel(
    project,
    () => props.paused,
    () => props.limits,
    data,
  );
  const columns = createMemo(() =>
    (Object.keys(labels) as Column[]).filter((key) => (key !== "pending" || pending()) && (key !== "done" || done())),
  );
  createEffect(
    () => {
      const next = props.opening;
      if (!next) return;
      return next.itemId ? model.byId().get(next.itemId) : model.forSession(next.sessionId ?? "");
    },
    (row) => {
      if (!row) return;
      setSelected(row.id);
      props.onOpened?.();
    },
  );
  const active = createMemo(() => model.byId().get(selected() ?? ""));
  const open = (item: WorkItem) => setSelected(item.id);
  const bots = createMemo(project.bots.list);

  function Actions(p: { item: WorkItem }) {
    const start = () =>
      p.item.state === "pending" && p.item.manual_start && !plans().some((run) => run.id === p.item.orchestration_id);
    const cancel = () => ["pending", "working", "needs_you"].includes(p.item.state);
    return (
      <Show when={start() || !p.item.archived_at || cancel()}>
        <div class="task-actions">
          {start() && (
            <button disabled={busy()} onClick={() => act(() => api.startWorkItem(p.item.id))}>
              {t("work.start")}
            </button>
          )}
          {!p.item.archived_at && (
            <button
              onClick={() => {
                setSelected(null);
                props.onCreate(p.item);
              }}
            >
              {t("work.addSubtask")}
            </button>
          )}
          {cancel() && (
            <button disabled={busy()} onClick={() => act(() => api.cancelWorkItem(p.item.id))}>
              {t("orchestration.cancelTask")}
            </button>
          )}
        </div>
      </Show>
    );
  }
  function Context(p: { row: BoardRow; detailed?: boolean; hideActions?: boolean }) {
    const item = p.row.item;
    const progress = p.row.progress;
    return (
      <div class="work-context">
        <Show when={items.byId[item().parent_id ?? ""]}>
          {(parent) => (
            <button class="link-button" onClick={() => open(parent())}>
              {t("work.parent", { title: parent().title })}
            </button>
          )}
        </Show>
        {item().depends_on.length > 0 && (
          <div>
            <span class="muted">{t("orchestration.prerequisites")}: </span>
            <For each={item().depends_on}>
              {(id) => (
                <Show when={items.byId[id]}>
                  {(dependency) => (
                    <button class="link-button work-dependency" onClick={() => open(dependency())}>
                      {dependency().title}
                    </button>
                  )}
                </Show>
              )}
            </For>
          </div>
        )}
        {progress().total > 0 && (
          <>
            <label class="work-progress">
              {t("work.progress", progress())}
              <progress
                max={progress().total}
                value={progress().finished}
                aria-label={t("work.progress", progress())}
              />
            </label>
            {progress().unsuccessful > 0 && (
              <p class="muted">{t("work.unsuccessful", { count: progress().unsuccessful })}</p>
            )}
            <ul class="work-children">
              <For each={p.row.children()}>
                {(child) => (
                  <li>
                    <button class="link-button" onClick={() => open(child)}>
                      {child.title}
                    </button>
                    <span class="muted"> · {t(labels[model.byId().get(child.id)?.status() ?? "pending"])}</span>
                  </li>
                )}
              </For>
            </ul>
          </>
        )}
        {item().execution?.state === "awaiting_review" && (
          <p class="muted">
            {t(
              plans().some((run) => run.id === item().orchestration_id)
                ? "parts.awaitingReview"
                : "work.awaitingReview",
            )}
          </p>
        )}
        {["failed", "blocked", "cancelled"].includes(item().outcome ?? "") && (
          <p class="task-state blocked">{t(`orchestration.state.${item().outcome}`)}</p>
        )}
        {item().turn_held && <p class="task-state blocked">{t("board.turnHeld")}</p>}
        {item().execution?.review && <p class="muted">{item().execution?.review}</p>}
        <Show when={p.detailed && item().execution}>
          {(execution) => (
            <details>
              <summary>{t("orchestration.details")}</summary>
              <p class="work-instructions">{item().instructions}</p>
              <h3>{t("orchestration.criteria")}</h3>
              <ul>
                <For each={execution().spec.acceptance_criteria}>{(criterion) => <li>{criterion}</li>}</For>
              </ul>
              {execution().result && (
                <>
                  <h3>{t("orchestration.result")}</h3>
                  <p class="work-instructions">{execution().result}</p>
                </>
              )}
            </details>
          )}
        </Show>
        {p.detailed && (
          <>
            <Show when={item().result_message_id} keyed>
              {(_id) => <WorkItemReceipts item={item()} items={items.list()} onError={props.onError} />}
            </Show>
            <Show when={mayPublish(item())}>
              <TaskPublication item={item()} onError={props.onError} />
            </Show>
            <For
              each={plans().filter(
                (run) => item().session_ids.includes(run.session_id) || item().orchestration_id === run.id,
              )}
            >
              {(run) => (
                <PartsPanel
                  run={run}
                  deliveryId={item().id}
                  taskKey={item().orchestration_id === run.id ? item().execution?.spec.key : undefined}
                  onChanged={reload}
                  onError={props.onError}
                />
              )}
            </For>
          </>
        )}
        {!p.hideActions && <Actions item={item()} />}
      </div>
    );
  }
  const archive = (id: string, value: boolean) => act(() => api.archiveWorkItem(id, value));
  function Card(p: { row: BoardRow }) {
    const { item, status, execution } = p.row;
    return (
      <Show
        when={execution()}
        fallback={
          <article class={`task-card ${status()}`}>
            <div class="task-card-head">
              <button
                class="task-title"
                title={taskTitleTooltip(item().title, item().instructions)}
                onClick={() => open(item())}
              >
                {item().title}
              </button>
            </div>
            <span class="task-state">
              {item().state !== "pending"
                ? t(labels[status()])
                : item().waiting_turn
                  ? t(item().orchestration_id ? "board.waitingTurn" : "board.waitingLine")
                  : t(
                      `work.${pendingReason(
                        item(),
                        item()
                          .depends_on.map((id) => items.byId[id])
                          .filter(Boolean),
                      )}`,
                    )}
            </span>
            <Context row={p.row} />
            {item().state === "finished" && (
              <button disabled={busy()} onClick={() => archive(item().id, true)}>
                {t("board.markDone")}
              </button>
            )}
            {item().archived_at && (
              <button disabled={busy()} onClick={() => archive(item().id, false)}>
                {t("archive.restore")}
              </button>
            )}
          </article>
        }
      >
        {(task) => (
          <TaskCard
            task={task()}
            bots={bots()}
            sessions={task().members}
            activity={data.activity}
            glances={data.glances}
            now={now()}
            onOpen={() => open(item())}
            onMarkDone={() => archive(item().id, true)}
            onError={props.onError}
          >
            <Context row={p.row} />
          </TaskCard>
        )}
      </Show>
    );
  }
  function Lane(p: { column: Column }) {
    const date = (w: WorkItem) => w.archived_at ?? w.finished_at ?? w.created_at;
    const rows = createMemo(() =>
      model
        .rows()
        .filter((row) => row.status() === p.column)
        .sort((a, b) =>
          p.column === "done" || p.column === "finished"
            ? date(b.item()).localeCompare(date(a.item()))
            : a.item().created_at.localeCompare(b.item().created_at),
        ),
    );
    const older = createMemo(() =>
      p.column === "finished"
        ? rows().filter(
            (row) =>
              !row.execution()?.unread &&
              new Date(date(row.item())).getTime() < now().getTime() - FOLD_DAYS * 86_400_000,
          )
        : [],
    );
    const shown = createMemo(() => {
      const hidden = new Set(older());
      return rows().filter((row) => !hidden.has(row));
    });
    function cards(list: Accessor<BoardRow[]>) {
      return <For each={list()}>{(row) => <Card row={row} />}</For>;
    }
    async function archiveOlder() {
      const ids = older().map((row) => row.id);
      if (
        await ask(t("board.markAllDoneConfirm", { count: ids.length }), {
          title: t("board.markAllDone"),
          kind: "warning",
        })
      ) {
        for (const id of ids) await api.archiveWorkItem(id, true);
      }
    }
    return (
      <section
        id={`work-${p.column}`}
        class={`board-column ${p.column}`}
        data-column={p.column}
        aria-label={t(labels[p.column])}
      >
        <div class="board-column-head">
          <h2>{t(labels[p.column])}</h2>
          <span class="board-count">{rows().length}</span>
        </div>
        {rows().length ? (
          cards(shown)
        ) : (
          <div class="board-empty">{props.loaded !== false && !project.error() ? t("board.emptyColumn") : ""}</div>
        )}
        {older().length > 0 && (
          <details class="board-fold">
            <summary>{t("board.older", { n: older().length })}</summary>
            <div class="board-fold-body">
              {cards(older)}
              <button disabled={busy()} onClick={() => act(archiveOlder)}>
                {t("board.markAllDone")}
              </button>
            </div>
          </details>
        )}
      </section>
    );
  }
  return (
    <div class="board">
      <div class="board-header">
        <PageHeader
          title={t("board.title")}
          actions={
            <>
              <button
                aria-expanded={pending() ? "true" : "false"}
                aria-controls="work-pending"
                onClick={() => setPending((v) => !v)}
              >
                {t(pending() ? "work.hidePending" : "work.showPending", {
                  count: model.rows().filter((row) => row.status() === "pending").length,
                })}
              </button>
              <button
                aria-expanded={done() ? "true" : "false"}
                aria-controls="work-done"
                onClick={() => {
                  props.showArchived?.(!done());
                  setDone((v) => !v);
                }}
              >
                {t(done() ? "board.hideDone" : "board.showDone")}
              </button>
              <button onClick={() => void api.setPaused(!props.paused).catch(props.onError)}>
                {t(props.paused ? "board.resume" : "board.pause")}
              </button>
              <Button
                variant="primary"
                onClick={() => {
                  setSelected(null);
                  props.onCreate();
                }}
              >
                <Icon name="plus" />
                {t("board.newTask")}
              </Button>
            </>
          }
        />
      </div>
      {props.paused && <p class="board-note muted">{t("board.pausedNote")}</p>}
      {props.loaded === false && !project.error() && <p role="status">{t("work.loading")}</p>}
      {project.error() != null && (
        <div class="error" role="alert">
          {t("work.loadFailed")} {errorMessage(t, project.error())}
          <button onClick={() => void project.reloadItems()}>{t("work.retry")}</button>
        </div>
      )}
      <div class="board-columns work-columns" style={{ "--work-columns": String(columns().length) }}>
        <For each={columns()}>{(column) => <Lane column={column} />}</For>
      </div>
      <Show keyed when={props.creation}>
        {(creation) => (
          <WorkItemForm
            creation={creation}
            bots={bots()}
            siblings={items.list().filter((w) => w.parent_id === creation.parent?.id)}
            onClose={props.onCloseCreation}
            onSaved={(item) => {
              items.replace([item, ...items.list().filter((w) => w.id !== item.id)]);
              void project.reloadItems();
              props.onCloseCreation();
            }}
          />
        )}
      </Show>
      <Show keyed when={!props.creation && active()}>
        {(row) => (
          <Show
            when={row.execution()}
            fallback={
              <aside class="drawer" aria-label={row.item().title}>
                <header class="drawer-header">
                  <div class="drawer-top">
                    <h2 class="drawer-title">{row.item().title}</h2>
                    <Button
                      variant="ghost"
                      class="icon-button"
                      aria-label={t("board.close")}
                      onClick={() => setSelected(null)}
                    >
                      <Icon name="close" />
                    </Button>
                  </div>
                </header>
                <div class="drawer-body work-details">
                  <Context row={row} detailed />
                </div>
              </aside>
            }
          >
            {(task) => (
              <TaskDrawer
                {...props}
                activity={data.activity}
                task={task()}
                now={now()}
                onClose={() => setSelected(null)}
                onMarkDone={() => archive(row.id, true)}
                actions={<Actions item={row.item()} />}
                details={
                  <div class="work-details drawer-work-details">
                    <Context row={row} detailed hideActions />
                  </div>
                }
              />
            )}
          </Show>
        )}
      </Show>
    </div>
  );
}
