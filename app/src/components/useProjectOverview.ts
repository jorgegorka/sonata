import { useCallback, useEffect, useRef, useState } from "react";
import { ofOtherProject, type ProjectOverview } from "../api";
import { useProjectApi } from "../projectContext";

/** The events that change what the Overview shows. Chat activity does not: the Overview shows no chat. */
const CHANGES = ["work_items_changed", "workflow_run_changed", "orchestration_changed"];
/** A step that moves sends several of these at once; one read after the first is enough. */
const SETTLE_MS = 300;

/** The project's Overview, read again when its tasks, runs or parts change. */
export function useProjectOverview() {
  const api = useProjectApi();
  const [state, setState] = useState<{ api: typeof api; data: ProjectOverview | null; error: unknown }>({ api, data: null, error: null });
  const refresh = useRef(() => {});
  const reload = useCallback(() => refresh.current(), []);
  useEffect(() => {
    let disposed = false, running = false, again = false;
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
          if (!disposed) setState({ api, data, error: null });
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
      if (!ofOtherProject(event, api.projectId) && CHANGES.includes(event.type)) soon();
    }).then(stop => { if (disposed) stop(); else unlisten = stop; }).catch(error => { if (!disposed) setState(s => ({ ...s, error })); });
    return () => { disposed = true; unlisten?.(); clearTimeout(settle); };
  }, [api]);
  return { ...(state.api === api ? state : { data: null, error: null }), reload };
}
