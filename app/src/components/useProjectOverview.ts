import { useCallback, useEffect, useRef, useState } from "react";
import { ofOtherProject, type ProjectOverview, type UiEvent } from "../api";
import { useProjectApi } from "../projectContext";

/** The events that change what the Overview shows: a delivery's card also lists the lessons its reviews suggested. Chat
 * activity does not: the Overview shows no chat, only a delivery's open question (`asksOrAnswers`). */
const CHANGES = ["work_items_changed", "workflow_run_changed", "orchestration_changed", "lessons_changed"];
/** A step that moves sends several of these at once; one read after the first is enough. */
const SETTLE_MS = 300;

/** A bot's question opens and closes in its chat, which sends no task or run event. So an update of a chat of a delivery,
 * or of the part it runs, is read too, but only while the chat has a question open or the card shows one that may be
 * answered now: the rest of the chat changes nothing here. */
function asksOrAnswers(event: UiEvent, shown: ProjectOverview | null): boolean {
  if (event.type !== "session_updated") return false;
  const { id, waiting_question_id: asked } = event.session;
  return !!shown?.deliveries.some(d => {
    const part = d.parts?.running;
    const chats = [...d.task.session_ids, ...part?.task.session_ids ?? []];
    const question = d.now.kind === "question" || part?.now.kind === "question"
      || (d.now.kind === "part_needs_you" && d.now.part.now.kind === "question");
    return chats.includes(id) && (asked !== null || question);
  });
}

/** The project's Overview, read again when its tasks, runs, parts or lessons change, or a delivery's bot asks or is
 * answered. */
export function useProjectOverview() {
  const api = useProjectApi();
  const [state, setState] = useState<{ api: typeof api; data: ProjectOverview | null; error: unknown }>({ api, data: null, error: null });
  const refresh = useRef(() => {});
  const reload = useCallback(() => refresh.current(), []);
  useEffect(() => {
    let disposed = false, running = false, again = false;
    let shown: ProjectOverview | null = null;
    let unlisten: (() => void) | undefined;
    let settle: ReturnType<typeof setTimeout> | undefined;
    const read = async () => {
      if (running) { again = true; return; }
      running = true;
      do {
        again = false;
        try {
          const data = await api.projectOverview();
          if (!data || !Array.isArray(data.deliveries)) throw new Error("Invalid project overview response");
          if (!disposed) { shown = data; setState({ api, data, error: null }); }
        } catch (error) { if (!disposed) setState(s => ({ ...s, error })); }
      } while (again && !disposed);
      running = false;
    };
    const request = () => { void read(); };
    // One timer for the whole burst: later events join it instead of pushing it back.
    const soon = () => { settle ??= setTimeout(() => { settle = undefined; request(); }, SETTLE_MS); };
    refresh.current = request;
    setState({ api, data: null, error: null });
    request();
    api.onUiEvent(event => {
      if (!ofOtherProject(event, api.projectId) && (CHANGES.includes(event.type) || asksOrAnswers(event, shown))) soon();
    }).then(stop => { if (disposed) stop(); else unlisten = stop; }).catch(error => { if (!disposed) setState(s => ({ ...s, error })); });
    return () => { disposed = true; unlisten?.(); clearTimeout(settle); };
  }, [api]);
  return { ...(state.api === api ? state : { data: null, error: null }), reload };
}
