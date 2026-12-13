import { createEffect, createMemo, createSignal, onSettled, type Accessor } from "solid-js";
import { ofOtherProject, type Lesson, type ProblemReport } from "../api";
import { useProjectApi } from "./context";
import { createRead, subscribe } from "./resources";

export type ProblemsOf = ReadonlyMap<string, ReadonlySet<string>>;

function feedback<T>(
  load: () => Promise<T[]>,
  event: "lessons_changed" | "problems_changed",
  fail: (error: unknown) => void,
  key: Accessor<string | null>,
) {
  const api = useProjectApi();
  const [rows, set] = createSignal<T[] | null>(null);
  const read = createRead(
    load,
    (list) => {
      if (Array.isArray(list)) set(list);
    },
    fail,
  );
  createEffect(key, (current) => {
    if (current !== null) void read.refresh();
    else read.cancel();
  });
  onSettled(() =>
    subscribe(
      api.onUiEvent,
      (e) => {
        if (!ofOtherProject(e, api.projectId) && e.type === event && key() !== null) void read.refresh();
      },
      fail,
    ),
  );
  function answered(list: T[]) {
    read.cancel();
    set(list);
  }
  return { rows, answered };
}
export function useLessons(fail: (error: unknown) => void) {
  const { rows, answered } = feedback<Lesson>(useProjectApi().lessons, "lessons_changed", fail, () => "");
  return { lessons: rows, answered };
}
export function useProblems(deliveries: Accessor<string[] | null>, fail: (error: unknown) => void) {
  const key = createMemo(() => deliveries()?.join("\n") ?? null);
  const { rows, answered } = feedback<ProblemReport>(useProjectApi().problems, "problems_changed", fail, key);
  const of = createMemo(
    () =>
      new Map(
        (deliveries() ?? []).map((id) => [
          id,
          new Set((rows() ?? []).filter((p) => p.work_items.includes(id)).map((p) => p.id)),
        ]),
      ),
  );
  return { problems: rows, of, answered };
}
