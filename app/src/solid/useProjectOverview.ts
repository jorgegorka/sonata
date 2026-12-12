import { onSettled, createSignal } from "solid-js";
import { createRead, subscribe } from "./resources";
import { ofOtherProject, type ProjectOverview, type UiEvent } from "../api";
import { useProjectApi } from "./context";

/** The events that change what the Overview shows: a delivery's card also lists the lessons its reviews suggested. Chat
 * activity does not, but for a bot's question that opens or closes (`asksOrAnswers`) and a turn that is cut off
 * (`cutOff`). */
const CHANGES = ["work_items_changed", "workflow_run_changed", "orchestration_changed", "lessons_changed"];
/** A step that moves sends several of these at once; one read after the first is enough. */
const SETTLE_MS = 300;

/** The chats where the PM may have just answered: those of the tasks in Needs you, and of a delivery, or the part it
 * runs, whose card shows a bot's question. */
function answerable(shown: ProjectOverview): Set<string> {
  const chats = shown.needs_you.flatMap((w) => w.session_ids);
  for (const d of shown.deliveries) {
    const part = d.parts?.running;
    const question =
      d.now.kind === "question" ||
      part?.now.kind === "question" ||
      (d.now.kind === "part_needs_you" && d.now.part.now.kind === "question");
    if (question) chats.push(...d.task.session_ids, ...(part?.task.session_ids ?? []));
  }
  return new Set(chats);
}

/** A bot's question opens and closes in its chat, which sends no task or run event, though it puts the chat's task in
 * Needs you or takes it out, whatever the task. So a chat's update is read when the question open in it differs from
 * the one open when the chat was last heard from (`heard`; none for a chat not heard from yet). It is read too while no
 * question is open in it but the Overview shows its task in Needs you, or its delivery's question, which the PM may
 * have just answered. The rest of the chat, such as bots that talk to each other, changes nothing here. */
function asksOrAnswers(event: UiEvent, heard: Map<string, string | null>, shown: ProjectOverview | null): boolean {
  if (event.type !== "session_updated") return false;
  const { id, waiting_question_id: asked } = event.session;
  const before = heard.get(id) ?? null;
  heard.set(id, asked);
  return asked !== before || (asked === null && !!shown && answerable(shown).has(id));
}

/** A turn that is cut off makes its task need the PM, and only its message tells of it. Sending it again, or anything
 * else, updates its chat, which `asksOrAnswers` reads while the task is in Needs you. */
function cutOff(event: UiEvent): boolean {
  return event.type === "message_updated" && event.message.status === "interrupted";
}

/** The project's Overview, read again when its tasks, runs, parts or lessons change, a bot asks or is answered, or a
 * bot's turn is cut off. */
export function useProjectOverview() {
  const api = useProjectApi();
  const [data, setData] = createSignal<ProjectOverview | null>(null);
  const [error, setError] = createSignal<unknown>(null);
  const { refresh: reload } = createRead(
    api.projectOverview,
    (value) => {
      if (!value || !Array.isArray(value.deliveries)) throw Error("Invalid project overview response");
      setData((previous) =>
        previous &&
        Object.keys({ ...previous, ...value }).every(
          (k) => previous[k as keyof ProjectOverview] === value[k as keyof ProjectOverview],
        )
          ? previous
          : { ...value },
      );
      setError(null);
    },
    setError,
  );
  onSettled(() => {
    const heard = new Map<string, string | null>();
    let settle: ReturnType<typeof setTimeout> | undefined;
    void reload();
    const stop = subscribe(
      api.onUiEvent,
      (event) => {
        if (ofOtherProject(event, api.projectId)) return;
        if (CHANGES.includes(event.type) || asksOrAnswers(event, heard, data()) || cutOff(event))
          settle ??= setTimeout(() => {
            settle = undefined;
            void reload();
          }, SETTLE_MS);
      },
      setError,
    );
    return () => {
      clearTimeout(settle);
      stop();
    };
  });
  return { data, error, reload };
}
