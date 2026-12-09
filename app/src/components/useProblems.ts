import { useCallback, useEffect, useRef, useState } from "react";
import { ofOtherProject, type ProblemReport } from "../api";
import { useProjectApi } from "../projectContext";

/** The open reports each delivery has, its own task's and its parts', by the delivery's task id. */
export type ProblemsOf = ReadonlyMap<string, ReadonlySet<string>>;
const NONE: ProblemsOf = new Map();

/** The project's open problem reports, the last reported first, and which of them each delivery of `deliveries` (their
 * task ids) has. Read once the deliveries are known (`deliveries` is null until then), again whenever the project's
 * reports change (`problems_changed`): a bot reported one, or the user dismissed one; and when the deliveries change.
 * `problems` is null until the first read. `answered` shows the list a dismissal answered with at once; a read that
 * started before it can no longer replace it. */
export function useProblems(deliveries: string[] | null, onError: (e: unknown) => void) {
  const api = useProjectApi();
  const [state, setState] = useState<{ api: typeof api; problems: ProblemReport[] | null; of: ProblemsOf }>(
    { api, problems: null, of: NONE });
  const errorRef = useRef(onError); errorRef.current = onError;
  /** Counts the reads and answers, so that only the newest one shows. */
  const latest = useRef(0);
  const read = useRef(() => {});
  const key = deliveries?.join("\n") ?? null;
  useEffect(() => {
    let live = true;
    const roots = key ? key.split("\n") : [];
    read.current = () => {
      if (key === null) return;
      const at = ++latest.current;
      api.problems().then(async list => {
        if (!Array.isArray(list)) return;
        // With no open report, no delivery has one: each delivery's own are read only when there are some.
        const own = list.length > 0 ? await Promise.all(roots.map(id => api.problems(id))) : [];
        const of = new Map(roots.map((id, i) => [id, new Set((own[i] ?? []).map(p => p.id))]));
        if (live && at === latest.current) setState({ api, problems: list, of });
      }).catch((e: unknown) => { if (live) errorRef.current(e); });
    };
    read.current();
    return () => { live = false; };
  }, [api, key]);
  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    setState({ api, problems: null, of: NONE });
    api.onUiEvent(event => { if (event.type === "problems_changed" && !ofOtherProject(event, api.projectId)) read.current(); })
      .then(unlisten => { if (live) stop = unlisten; else unlisten(); })
      .catch((e: unknown) => { if (live) errorRef.current(e); });
    return () => { live = false; stop?.(); };
  }, [api]);
  const answered = useCallback((list: ProblemReport[]) => {
    latest.current++;
    setState(s => ({ api, problems: list, of: s.api === api ? s.of : NONE }));
  }, [api]);
  const shown = state.api === api ? state : { problems: null, of: NONE };
  return { problems: shown.problems, of: shown.of, answered };
}
