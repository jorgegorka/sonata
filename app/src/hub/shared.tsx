import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import type { BotView, Workflow, WorkItem, SessionView } from "../api";
import type { Feature, Filter, HubData, Roadmap, Specification, Review } from "./types";
import { useProjectApi } from "../projectContext";
import { errorMessage } from "../errors";
import { MessageLink } from "../components/MessageLink";
import { opensPrograms } from "../files";
import ReceiptDetails from "../components/ReceiptDetails";
import { Icon } from "../components/ui";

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
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  return mounted;
}
export function useRead<T>(key: string, revision: number, read: () => Promise<T>) {
  const [state, set] = useState<{ key: string; data?: T; error?: unknown }>({ key });
  const [attempt, retry] = useState(0);
  const fn = useRef(read);
  fn.current = read;
  useEffect(() => {
    let live = true;
    fn.current()
      .then((data) => {
        if (live) set({ key, data });
      })
      .catch((error) => {
        if (live) set({ key, error });
      });
    return () => {
      live = false;
    };
  }, [key, revision, attempt]);
  return { ...(state.key === key ? state : {}), retry: () => retry((n) => n + 1) };
}
export function Feedback({ error, retry }: { error?: unknown; retry: () => void }) {
  const { t } = useTranslation();
  return error ? (
    <div role="alert" className="error">
      {errorMessage(t, error)} <button onClick={retry}>{t("work.retry")}</button>
    </div>
  ) : (
    <p role="status">{t("overview.loading")}</p>
  );
}
export function DateTime({ date }: { date?: string | null }) {
  const { i18n } = useTranslation();
  return date ? (
    <time dateTime={date}>
      {new Date(date).toLocaleString(i18n.language, { dateStyle: "medium", timeStyle: "short" })}
    </time>
  ) : (
    <>—</>
  );
}
export function Status({ value }: { value: string }) {
  const { t } = useTranslation();
  return (
    <span className={"hub-status " + value}>
      {t(
        [
          `hub.${value}`,
          `receipt.status.${value}`,
          `orchestration.state.${value}`,
          `overview.taskStatus.${value}`,
          `planReview.${value}`,
        ],
        { defaultValue: value },
      )}
    </span>
  );
}
export function Search({ children, feature = true }: { children?: ReactNode; feature?: boolean }) {
  const { t } = useTranslation(),
    { filter, features, update } = useHub();
  return (
    <div className="hub-tools">
      <input
        type="search"
        aria-label={t("hub.search")}
        placeholder={t("hub.search")}
        value={filter.search ?? ""}
        onChange={(e) => update({ search: e.target.value })}
      />
      {feature && <Select field="feature" options={features.map((f) => [f.id, f.title])} />}
      {children}
    </div>
  );
}
export function Select({ field, options }: { field: keyof Filter; options: (string | [string, string])[] }) {
  const { t } = useTranslation(),
    { filter, update } = useHub();
  return (
    <select
      value={filter[field] ?? ""}
      aria-label={t("hub." + field)}
      onChange={(e) => update({ [field]: e.target.value })}
    >
      <option value="">{t("hub." + field)}</option>
      {options.map((o) =>
        typeof o === "string" ? (
          <option key={o} value={o}>
            {t(["hub." + o, "receipt.status." + o, "planReview." + o], { defaultValue: o })}
          </option>
        ) : (
          <option key={o[0]} value={o[0]}>
            {o[1]}
          </option>
        ),
      )}
    </select>
  );
}
export function Day() {
  const { t } = useTranslation(),
    { filter, update } = useHub();
  return (
    <input
      type="date"
      aria-label={t("hub.date")}
      value={filter.date ?? ""}
      onChange={(e) => update({ date: e.target.value })}
    />
  );
}
export function Views({ options }: { options: string[] }) {
  const { t } = useTranslation(),
    { filter, update } = useHub();
  return (
    <div className="hub-tabs">
      {options.map((view) => (
        <button
          key={view}
          aria-pressed={(filter.view || options[0]) === view}
          onClick={() =>
            update({
              view,
              status: options[0] === "list" ? filter.status : undefined,
              selected: options[0] === "list" ? filter.selected : undefined,
            })
          }
        >
          {t("hub." + view)}
        </button>
      ))}
    </div>
  );
}

export function Records({
  rows,
  detail,
  more,
  paged = false,
}: {
  rows: { id: string; title: ReactNode; meta: ReactNode }[];
  detail: ReactNode;
  more?: boolean;
  paged?: boolean;
}) {
  const { t } = useTranslation(),
    { filter, update } = useHub();
  const offset = filter.offset ?? 0;
  const visible = paged ? rows.slice(0, 25) : rows.slice(offset, offset + 25);
  const selected = filter.selected;
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    if (selected) panel.current?.scrollTo?.(0, 0);
  }, [selected]);
  return (
    <div className={"hub-records" + (selected ? " selected" : "")}>
      <div className="hub-index">
        {visible.length === 0 && <p className="muted">{t("hub.empty")}</p>}
        {visible.map((r) => (
          <button key={r.id} aria-pressed={selected === r.id} onClick={() => update({ selected: r.id, offset })}>
            <strong>{r.title}</strong>
            <span>{r.meta}</span>
          </button>
        ))}
        {(!!offset || (more ?? rows.length > 25)) && (
          <div className="hub-tools">
            <button disabled={!offset} aria-label={t("hub.previous")} onClick={() => update({ offset: offset - 25 })}>
              ←
            </button>
            {offset + 1}–{offset + visible.length}
            <button
              disabled={!(more ?? rows.length > offset + 25)}
              aria-label={t("hub.more")}
              onClick={() => update({ offset: offset + 25 })}
            >
              →
            </button>
          </div>
        )}
      </div>
      {selected && (
        <article className="hub-detail" ref={panel} key={selected}>
          <button
            className="hub-close"
            aria-label={t("board.close")}
            onClick={() => update({ selected: undefined, offset })}
          >
            <Icon name="close" />
          </button>
          {detail || <p>{t("hub.unknown")}</p>}
        </article>
      )}
    </div>
  );
}
export function Markdown({ text }: { text: string }) {
  return (
    <div className="markdown">
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={{ a: MessageLink, img: ({ alt }) => <span>{alt}</span> }}>
        {text}
      </ReactMarkdown>
    </div>
  );
}
export function Evidence({ id, receipt }: { id: string; receipt?: string }) {
  const api = useProjectApi(),
    { onError } = useHub(),
    { t } = useTranslation();
  const state = useRead(id, 0, () => api.hubMessage(id));
  if (state.data === undefined) return <Feedback {...state} />;
  const message = state.data;
  if (!message) return <p>{t("receipt.unavailable")}</p>;
  return (
    <div className="hub-evidence">
      <Markdown text={message.body} />
      {message.attachments.map((file, i) => (
        <button key={i} onClick={() => void api.openAttachment(id, i, opensPrograms(file.name)).catch(onError)}>
          <Icon name="attach" />
          {file.name}
        </button>
      ))}
      <ReceiptDetails
        messageId={id}
        receipts={message.receipts?.filter((r) => !receipt || r.id === receipt)}
        onError={onError}
      />
    </div>
  );
}
export function Result({ id, label }: { id?: string | null; label?: string }) {
  const { t } = useTranslation(),
    [open, set] = useState(false);
  return id ? (
    <details onToggle={(e) => set(e.currentTarget.open)}>
      <summary>{label ?? t("overview.viewResult")}</summary>
      {open && <Evidence id={id} />}
    </details>
  ) : null;
}
export function Trace({ run, except }: { run: string; except?: Page }) {
  const { t } = useTranslation(),
    hub = useHub();
  const { go, features, runs, plans, specs, reviews } = hub;
  const owner = features.find((f) => f.id === runOwner(hub, run));
  const spec = specs.find((s) => s.run === run && s.current) ?? specs.filter((s) => s.run === run).slice(-1)[0];
  const parent = runs.find((r) => r.id === run)?.parent;
  const related = plans.filter((p) => p.run === run);
  return (
    <div className="hub-tools trace">
      {owner && except !== "roadmap" && (
        <button onClick={() => go("roadmap", { selected: owner.id })}>{owner.title}</button>
      )}
      {spec && except !== "specs" && (
        <button onClick={() => go("specs", { selected: specId(spec) })}>{t("hub.specs")}</button>
      )}
      {except !== "plans" &&
        related.map((p) => (
          <button key={p.id} onClick={() => go("plans", { selected: p.id })}>
            {t("hub.plans")} · {p.title}
          </button>
        ))}
      {except !== "runs" && except !== "roadmap" && (
        <button onClick={() => go("runs", { selected: run })}>{t("hub.runs")}</button>
      )}
      {parent && <button onClick={() => go("runs", { selected: parent })}>{t("hub.parent")}</button>}
      {except !== "reviews" && reviews.some((r) => r.run === run) && (
        <button onClick={() => go("reviews", { run })}>{t("hub.reviews")}</button>
      )}
    </div>
  );
}
