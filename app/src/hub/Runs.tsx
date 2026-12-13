import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ask } from "@tauri-apps/plugin-dialog";
import { answerBody } from "../answer";
import type { SessionView } from "../api";
import { useProjectApi } from "../projectContext";
import { runMapState } from "../workflows";
import WorkflowPause from "../components/WorkflowPause";
import WorkflowMap from "../components/WorkflowMap";
import { useAct } from "../components/useAct";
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

export function Answer({ session }: { session: SessionView }) {
  const { t } = useTranslation(),
    api = useProjectApi(),
    { onError } = useHub();
  const [text, set] = useState("");
  const { busy, act } = useAct(onError);
  const state = useRead(session.id + session.waiting_question_id, 0, async () =>
    session.waiting_question_id
      ? (await api.sessionActivity([session.id]))[0]?.question
      : api.sessionSnapshot(session.id),
  );
  const mounted = useMounted();
  const send = (option?: string) =>
    act(async () => {
      const [current] = await api.listSessions().then((list) => list.filter((s) => s.id === session.id));
      if (!mounted.current) return;
      if (!current || current.waiting_question_id !== session.waiting_question_id) throw Error(t("hub.changed"));
      await api.sendMessage(session.bot_id, session.id, option ? answerBody(option, text) : text.trim());
      set("");
      await api.markSessionSeen(session.id);
    });
  return (
    <section>
      {state.error != null ? <Feedback {...state} /> : <pre>{state.data}</pre>}
      {session.waiting_question_id ? (
        <>
          <textarea aria-label={t("overview.answer")} value={text} onChange={(e) => set(e.target.value)} />
          <div className="hub-tools">
            {session.waiting_options.map((o) => (
              <button key={o} disabled={busy} onClick={() => send(o)}>
                {o}
              </button>
            ))}
            <button className="primary" disabled={busy || !text.trim()} onClick={() => send()}>
              {t("board.send")}
            </button>
          </div>
        </>
      ) : (
        <div className="hub-tools">
          {state.data &&
            (["continue", "cancel"] as const).map((a) => (
              <button key={a} disabled={busy} onClick={() => act(() => api.answerDialog(session.id, a))}>
                {t("attention." + a)}
              </button>
            ))}
          <button disabled={busy} onClick={() => act(() => api.restartSession(session.id))}>
            {t("attention.restart")}
          </button>
        </div>
      )}
    </section>
  );
}

function Run({ id }: { id: string }) {
  const { t } = useTranslation(),
    api = useProjectApi(),
    { bots, sessions, revision, onError, runs, deliveries, go } = useHub();
  const { busy, act } = useAct(onError);
  const mounted = useMounted();
  const state = useRead(id, revision, () => api.runDetail(id));
  if (!state.data) return <Feedback {...state} />;
  const {
    view: { run, visits, overrides },
    glance,
    approvals,
    decisions,
  } = state.data;
  const delivery = deliveries.find((d) => d.id === runs.find((r) => r.id === id)?.delivery);
  const duration = Math.max(
    0,
    Math.round(((run.ended_at ? Date.parse(run.ended_at) : Date.now()) - Date.parse(run.created_at)) / 1000),
  );
  const children = runs.filter(
    (r) => r.parent === id || (delivery?.run === id && r.delivery === delivery.id && r.id !== id),
  );
  const waiting = sessions.filter(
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
      <p className="hub-request">{run.request}</p>
      {run.request_files.map((path) => (
        <code key={path}>{path.split("/").pop()}</code>
      ))}
      {delivery && (
        <p>
          {t("hub.delivery")} · {delivery.title}
        </p>
      )}
      <Trace run={id} except="runs" />
      {glance.pause && <WorkflowPause glance={glance} onError={onError} />}
      {waiting.map((s) => (
        <Answer key={s.id + s.waiting_question_id} session={s} />
      ))}
      {run.status === "running" && (
        <button
          disabled={busy}
          onClick={() =>
            act(async () => {
              if (
                (await ask(t("board.workflowStopConfirm", { name: run.name }), { kind: "warning" })) &&
                mounted.current
              )
                await api.stopRun(id);
            })
          }
        >
          {t("board.workflowStop")}
        </button>
      )}
      {children.length > 0 && (
        <div className="hub-tools">
          {t("hub.children")}
          {children.map((child) => (
            <button key={child.id} onClick={() => go("runs", { selected: child.id })}>
              {child.name} · <Status value={child.status} />
            </button>
          ))}
        </div>
      )}
      <WorkflowMap def={run.def} bots={bots} state={runMapState(run.def, visits, overrides)} />
      <ol className="hub-history">
        {visits.map((v) => {
          const step = run.def.steps.find((s) => s.id === v.step_id);
          const bot = bots.find((b) => b.id === step?.bot_id);
          const approval = approvals.find((a) => a.ord === v.ord);
          const status = v.outcome === "skipped" ? "skipped" : (approval?.status ?? v.verdict ?? v.outcome);
          return (
            <li key={v.id}>
              <strong>{step?.name ?? v.step_id}</strong> · {status !== "skipped" && (bot?.handle ?? step?.bot_id)} {overrides.includes(v.id) && t("overview.overridden")}{" "}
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
                .map((d, i) => (
                  <p key={i}>
                    {d.question} · {d.answer ?? t("hub.outstanding")}
                  </p>
                ))}
              <Result id={v.request_message} label={t("hub.request")} />
              <Result id={v.result_message} />
              {!v.result_message && v.ended_at && <span className="muted">{t("hub.unknown")}</span>}
            </li>
          );
        })}
      </ol>
    </>
  );
}

export default function Runs() {
  const { t } = useTranslation(),
    api = useProjectApi(),
    { filter, revision, bots, runs, deliveries } = useHub();
  const { selected, ...query } = filter;
  const state = useRead(JSON.stringify(query), revision, () => api.workflowHistory(query));
  const workflows = [...new Map(runs.map((r) => [r.workflow ?? r.name, r.name])).entries()];
  return (
    <>
      <Search>
        <Select field="workflow" options={workflows} />
        <Select field="status" options={["active", "running", "paused", "finished", "stopped"]} />
        <Select field="bot" options={bots.map((b) => [b.id, b.handle])} />
        <Day />
        {filter.delivery && <Select field="delivery" options={deliveries.map((d) => [d.id, d.title])} />}
      </Search>
      {state.data ? (
        <Records
          paged
          more={state.data.length > 25}
          rows={state.data.map((r) => ({
            id: r.id,
            title: r.name,
            meta: (
              <>
                <Status value={r.status} /> · {r.step} {bots.find((b) => b.id === r.bot)?.handle}{" "}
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
