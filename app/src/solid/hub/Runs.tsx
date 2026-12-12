import { createSignal, Show } from "solid-js";
import { t } from "../i18n";
import { ask } from "@tauri-apps/plugin-dialog";
import { answerBody } from "../../answer";
import type { SessionView } from "../../api";
import { useProjectApi } from "../context";
import { runMapState } from "../../workflows";
import WorkflowPause from "../WorkflowPause";
import { lazy } from "solid-js";
const WorkflowMap = lazy(() => import("../WorkflowMap"));
import { createAction } from "../actions";
import {
  DateTime,
  Day,
  Feedback,
  Records,
  Result,
  Search,
  Select,
  Status,
  Trace,
  useHub,
  useMounted,
  useRead,
} from "./shared";

export function Answer(props: { session: SessionView }) {
  // Start fresh when the same bot asks a different question.
  return (
    <Show keyed when={JSON.stringify([props.session.id, props.session.waiting_question_id])}>
      {(_question) => <Reply session={props.session} />}
    </Show>
  );
}
function Reply(props: { session: SessionView }) {
  const api = useProjectApi(),
    _hub = useHub();
  const [text, set] = createSignal("");
  const { busy, act } = createAction(_hub.onError);
  const state = useRead(
    () => props.session.id + props.session.waiting_question_id,
    () => 0,
    async () =>
      props.session.waiting_question_id
        ? (await api.sessionActivity([props.session.id]))[0]?.question
        : api.sessionSnapshot(props.session.id),
  );
  const mounted = useMounted();
  const send = (option?: string) =>
    act(async () => {
      const [current] = await api.listSessions().then((list) => list.filter((s) => s.id === props.session.id));
      if (!mounted.current) return;
      if (!current || current.waiting_question_id !== props.session.waiting_question_id) throw Error(t("hub.changed"));
      await api.sendMessage(
        props.session.bot_id,
        props.session.id,
        option ? answerBody(option, text()) : text().trim(),
      );
      set("");
      await api.markSessionSeen(props.session.id);
    });
  return (
    <section>
      {state.error != null ? <Feedback {...state} /> : <pre>{state.data}</pre>}
      {props.session.waiting_question_id ? (
        <>
          <textarea aria-label={t("overview.answer")} value={text()} onInput={(e) => set(e.currentTarget.value)} />
          <div class="hub-tools">
            {props.session.waiting_options.map((o) => (
              <button disabled={busy()} onClick={() => send(o)}>
                {o}
              </button>
            ))}
            <button class="primary" disabled={busy() || !text().trim()} onClick={() => send()}>
              {t("board.send")}
            </button>
          </div>
        </>
      ) : (
        <div class="hub-tools">
          {state.data &&
            (["continue", "cancel"] as const).map((a) => (
              <button disabled={busy()} onClick={() => act(() => api.answerDialog(props.session.id, a))}>
                {t("attention." + a)}
              </button>
            ))}
          <button disabled={busy()} onClick={() => act(() => api.restartSession(props.session.id))}>
            {t("attention.restart")}
          </button>
        </div>
      )}
    </section>
  );
}

function Run(props: { id: string }) {
  const api = useProjectApi(),
    _hub2 = useHub();
  const { busy, act } = createAction(_hub2.onError);
  const mounted = useMounted();
  const state = useRead(
    () => props.id,
    () => _hub2.revision,
    () => api.runDetail(props.id),
  );
  return <>{content()}</>;
  function content() {
    if (!state.data) return <Feedback {...state} />;
    const {
      view: { run, visits, overrides },
      glance,
      approvals,
      decisions,
    } = state.data;
    const delivery = _hub2.deliveries.find((d) => d.id === _hub2.runs.find((r) => r.id === props.id)?.delivery);
    const duration = Math.max(
      0,
      Math.round(((run.ended_at ? Date.parse(run.ended_at) : Date.now()) - Date.parse(run.created_at)) / 1000),
    );
    const children = _hub2.runs.filter(
      (r) => r.parent === props.id || (delivery?.run === props.id && r.delivery === delivery.id && r.id !== props.id),
    );
    const waiting = _hub2.sessions.filter(
      (s) =>
        visits.some((v) => !v.ended_at && v.session_id === s.id) &&
        (s.waiting_question_id || s.status === "needs_attention"),
    );
    return (
      <>
        <h2>{run.name}</h2>
        <p>
          <Status value={run.status} /> · {glance.step} {glance.handle && "@" + glance.handle}
          {glance.round && " · " + t("planReview.round", { n: glance.round.round, max: glance.round.max })}
        </p>
        <small>
          <DateTime date={run.created_at} /> → <DateTime date={run.ended_at} /> ·{" "}
          {t("hub.duration", { minutes: Math.floor(duration / 60), seconds: duration % 60 })}
        </small>
        <p class="hub-request">{run.request}</p>
        {run.request_files.map((path) => (
          <code>{path.split("/").pop()}</code>
        ))}
        {delivery && (
          <p>
            {t("hub.delivery")} · {delivery.title}
          </p>
        )}
        <Trace run={props.id} except="runs" />
        {glance.pause && <WorkflowPause glance={glance} onError={_hub2.onError} />}
        {waiting.map((s) => (
          <Answer session={s} />
        ))}
        {run.status === "running" && (
          <button
            disabled={busy()}
            onClick={() =>
              act(async () => {
                if (
                  (await ask(t("board.workflowStopConfirm", { name: run.name }), { kind: "warning" })) &&
                  mounted.current
                )
                  await api.stopRun(props.id);
              })
            }
          >
            {t("board.workflowStop")}
          </button>
        )}
        {children.length > 0 && (
          <div class="hub-tools">
            {t("hub.children")}
            {children.map((child) => (
              <button onClick={() => _hub2.go("runs", { selected: child.id })}>
                {child.name} · <Status value={child.status} />
              </button>
            ))}
          </div>
        )}
        <WorkflowMap def={run.def} bots={_hub2.bots} state={runMapState(run.def, visits, overrides)} />
        <ol class="hub-history">
          {visits.map((v) => {
            const step = run.def.steps.find((s) => s.id === v.step_id);
            const bot = _hub2.bots.find((b) => b.id === step?.bot_id);
            const approval = approvals.find((a) => a.ord === v.ord);
            const status = v.outcome === "skipped" ? "skipped" : (approval?.status ?? v.verdict ?? v.outcome);
            return (
              <li>
                <strong>{step?.name ?? v.step_id}</strong> · {bot?.handle ?? step?.bot_id}{" "}
                {status && <Status value={status} />}
                <div>
                  <small>
                    <DateTime date={v.started_at} /> → <DateTime date={v.ended_at} />
                  </small>
                </div>
                {approval && (
                  <p>
                    {approval.by} {approval.comment} · {approval.files.map((f) => f.name).join(", ")}
                  </p>
                )}
                {decisions
                  .filter((d) => d.visit === v.id)
                  .map((d) => (
                    <p>
                      {d.question} · {d.answer ?? t("hub.outstanding")}
                    </p>
                  ))}
                <Result id={v.request_message} label={t("hub.request")} />
                <Result id={v.result_message} />
                {!v.result_message && v.ended_at && <span class="muted">{t("hub.unknown")}</span>}
              </li>
            );
          })}
        </ol>
      </>
    );
  }
}

export default function Runs() {
  const api = useProjectApi(),
    _hub3 = useHub();
  const query = () => {
    const { selected, ...query } = _hub3.filter;
    return query;
  };
  const state = useRead(
    () => JSON.stringify(query()),
    () => _hub3.revision,
    () => api.workflowHistory(query()),
  );
  const search = (
    <Search>
      <Select
        field="workflow"
        options={[...new Map(_hub3.runs.map((r) => [r.workflow ?? r.name, r.name])).entries()]}
      />
      <Select field="status" options={["active", "running", "paused", "finished", "stopped"]} />
      <Select field="bot" options={_hub3.bots.map((b) => [b.id, b.handle])} />
      <Day />
      {_hub3.filter.delivery && <Select field="delivery" options={_hub3.deliveries.map((d) => [d.id, d.title])} />}
    </Search>
  );
  return (
    <>
      {search}
      {content()}
    </>
  );
  function content() {
    const selected = _hub3.filter.selected;

    return (
      <>
        {state.data ? (
          <Records
            paged
            more={state.data.length > 25}
            rows={state.data.map((r) => ({
              id: r.id,
              title: r.name,
              meta: (
                <>
                  <Status value={r.status} /> · {r.step} {_hub3.bots.find((b) => b.id === r.bot)?.handle}{" "}
                  {r.round && " · " + r.round}
                  <br />
                  {r.request}
                  <br />
                  <DateTime date={r.started} />
                </>
              ),
            }))}
            detail={selected && <Run id={selected} />}
          />
        ) : state.error ? (
          <Feedback {...state} />
        ) : selected ? (
          <Run id={selected} />
        ) : (
          <p>{t("overview.loading")}</p>
        )}
      </>
    );
  }
}
