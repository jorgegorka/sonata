import { ask } from "@tauri-apps/plugin-dialog";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { ApprovalView, DecisionView, Message, RunGlance } from "../api";
import { opensPrograms } from "../files";
import { useProjectApi } from "../projectContext";
import type { Translate } from "../state";
import { checksAgain, pauseText } from "../workflows";
import { Icon } from "./ui";
import { useAct } from "./useAct";

type Api = ReturnType<typeof useProjectApi>;

interface Props {
  glance: RunGlance;
  onError: (e: unknown) => void;
  /** False when the host already shows what the run waits for. */
  headline?: boolean;
}

/** What a block needs to act on the run: one call at a time for all its buttons. */
interface Acting {
  glance: RunGlance;
  api: Api;
  busy: boolean;
  act: (call: () => Promise<unknown>) => void;
  onError: (e: unknown) => void;
  stop: ReactNode;
}

async function stopConfirmed(api: Api, glance: RunGlance, t: Translate): Promise<void> {
  const confirmed = await ask(t("board.workflowStopConfirm", { name: glance.name }), {
    title: t("board.workflowStop"),
    kind: "warning",
    okLabel: t("board.workflowStop"),
    cancelLabel: t("createBot.cancel"),
  });
  if (confirmed) await api.stopRun(glance.run_id);
}

export default function WorkflowPause({ glance, onError, headline = true }: Props) {
  const { t } = useTranslation();
  const api = useProjectApi();
  const { busy, act } = useAct(onError);
  const { pause, run_id: run, handle, outcomes } = glance;
  if (pause === null) return null;
  const stop = (
    <button className="push" disabled={busy} onClick={() => act(() => stopConfirmed(api, glance, t))}>
      {t("board.workflowStop")}
    </button>
  );
  const acting: Acting = { glance, api, busy, act, onError, stop };
  let body: ReactNode;
  switch (pause.kind) {
    case "approval":
      body = glance.approval ? (
        <ApprovalBlock key={glance.approval.approval_id} {...acting} view={glance.approval} />
      ) : (
        <div className="task-actions">{stop}</div>
      );
      break;
    case "decision":
      body = glance.decision ? (
        <DecisionBlock key={glance.decision.decision_id} {...acting} view={glance.decision} />
      ) : (
        <div className="task-actions">{stop}</div>
      );
      break;
    case "review_rounds":
      body = <RoundsBlock {...acting} />;
      break;
    case "verdict":
      body = <TryAgainBlock {...acting} />;
      break;
    case "not_independent":
      // Only an earlier version of Sonata paused a run on two steps' AI companies. Check again goes on with it,
      // unless the paused step's own bot was removed and no Delivery role gives it another.
      body = (
        <div className="task-actions">
          {checksAgain(glance) && (
            <button className="primary" disabled={busy} onClick={() => act(() => api.retryStep(run, null))}>
              {t("board.workflowCheckAgain")}
            </button>
          )}
          {stop}
        </div>
      );
      break;
    default:
      body = (
        <div className="task-actions">
          {pause.kind === "bot_missing" && glance.role && (
            <button className="primary" disabled={busy} onClick={() => act(() => api.retryStep(run, null))}>
              {t("board.workflowCheckAgain")}
            </button>
          )}
          {pause.kind === "visit_cap" && (
            <button className="primary" disabled={busy} onClick={() => act(() => api.anotherRound(run))}>
              {t("board.workflowAnotherRound")}
            </button>
          )}
          {pause.kind === "no_result" &&
            !glance.gated &&
            (outcomes.length > 0 ? (
              outcomes.map((outcome) => (
                <button key={outcome} disabled={busy} onClick={() => act(() => api.pickOutcome(run, outcome))}>
                  {outcome}
                </button>
              ))
            ) : (
              <button disabled={busy} onClick={() => act(() => api.pickOutcome(run, null))}>
                {t("board.workflowGoOn")}
              </button>
            ))}
          {pause.kind === "no_result" && handle !== null && (
            <button disabled={busy} onClick={() => act(() => api.remindStep(run))}>
              {t("board.workflowRemind", { handle })}
            </button>
          )}
          {stop}
        </div>
      );
  }
  return (
    <div className="workflow-pause">
      {headline && <p className="task-what">{pauseText(glance, t)}</p>}
      {body}
    </div>
  );
}

/** The text of the message `pick` finds in the chat of `sessionId`; null until it is read, or when there is none. */
function useChatText(
  api: Api,
  sessionId: string | null,
  pick: (messages: Message[]) => Message | undefined,
  key: string,
  onError: (e: unknown) => void,
): string | null {
  const [found, setFound] = useState<{ key: string; text: string } | null>(null);
  const latest = useRef({ pick, onError });
  latest.current = { pick, onError };
  useEffect(() => {
    if (sessionId === null) return;
    let live = true;
    api
      .getSessionMessages(sessionId)
      .then((messages) => {
        if (live) setFound({ key, text: latest.current.pick(messages)?.body.trim() ?? "" });
      })
      .catch((e: unknown) => {
        if (live) latest.current.onError(e);
      });
    return () => {
      live = false;
    };
  }, [api, sessionId, key]);
  return found?.key === key && found.text !== "" ? found.text : null;
}

function ApprovalBlock({ glance, api, busy, act, onError, stop, view }: Acting & { view: ApprovalView }) {
  const { t } = useTranslation();
  const [note, setNote] = useState("");
  const comment = note.trim();
  const files = view.artifacts;
  const result = view.result_message_id;
  const text = useChatText(
    api,
    files.length === 0 && result !== null ? glance.holder : null,
    (messages) => messages.find((m) => m.id === result),
    result ?? "",
    onError,
  );
  const answer = (decided: "approved" | "changes_requested", said: string | null) =>
    act(() => api.answerApproval(glance.run_id, view.approval_id, decided, said));
  const check = view.instructions.trim();
  const label = t("board.workflowApprovalNote");
  return (
    <>
      {!!view.inferred?.length && <section>
        <strong>{t("board.inferredRequirements")}</strong>
        <ul>{view.inferred.map((line,i)=><li key={i}>{line}</li>)}</ul>
      </section>}
      {view.changed.length > 0 && (
        <p className="workflow-changed">{t("board.workflowApprovalChanged", { files: view.changed.join(", ") })}</p>
      )}
      {view.removed.map((file) => (
        <p key={file} className="workflow-changed">
          {t("board.workflowApprovalRemoved", { file })}
        </p>
      ))}
      {files.length > 0 && (
        <>
          <p className="workflow-label">{t("board.workflowApprovalFiles")}</p>
          <ul className="task-files">
            {files.map((file, i) => (
              <li key={`${i}-${file.name}`}>
                <button
                  className="chip task-file"
                  title={file.name}
                  onClick={() =>
                    void api.openAttachment(view.request_message_id, i, opensPrograms(file.name)).catch(onError)
                  }
                >
                  <Icon name="attach" />
                  <span>{file.name}</span>
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
      {files.length === 0 && text !== null && (
        <>
          <p className="workflow-label">{t("board.workflowApprovalText")}</p>
          <p className="workflow-result">{text}</p>
        </>
      )}
      {check !== "" && <p className="workflow-check">{check}</p>}
      <textarea
        rows={2}
        spellCheck={false}
        value={note}
        onChange={(e) => setNote(e.target.value)}
        placeholder={label}
        aria-label={label}
      />
      <div className="task-actions">
        <button className="primary" disabled={busy} onClick={() => answer("approved", comment || null)}>
          {t("board.workflowApprove")}
        </button>
        <button
          disabled={busy || comment === ""}
          title={comment === "" ? t("board.workflowChangesComment") : undefined}
          onClick={() => answer("changes_requested", comment)}
        >
          {t("board.workflowRequestChanges")}
        </button>
        {stop}
      </div>
    </>
  );
}

function DecisionBlock({ glance, api, busy, act, onError, stop, view }: Acting & { view: DecisionView }) {
  const { t } = useTranslation();
  const [other, setOther] = useState("");
  const why = useChatText(
    api,
    glance.holder,
    (messages) => messages.find((m) => m.id === view.result_message_id),
    view.result_message_id,
    onError,
  );
  const answer = (text: string) => act(() => api.answerDecision(glance.run_id, view.decision_id, text));
  const label = t("board.workflowOtherAnswer");
  return (
    <>
      <p className="workflow-question">{view.question}</p>
      {view.options.length > 0 && (
        <div className="answer-options">
          {view.options.map((option) => (
            <button key={option} disabled={busy} onClick={() => answer(option)}>
              {option}
            </button>
          ))}
        </div>
      )}
      <div className="task-answer">
        <textarea
          rows={2}
          spellCheck={false}
          value={other}
          onChange={(e) => setOther(e.target.value)}
          placeholder={label}
          aria-label={label}
        />
        <button className="primary" disabled={busy || other.trim() === ""} onClick={() => answer(other.trim())}>
          {t("board.workflowAnswer")}
        </button>
      </div>
      {why !== null && (
        <details className="workflow-why">
          <summary>{t("board.workflowWhy")}</summary>
          <p className="workflow-result">{why}</p>
        </details>
      )}
      <div className="task-actions">{stop}</div>
    </>
  );
}

function RoundsBlock({ glance, api, busy, act, stop }: Acting) {
  const { t } = useTranslation();
  const [continuing, setContinuing] = useState(false);
  const [note, setNote] = useState("");
  const label = t("board.workflowContinueNote");
  return (
    <>
      <div className="task-actions">
        <button className="primary" disabled={busy} onClick={() => act(() => api.anotherRound(glance.run_id))}>
          {t("board.workflowAnotherRound")}
        </button>
        {!glance.mandatory_review && !continuing && (
          <button disabled={busy} onClick={() => setContinuing(true)}>
            {t("board.workflowContinueAnyway")}
          </button>
        )}
        {stop}
      </div>
      {!glance.mandatory_review && continuing && (
        <div className="task-answer">
          <textarea
            rows={2}
            spellCheck={false}
            autoFocus
            value={note}
            onChange={(e) => setNote(e.target.value)}
            placeholder={label}
            aria-label={label}
          />
          <button
            disabled={busy || note.trim() === ""}
            onClick={() => act(() => api.continueAnyway(glance.run_id, note.trim()))}
          >
            {t("board.workflowContinueAnyway")}
          </button>
        </div>
      )}
    </>
  );
}

function TryAgainBlock({ glance, api, busy, act, stop }: Acting) {
  const { t } = useTranslation();
  const [note, setNote] = useState("");
  const said = note.trim();
  const handle = glance.handle ?? "";
  const back = glance.send_back;
  const label = t(back ? "board.workflowSendBackNote" : "board.workflowTryAgainNote", { handle });
  return (
    <>
      <textarea
        rows={2}
        spellCheck={false}
        value={note}
        onChange={(e) => setNote(e.target.value)}
        placeholder={label}
        aria-label={label}
      />
      <div className="task-actions">
        <button
          className="primary"
          disabled={busy}
          onClick={() => act(() => api.retryStep(glance.run_id, said || null))}
        >
          {t("board.workflowTryAgain", { handle })}
        </button>
        {back && (
          <button
            disabled={busy || said === ""}
            title={said === "" ? t("board.workflowSendBackComment") : undefined}
            onClick={() => act(() => api.sendBack(glance.run_id, said))}
          >
            {t("board.workflowSendBack", { step: back.step, handle: back.handle })}
          </button>
        )}
        {stop}
      </div>
    </>
  );
}

export function StopRun({ glance, onError }: { glance: RunGlance; onError: (e: unknown) => void }) {
  const { t } = useTranslation();
  const api = useProjectApi();
  const { busy, act } = useAct(onError);
  return (
    <div className="task-actions">
      <button className="push" disabled={busy} onClick={() => act(() => stopConfirmed(api, glance, t))}>
        {t("board.workflowStop")}
      </button>
    </div>
  );
}
