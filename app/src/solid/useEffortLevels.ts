import { createEffect, createSignal, createMemo, type Accessor } from "solid-js";
import type { Provider } from "../api";
import { EFFORT_LEVELS } from "../botForm";
import { useProjectApi } from "./context";

/** How long the model text stays the same before its levels are read. */
export const EFFORT_SETTLE_MS = 350;

/** The effort levels a bot of `provider` with `model` can have, lowest first, as the engine reads them from the tool's
 * own list of models: read again when the tool or the model text changes, once the text settles. The tool's fixed
 * levels (`EFFORT_LEVELS`) until the engine answers, and when it can't. A tool with no effort setting has none, and
 * is not asked. */
export function useEffortLevels(tool: Accessor<Provider>, model: Accessor<string>) {
  const api = useProjectApi();
  const provider = createMemo(tool);
  const name = createMemo(() => model().trim());
  const [read, setRead] = createSignal<{ provider: Provider; levels: string[] } | null>(null);
  createEffect(
    () => ({ provider: provider(), wanted: name() }),
    ({ provider, wanted }) => {
      const fixed = EFFORT_LEVELS[provider] ?? [];
      if (fixed.length === 0) return;
      let live = true;
      const timer = setTimeout(() => {
        api.effortLevels(provider, wanted || null).then(
          (levels) => {
            if (live) setRead({ provider, levels: Array.isArray(levels) ? levels : fixed });
          },
          () => {
            if (live) setRead({ provider, levels: fixed });
          },
        );
      }, EFFORT_SETTLE_MS);
      return () => {
        live = false;
        clearTimeout(timer);
      };
    },
  );
  return () => (read()?.provider === tool() ? read()!.levels : (EFFORT_LEVELS[tool()] ?? []));
}
