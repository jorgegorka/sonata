import { useTranslation } from "react-i18next";
import { useProjectApi } from "../projectContext";
import WorkflowPause from "../components/WorkflowPause";
import { opensPrograms } from "../files";
import type { Specification, Requirement } from "./types";
import {
  byDate,
  DateTime,
  Feedback,
  Markdown,
  matches,
  Records,
  requirements,
  Result,
  runOwner,
  Search,
  Select,
  specId,
  Status,
  Trace,
  useHub,
  useRead,
  Views,
} from "./shared";

// Bound the work for large files. Equal lines outside the changed block are omitted.
export function difference(before: string, after: string) {
  const a = before.split("\n"),
    b = after.split("\n");
  let i = 0,
    j = 0;
  const lines: string[] = [];
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      i++;
      j++;
      continue;
    }
    const ahead = a.slice(i, i + 32).indexOf(b[j]);
    const back = b.slice(j, j + 32).indexOf(a[i]);
    if (i === a.length || (back >= 0 && (ahead < 0 || back < ahead))) lines.push("+ " + b[j++]);
    else lines.push("− " + a[i++]);
  }
  return lines;
}
function Diff({ previous, text }: { previous: Specification; text: string }) {
  const { t } = useTranslation(),
    api = useProjectApi();
  const state = useRead(specId(previous), 0, () => api.specificationText(previous));
  if (state.data === undefined) return <Feedback {...state} />;
  if (state.data === null) return <p>{t("receipt.unavailable")}</p>;
  const lines = difference(state.data, text);
  return (
    <details>
      <summary>
        {t("hub.changes")} · {lines.length}
      </summary>
      <pre>
        {lines.map((l, i) => (
          <div className={l[0] === "+" ? "added" : "removed"} key={i}>
            {l}
          </div>
        ))}
      </pre>
    </details>
  );
}
function Approval({ spec }: { spec: Specification }) {
  const { revision, onError } = useHub(),
    api = useProjectApi();
  const state = useRead(spec.run, revision, () => api.runDetail(spec.run));
  if (!state.data) return <Feedback {...state} />;
  const glance = state.data.glance;
  return glance.approval?.approval_id === spec.approval ? <WorkflowPause glance={glance} onError={onError} /> : null;
}
function RequirementDetail({ row, spec }: { row: Requirement; spec: Specification }) {
  const { t } = useTranslation(),
    { go } = useHub();
  return (
    <div className="hub-section">
      <h2>
        {row.key} · {row.label}
      </h2>
      <code>{spec.hash}</code>
      <button onClick={() => go("specs", { selected: specId(spec) })}>{spec.name}</button>
      <Stages row={row} />
      {row.parts.map((p) => (
        <div key={p.plan + p.key}>
          <button onClick={() => go("plans", { selected: p.plan })}>
            {p.key} · {p.title}
          </button>
          <Result id={p.result} />
        </div>
      ))}
      <Result id={row.implementation} label={t("hub.implemented")} />
      {row.qa ? (
        <Result id={row.qa} label={t("hub.verification")} />
      ) : (
        <p>
          {t("hub.verification")} · {t("hub.unknown")}
        </p>
      )}
      <Trace run={spec.run} except="specs" />
    </div>
  );
}
function Stages({ row }: { row: Requirement }) {
  const { t } = useTranslation();
  return (
    <span className="hub-progress">
      {(["planned", "implemented", "verified"] as const).map((k) => (
        <span key={k}>
          {row[k] ? "✓" : "—"} {t("hub." + k)}
        </span>
      ))}
    </span>
  );
}
function Document({ spec: s }: { spec: Specification }) {
  const { t } = useTranslation(),
    api = useProjectApi(),
    h = useHub();
  const versions = h.specs
    .filter((v) => v.run === s.run && (v.name === s.name || (!!s.step && s.step === v.step && v.index === s.index)))
    .sort(byDate);
  const previous = versions.slice(versions.indexOf(s) + 1).find((v) => v.hash !== s.hash);
  const owner = h.features.find((f) => f.id === runOwner(h, s.run) && !f.archived_at);
  const state = useRead(specId(s), 0, async () => {
    const [text, message] = await Promise.all([api.specificationText(s), api.hubMessage(s.message)]);
    const file = message?.attachments[s.index];
    return { text, file: file && file.sha256 === s.hash ? file : null };
  });
  const file = state.data?.file;
  return (
    <>
      <h2>{s.name}</h2>
      {state.data?.text?.includes("[inferred]") && <section>
        <strong>{t("board.inferredRequirements")}</strong>
        <ul>{state.data.text.split("\n").filter(line => /^- \*\*R\w+:\*\*\s*\[inferred\]/.test(line)).map(line =>
          <li key={line}>{line.replace(/^- \*\*(\w+):\*\*\s*\[inferred\]/, "$1 —")}</li>)}</ul>
      </section>}
      <Status value={s.status} /> · <DateTime date={s.date} />
      <p>
        <code>{s.hash ?? t("hub.unknown")}</code>
      </p>
      <Trace run={s.run} except="specs" />
      {file && (
        <div className="hub-tools">
          <button
            onClick={() => void api.openAttachment(s.message, s.index, opensPrograms(file.name)).catch(h.onError)}
          >
            {t("message.open")}
          </button>
          {state.data?.text != null && (
            <button onClick={() => h.start(undefined, owner, [file.path])}>{t("hub.start")}</button>
          )}
        </div>
      )}
      <details>
        <summary>
          {t("hub.versions")} · {versions.length}
        </summary>
        {versions.map((v) => (
          <div key={specId(v)} className="hub-line">
            <button onClick={() => h.update({ selected: specId(v) })}>
              <DateTime date={v.decided ?? v.date} /> · <Status value={v.status} /> · {v.hash?.slice(0, 10)}
            </button>
            <p>
              {v.by} {v.comment}
            </p>
          </div>
        ))}
      </details>
      {s.current && s.status === "waiting" && <Approval spec={s} />}
      {state.data === undefined ? (
        <Feedback {...state} />
      ) : state.data.text === null ? (
        <p>{t("receipt.unavailable")}</p>
      ) : (
        <>
          {previous && <Diff previous={previous} text={state.data.text} />}
          <Markdown text={state.data.text} />
        </>
      )}
      {s.requirements?.map((r) => (
        <button key={r.key} onClick={() => h.go("specs", { view: "requirements", selected: specId(s) + r.key })}>
          {r.key}
          <Stages row={r} />
        </button>
      ))}
      {h.reviews
        .filter((r) => r.run === s.run && r.stage === "review_spec")
        .map((r) => (
          <Result
            key={r.message ?? r.date}
            id={r.message}
            label={r.title + " · " + t(["receipt.status." + r.status, "hub." + r.status])}
          />
        ))}
    </>
  );
}
export default function Specifications() {
  const { t } = useTranslation(),
    h = useHub(),
    q = h.filter;
  const library = q.view !== "requirements";
  const specs = h.specs.filter((s) => !q.feature || runOwner(h, s.run) === q.feature).sort(byDate);
  const rows = requirements(specs);
  const selected = h.specs.find((s) => specId(s) === q.selected);
  const requirement = rows.find(({ row, spec }) => specId(spec) + row.key === q.selected);
  const latest = specs.filter((s, i) => specs.findIndex((v) => s.run === v.run && s.name === v.name) === i);
  return (
    <>
      <Views options={["library", "requirements"]} />
      <Search>
        <Select
          field="status"
          options={
            library
              ? ["draft", "waiting", "approved", "changes_requested", "withdrawn", "outdated"]
              : ["planned", "implemented", "verified", "gaps"]
          }
        />
      </Search>
      {library ? (
        <Records
          rows={latest
            .filter(
              (s) =>
                (!q.status || s.status === q.status) &&
                matches(q.search, s.name, s.comment, h.runs.find((r) => r.id === s.run)?.name),
            )
            .map((s) => {
              const review = h.reviews.filter((r) => r.run === s.run && r.stage === "review_spec").sort(byDate)[0];
              return {
                id: specId(s),
                title: s.name,
                meta: (
                  <>
                    <Status value={s.status} /> · {t("hub.requirements")} {s.requirements?.length ?? "—"}
                    <br />
                    <DateTime date={s.date} />
                    {review && (
                      <>
                        {" "}
                        · <Status value={review.status} />
                      </>
                    )}
                  </>
                ),
              };
            })}
          detail={selected && <Document spec={selected} />}
        />
      ) : (
        <Records
          rows={rows
            .filter(
              ({ row: r, spec: s }) =>
                matches(q.search, r.key, r.label, s.name) &&
                (!q.status ||
                  (q.status === "gaps" ? !r.verified : r[q.status as "planned" | "implemented" | "verified"])),
            )
            .map(({ row: r, spec: s }) => ({
              id: specId(s) + r.key,
              title: r.key + " · " + r.label,
              meta: <Stages row={r} />,
            }))}
          detail={requirement && <RequirementDetail {...requirement} />}
        />
      )}
    </>
  );
}
