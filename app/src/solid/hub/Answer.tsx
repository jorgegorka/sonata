import { createSignal, Show } from "solid-js";
import { t } from "../i18n";
import { answerBody } from "../../answer";
import type { SessionView } from "../../api";
import { useProjectApi } from "../context";
import { createAction } from "../actions";
import { Feedback, useHub, useMounted, useRead } from "./shared";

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
