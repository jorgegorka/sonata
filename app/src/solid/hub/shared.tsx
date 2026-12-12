import { createContext, useContext, createEffect, onCleanup, type Accessor } from "solid-js";
import { createRead } from "../resources";
import type { JSX } from "@solidjs/web";
import { createSignal } from "solid-js";
import i18n, { t } from "../i18n";
import { Markdown as RichText } from "../Markdown";

import type { BotView, Workflow, WorkItem, SessionView } from "../../api";
import type { Feature, Filter, HubData, Roadmap, Specification, Review } from "../../hub/types";
import { useProjectApi } from "../context";
import { errorMessage } from "../../errors";

import { opensPrograms } from "../../files";
import ReceiptDetails from "../ReceiptDetails";
import { Icon } from "../ui";

export const pages = ["dashboard", "roadmap", "specs", "plans", "runs", "reviews", "lessons", "definitions"] as const;
export type Page = (typeof pages)[number];
export interface Hub extends HubData, Roadmap {
  bots: BotView[];
  sessions: SessionView[];
  workflows: Workflow[];
  filter: Filter;
  revision: number;
  go: (page: Page, query?: Filter) => void;
  update: (filter: Filter) => void;
  reload: () => void;
  start: (workflow?: string, feature?: Feature, files?: string[]) => void;
  onError: (e: unknown) => void;
  onOpenTask: (item: WorkItem) => void;
}
export const HubContext = createContext<Hub | null>(null);
export const useHub = () => useContext(HubContext)!;
export const specId = (s: Specification) => s.message + "/" + s.index;
export const reviewId = (r: Review) =>
  r.plan ? r.plan + "/" + r.round : r.run + "/" + r.step + "/" + (r.message ?? r.date);
export const featureOf = (hub: Hub, delivery?: string | null) => hub.deliveries.find((d) => d.id === delivery)?.feature;
export const runOwner = (hub: Hub, id: string) => featureOf(hub, hub.runs.find((r) => r.id === id)?.delivery);
export const matches = (search: string | undefined, ...fields: (string | null | undefined)[]) =>
  !search || fields.some((text) => text?.toLocaleLowerCase().includes(search.trim().toLocaleLowerCase()));
export const byDate = (a: { date: string }, b: { date: string }) => b.date.localeCompare(a.date);
export const localDay = (iso: string) => {
  const d = new Date(iso);
  return [d.getFullYear(), String(d.getMonth() + 1).padStart(2, "0"), String(d.getDate()).padStart(2, "0")].join("-");
};
export const requirements = (specs: Specification[]) =>
  specs.flatMap((spec) => (spec.requirements ?? []).map((row) => ({ spec, row })));

// Ignore confirmations and follow-up writes once their project or detail view closes.
export function useMounted() {
  const mounted = { current: true };
  onCleanup(() => {
    mounted.current = false;
  });
  return mounted;
}
export function useRead<T>(key: Accessor<string>, revision: Accessor<number>, read: () => Promise<T>) {
  const [state, set] = createSignal<{ key: string; data?: T; error?: unknown }>({ key: "" });
  const { refresh } = createRead(
    read,
    (data) => set({ key: key(), data }),
    (error) => set({ key: key(), error }),
  );
  createEffect(
    () => [key(), revision()],
    () => {
      void refresh();
    },
  );
  return {
    get data() {
      return state().key === key() ? state().data : undefined;
    },
    get error() {
      return state().key === key() ? state().error : undefined;
    },
    retry: refresh,
  };
}
export function Feedback(props: { error?: unknown; retry: () => void }) {
  return <>{content()}</>;
  function content() {
    return props.error ? (
      <div role="alert" class="error">
        {errorMessage(t, props.error)} <button onClick={props.retry}>{t("work.retry")}</button>
      </div>
    ) : (
      <p role="status">{t("overview.loading")}</p>
    );
  }
}
export function DateTime(props: { date?: string | null }) {
  return <>{content()}</>;
  function content() {
    return props.date ? (
      <time datetime={props.date}>
        {new Date(props.date).toLocaleString(i18n.language, { dateStyle: "medium", timeStyle: "short" })}
      </time>
    ) : (
      <>—</>
    );
  }
}
export function Status(props: { value: string }) {
  return (
    <span class={"hub-status " + props.value}>
      {t(
        [
          `hub.${props.value}`,
          `receipt.status.${props.value}`,
          `orchestration.state.${props.value}`,
          `overview.taskStatus.${props.value}`,
          `planReview.${props.value}`,
        ],

        { defaultValue: props.value },
      )}
    </span>
  );
}
export function Search(props: { children?: JSX.Element; feature?: boolean }) {
  const _hub = useHub();
  return (
    <div class="hub-tools">
      <input
        type="search"
        aria-label={t("hub.search")}
        placeholder={t("hub.search")}
        value={_hub.filter.search ?? ""}
        onInput={(e) => _hub.update({ search: e.currentTarget.value })}
      />

      {(props.feature ?? true) && <Select field="feature" options={_hub.features.map((f) => [f.id, f.title])} />}
      {props.children}
    </div>
  );
}
export function Select(props: { field: keyof Filter; options: (string | [string, string])[] }) {
  const _hub2 = useHub();
  return (
    <select
      value={_hub2.filter[props.field] ?? ""}
      aria-label={t("hub." + props.field)}
      onChange={(e) => _hub2.update({ [props.field]: e.currentTarget.value })}
    >
      <option value="">{t("hub." + props.field)}</option>
      {props.options.map((o) =>
        typeof o === "string" ? (
          <option value={o}>{t(["hub." + o, "receipt.status." + o, "planReview." + o], { defaultValue: o })}</option>
        ) : (
          <option value={o[0]}>{o[1]}</option>
        ),
      )}
    </select>
  );
}
export function Day() {
  const _hub3 = useHub();
  return (
    <input
      type="date"
      aria-label={t("hub.date")}
      value={_hub3.filter.date ?? ""}
      onInput={(e) => _hub3.update({ date: e.currentTarget.value })}
    />
  );
}
export function Views(props: { options: string[] }) {
  const _hub4 = useHub();
  return (
    <div class="hub-tabs">
      {props.options.map((view) => (
        <button
          aria-pressed={(_hub4.filter.view || props.options[0]) === view ? "true" : "false"}
          onClick={() =>
            _hub4.update({
              view,
              status: props.options[0] === "list" ? _hub4.filter.status : undefined,
              selected: props.options[0] === "list" ? _hub4.filter.selected : undefined,
            })
          }
        >
          {t("hub." + view)}
        </button>
      ))}
    </div>
  );
}

export function Records(props: {
  rows: { id: string; title: JSX.Element; meta: JSX.Element }[];
  detail: JSX.Element;
  more?: boolean;
  paged?: boolean;
}) {
  const _hub5 = useHub();
  let panel: HTMLElement | undefined;
  createEffect(
    () => _hub5.filter.selected,
    (id) => {
      if (id) panel?.scrollTo?.(0, 0);
    },
  );
  return <>{content()}</>;
  function content() {
    const offset = _hub5.filter.offset ?? 0;
    const visible = (props.paged ?? false) ? props.rows.slice(0, 25) : props.rows.slice(offset, offset + 25);
    const selected = _hub5.filter.selected;
    return (
      <div class={"hub-records" + (selected ? " selected" : "")}>
        <div class="hub-index">
          {visible.length === 0 && <p class="muted">{t("hub.empty")}</p>}
          {visible.map((r) => (
            <button
              aria-pressed={selected === r.id ? "true" : "false"}
              onClick={() => _hub5.update({ selected: r.id, offset })}
            >
              <strong>{r.title}</strong>
              <span>{r.meta}</span>
            </button>
          ))}
          {(!!offset || (props.more ?? props.rows.length > 25)) && (
            <div class="hub-tools">
              <button
                disabled={!offset}
                aria-label={t("hub.previous")}
                onClick={() => _hub5.update({ offset: offset - 25 })}
              >
                ←
              </button>
              {offset + 1}–{offset + visible.length}
              <button
                disabled={!(props.more ?? props.rows.length > offset + 25)}
                aria-label={t("hub.more")}
                onClick={() => _hub5.update({ offset: offset + 25 })}
              >
                →
              </button>
            </div>
          )}
        </div>
        {selected && (
          <article class="hub-detail" ref={panel}>
            <button
              class="hub-close"
              aria-label={t("board.close")}
              onClick={() => _hub5.update({ selected: undefined, offset })}
            >
              <Icon name="close" />
            </button>
            {props.detail || <p>{t("hub.unknown")}</p>}
          </article>
        )}
      </div>
    );
  }
}
export function Markdown(props: { text: string }) {
  return (
    <div class="markdown">
      <RichText surface="hub" text={props.text} />
    </div>
  );
}
export function Evidence(props: { id: string; receipt?: string }) {
  const api = useProjectApi(),
    _hub6 = useHub();

  const state = useRead(
    () => props.id,
    () => 0,
    () => api.hubMessage(props.id),
  );
  return <>{content()}</>;
  function content() {
    if (state.data === undefined) return <Feedback {...state} />;
    const message = state.data;
    if (!message) return <p>{t("receipt.unavailable")}</p>;
    return (
      <div class="hub-evidence">
        <Markdown text={message.body} />
        {message.attachments.map((file, i) => (
          <button onClick={() => void api.openAttachment(props.id, i, opensPrograms(file.name)).catch(_hub6.onError)}>
            <Icon name="attach" />
            {file.name}
          </button>
        ))}
        <ReceiptDetails
          messageId={props.id}
          receipts={message.receipts?.filter((r) => !props.receipt || r.id === props.receipt)}
          onError={_hub6.onError}
        />
      </div>
    );
  }
}
export function Result(props: { id?: string | null; label?: string }) {
  const [open, set] = createSignal(false);
  return props.id ? (
    <details onToggle={(e) => set(e.currentTarget.open)}>
      <summary>{props.label ?? t("overview.viewResult")}</summary>
      {open() && <Evidence id={props.id} />}
    </details>
  ) : null;
}
export function Trace(props: { run: string; except?: Page }) {
  const hub = useHub();
  return <>{content()}</>;
  function content() {
    const { go, features, runs, plans, specs, reviews } = hub;
    const owner = features.find((f) => f.id === runOwner(hub, props.run));
    const spec =
      specs.find((s) => s.run === props.run && s.current) ?? specs.filter((s) => s.run === props.run).slice(-1)[0];
    const parent = runs.find((r) => r.id === props.run)?.parent;
    const related = plans.filter((p) => p.run === props.run);
    return (
      <div class="hub-tools trace">
        {owner && props.except !== "roadmap" && (
          <button onClick={() => go("roadmap", { selected: owner.id })}>{owner.title}</button>
        )}
        {spec && props.except !== "specs" && (
          <button onClick={() => go("specs", { selected: specId(spec) })}>{t("hub.specs")}</button>
        )}
        {props.except !== "plans" &&
          related.map((p) => (
            <button onClick={() => go("plans", { selected: p.id })}>
              {t("hub.plans")} · {p.title}
            </button>
          ))}
        {props.except !== "runs" && props.except !== "roadmap" && (
          <button onClick={() => go("runs", { selected: props.run })}>{t("hub.runs")}</button>
        )}
        {parent && <button onClick={() => go("runs", { selected: parent })}>{t("hub.parent")}</button>}
        {props.except !== "reviews" && reviews.some((r) => r.run === props.run) && (
          <button onClick={() => go("reviews", { run: props.run })}>{t("hub.reviews")}</button>
        )}
      </div>
    );
  }
}
