import type { JSX } from "@solidjs/web";
import { createSignal, onSettled, Show } from "solid-js";
import { t } from "./i18n";
import { ask } from "@tauri-apps/plugin-dialog";

import type { ApprovalView, DecisionView, Message, RunGlance } from "../api";
import { opensPrograms } from "../files";
import { useProjectApi } from "./context";
import type { Translate } from "../state";
import { checksAgain, pauseText } from "../workflows";
import { Icon } from "./ui";
import { createAction } from "./actions";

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
  stop: JSX.Element;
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

export default function WorkflowPause(props: Props) {
  return (
    <Show keyed when={props.glance}>
      {(glance) => <PauseContent {...props} glance={glance} />}
    </Show>
  );
}
function PauseContent(props: Props) {
  const api = useProjectApi();
  const { busy, act } = createAction(props.onError);
  const { pause, run_id: run, handle, outcomes } = props.glance;
  if (pause === null) return null;
  const stop = (
    <button class="push" disabled={busy()} onClick={() => act(() => stopConfirmed(api, props.glance, t))}>
      {t("board.workflowStop")}
    </button>
  );

  const acting: Acting = {
    glance: props.glance,
    api,
    get busy() {
      return busy();
    },
    act,
    onError: props.onError,
    stop,
  };
  let body: JSX.Element;
  switch (pause.kind) {
    case "approval":
      body = props.glance.approval ? (
        <ApprovalBlock {...acting} view={props.glance.approval} />
      ) : (
        <div class="task-actions">{stop}</div>
      );

      break;
    case "decision":
      body = props.glance.decision ? (
        <DecisionBlock {...acting} view={props.glance.decision} />
      ) : (
        <div class="task-actions">{stop}</div>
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
        <div class="task-actions">
          {checksAgain(props.glance) && (
            <button class="primary" disabled={busy()} onClick={() => act(() => api.retryStep(run, null))}>
              {t("board.workflowCheckAgain")}
            </button>
          )}
          {stop}
        </div>
      );

      break;
    default:
      body = (
        <div class="task-actions">
          {pause.kind === "bot_missing" && props.glance.role && (
            <button class="primary" disabled={busy()} onClick={() => act(() => api.retryStep(run, null))}>
              {t("board.workflowCheckAgain")}
            </button>
          )}
          {pause.kind === "visit_cap" && (
            <button class="primary" disabled={busy()} onClick={() => act(() => api.anotherRound(run))}>
              {t("board.workflowAnotherRound")}
            </button>
          )}
          {pause.kind === "no_result" &&
            !props.glance.gated &&
            (outcomes.length > 0 ? (
              outcomes.map((outcome) => (
                <button disabled={busy()} onClick={() => act(() => api.pickOutcome(run, outcome))}>
                  {outcome}
                </button>
              ))
            ) : (
              <button disabled={busy()} onClick={() => act(() => api.pickOutcome(run, null))}>
                {t("board.workflowGoOn")}
              </button>
            ))}
          {pause.kind === "no_result" && handle !== null && (
            <button disabled={busy()} onClick={() => act(() => api.remindStep(run))}>
              {t("board.workflowRemind", { handle })}
            </button>
          )}
          {stop}
        </div>
      );
  }
  return (
    <div class="workflow-pause">
      {(props.headline ?? true) && <p class="task-what">{pauseText(props.glance, t)}</p>}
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
): () => string | null {
  const [found, setFound] = createSignal<{ key: string; text: string } | null>(null);
  onSettled(() => {
    if (sessionId === null) return;
    let live = true;
    api
      .getSessionMessages(sessionId)
      .then((messages) => {
        if (live) setFound({ key, text: pick(messages)?.body.trim() ?? "" });
      })
      .catch((e: unknown) => {
        if (live) onError(e);
      });
    return () => {
      live = false;
    };
  });
  return () => found()?.text || null;
}

function ApprovalBlock(props: Acting & { view: ApprovalView }) {
  const [note, setNote] = createSignal("");
  const comment = () => note().trim();
  const files = props.view.artifacts;
  const result = props.view.result_message_id;
  const text = useChatText(
    props.api,

    files.length === 0 && result !== null ? props.glance.holder : null,
    (messages) => messages.find((m) => m.id === result),
    result ?? "",
    props.onError,
  );
  const answer = (decided: "approved" | "changes_requested", said: string | null) =>
    props.act(() => props.api.answerApproval(props.glance.run_id, props.view.approval_id, decided, said));
  const check = props.view.instructions.trim();
  const label = t("board.workflowApprovalNote");
  return (
    <>
      {!!props.view.inferred?.length && (
        <section>
          <strong>{t("board.inferredRequirements")}</strong>
          <ul>{props.view.inferred.map((line) => <li>{line}</li>)}</ul>
        </section>
      )}
      {props.view.changed.length > 0 && (
        <p class="workflow-changed">{t("board.workflowApprovalChanged", { files: props.view.changed.join(", ") })}</p>
      )}
      {props.view.removed.map((file) => (
        <p class="workflow-changed">{t("board.workflowApprovalRemoved", { file })}</p>
      ))}
      {files.length > 0 && (
        <>
          <p class="workflow-label">{t("board.workflowApprovalFiles")}</p>
          <ul class="task-files">
            {files.map((file, i) => (
              <li>
                <button
                  class="chip task-file"
                  title={file.name}
                  onClick={() =>
                    void props.api
                      .openAttachment(props.view.request_message_id, i, opensPrograms(file.name))
                      .catch(props.onError)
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
      {files.length === 0 && text() !== null && (
        <>
          <p class="workflow-label">{t("board.workflowApprovalText")}</p>
          <p class="workflow-result">{text()}</p>
        </>
      )}
      {check !== "" && <p class="workflow-check">{check}</p>}
      <textarea
        rows={2}
        spellcheck={false}
        value={note()}
        onInput={(e) => setNote(e.currentTarget.value)}
        placeholder={label}
        aria-label={label}
      />

      <div class="task-actions">
        <button class="primary" disabled={props.busy} onClick={() => answer("approved", comment() || null)}>
          {t("board.workflowApprove")}
        </button>
        <button
          disabled={props.busy || comment() === ""}
          title={comment() === "" ? t("board.workflowChangesComment") : undefined}
          onClick={() => answer("changes_requested", comment())}
        >
          {t("board.workflowRequestChanges")}
        </button>
        {props.stop}
      </div>
    </>
  );
}

function DecisionBlock(props: Acting & { view: DecisionView }) {
  const [other, setOther] = createSignal("");
  const why = useChatText(
    props.api,

    props.glance.holder,
    (messages) => messages.find((m) => m.id === props.view.result_message_id),
    props.view.result_message_id,
    props.onError,
  );
  const answer = (text: string) =>
    props.act(() => props.api.answerDecision(props.glance.run_id, props.view.decision_id, text));
  const label = t("board.workflowOtherAnswer");
  return (
    <>
      <p class="workflow-question">{props.view.question}</p>
      {props.view.options.length > 0 && (
        <div class="answer-options">
          {props.view.options.map((option) => (
            <button disabled={props.busy} onClick={() => answer(option)}>
              {option}
            </button>
          ))}
        </div>
      )}
      <div class="task-answer">
        <textarea
          rows={2}
          spellcheck={false}
          value={other()}
          onInput={(e) => setOther(e.currentTarget.value)}
          placeholder={label}
          aria-label={label}
        />

        <button class="primary" disabled={props.busy || other().trim() === ""} onClick={() => answer(other().trim())}>
          {t("board.workflowAnswer")}
        </button>
      </div>
      {why() !== null && (
        <details class="workflow-why">
          <summary>{t("board.workflowWhy")}</summary>
          <p class="workflow-result">{why()}</p>
        </details>
      )}
      <div class="task-actions">{props.stop}</div>
    </>
  );
}

function RoundsBlock(props: Acting) {
  const [continuing, setContinuing] = createSignal(false);
  const [note, setNote] = createSignal("");
  const label = t("board.workflowContinueNote");
  return (
    <>
      <div class="task-actions">
        <button
          class="primary"
          disabled={props.busy}
          onClick={() => props.act(() => props.api.anotherRound(props.glance.run_id))}
        >
          {t("board.workflowAnotherRound")}
        </button>
        {!props.glance.mandatory_review && !continuing() && (
          <button disabled={props.busy} onClick={() => setContinuing(true)}>
            {t("board.workflowContinueAnyway")}
          </button>
        )}
        {props.stop}
      </div>
      {!props.glance.mandatory_review && continuing() && (
        <div class="task-answer">
          <textarea
            rows={2}
            spellcheck={false}
            autofocus
            value={note()}
            onInput={(e) => setNote(e.currentTarget.value)}
            placeholder={label}
            aria-label={label}
          />

          <button
            disabled={props.busy || note().trim() === ""}
            onClick={() => props.act(() => props.api.continueAnyway(props.glance.run_id, note().trim()))}
          >
            {t("board.workflowContinueAnyway")}
          </button>
        </div>
      )}
    </>
  );
}

function TryAgainBlock(props: Acting) {
  const [note, setNote] = createSignal("");
  const said = () => note().trim();
  const handle = props.glance.handle ?? "";
  const back = props.glance.send_back;
  const label = t(back ? "board.workflowSendBackNote" : "board.workflowTryAgainNote", { handle });
  return (
    <>
      <textarea
        rows={2}
        spellcheck={false}
        value={note()}
        onInput={(e) => setNote(e.currentTarget.value)}
        placeholder={label}
        aria-label={label}
      />

      <div class="task-actions">
        <button
          class="primary"
          disabled={props.busy}
          onClick={() => props.act(() => props.api.retryStep(props.glance.run_id, said() || null))}
        >
          {t("board.workflowTryAgain", { handle })}
        </button>
        {back && (
          <button
            disabled={props.busy || said() === ""}
            title={said() === "" ? t("board.workflowSendBackComment") : undefined}
            onClick={() => props.act(() => props.api.sendBack(props.glance.run_id, said()))}
          >
            {t("board.workflowSendBack", { step: back.step, handle: back.handle })}
          </button>
        )}
        {props.stop}
      </div>
    </>
  );
}

export function StopRun(props: { glance: RunGlance; onError: (e: unknown) => void }) {
  const api = useProjectApi();
  const { busy, act } = createAction(props.onError);
  return (
    <div class="task-actions">
      <button class="push" disabled={busy()} onClick={() => act(() => stopConfirmed(api, props.glance, t))}>
        {t("board.workflowStop")}
      </button>
    </div>
  );
}
