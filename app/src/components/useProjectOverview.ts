import { useCallback, useEffect, useRef, useState } from "react";
import { ofOtherProject, type ProjectOverview } from "../api";
import { useProjectApi } from "../projectContext";

const STRUCTURAL = ["work_items_changed", "orchestration_changed", "workflow_run_changed", "session_removed"];
const ACTIVITY = ["session_status", "session_updated", "message_added", "message_updated"];
const ACTIVITY_SETTLE_MS = 1_500;

export function useProjectOverview() {
  const api = useProjectApi();
  const [state, setState] = useState<{ api: typeof api; data: ProjectOverview | null; error: unknown; refreshing: boolean }>({ api, data: null, error: null, refreshing: true });
  const refresh = useRef(() => {});
  const reload = useCallback(() => refresh.current(), []);
  useEffect(() => {
    let disposed = false, running = false, again = false;
    let unlisten: (() => void) | undefined;
    const read = async () => {
      if (running) { again = true; return; }
      running = true;
      setState(s => ({ ...s, refreshing: true }));
      do {
        again = false;
        try {
          const data = await api.projectOverview();
          if (!data || !Array.isArray(data.deliveries)) throw new Error("Invalid project overview response");
          if (!disposed) setState({ api, data, error: null, refreshing: false });
        } catch (error) { if (!disposed) setState(s => ({ ...s, error, refreshing: false })); }
      } while (again && !disposed);
      running = false;
    };
    const request = () => { void read(); };
    // Conversation activity arrives in bursts while bots work; one refresh after it settles is enough.
    let settle: ReturnType<typeof setTimeout> | undefined;
    const later = () => { clearTimeout(settle); settle = setTimeout(request, ACTIVITY_SETTLE_MS); };
    refresh.current = request;
    setState({ api, data: null, error: null, refreshing: true });
    request();
    api.onUiEvent(event => {
      if (ofOtherProject(event, api.projectId)) return;
      if (STRUCTURAL.includes(event.type)) request();
      else if (ACTIVITY.includes(event.type)) later();
    }).then(stop => { if (disposed) stop(); else unlisten = stop; }).catch(error => { if (!disposed) setState(s => ({ ...s, error })); });
    // Approval files and Git state can change without an engine event.
    const tick = () => { if (document.visibilityState !== "hidden") request(); };
    const timer = setInterval(tick, 15_000);
    window.addEventListener("focus", tick);
    return () => { disposed = true; unlisten?.(); clearInterval(timer); clearTimeout(settle); window.removeEventListener("focus", tick); };
  }, [api]);
  return { ...(state.api === api ? state : { data: null, error: null, refreshing: true }), reload };
}
