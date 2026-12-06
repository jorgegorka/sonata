import { useCallback, useEffect, useRef, useState } from "react";
import { ofOtherProject, type Lesson } from "../api";
import { useProjectApi } from "../projectContext";

/** The project's lessons in the Lessons list's order, read again whenever its lessons change (`lessons_changed`): a bot
 * suggested one, or the user decided on one. `lessons` is null until the first read. `answered` shows the list a change
 * answered with at once; a read that started before it can no longer replace it. */
export function useLessons(onError: (e: unknown) => void) {
  const api = useProjectApi();
  const [state, setState] = useState<{ api: typeof api; lessons: Lesson[] | null }>({ api, lessons: null });
  const errorRef = useRef(onError); errorRef.current = onError;
  /** Counts the reads and answers, so that only the newest one shows. */
  const latest = useRef(0);
  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    const read = () => {
      const at = ++latest.current;
      api.lessons().then(list => {
        if (live && at === latest.current && Array.isArray(list)) setState({ api, lessons: list });
      }).catch((e: unknown) => { if (live) errorRef.current(e); });
    };
    setState({ api, lessons: null });
    read();
    api.onUiEvent(event => { if (event.type === "lessons_changed" && !ofOtherProject(event, api.projectId)) read(); })
      .then(unlisten => { if (live) stop = unlisten; else unlisten(); })
      .catch((e: unknown) => { if (live) errorRef.current(e); });
    return () => { live = false; stop?.(); };
  }, [api]);
  const answered = useCallback((list: Lesson[]) => {
    latest.current++;
    setState({ api, lessons: list });
  }, [api]);
  return { lessons: state.api === api ? state.lessons : null, answered };
}
