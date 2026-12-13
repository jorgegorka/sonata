import { t } from "../i18n";
import { useProjectApi } from "../context";
import WorkflowPause from "../WorkflowPause";
import { opensPrograms } from "../../files";
import type { Specification, Requirement } from "../../hub/types";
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
function Diff(props: { previous: Specification; text: string }) {
  const api = useProjectApi();
  const state = useRead(
    () => specId(props.previous),
    () => 0,
    () => api.specificationText(props.previous),
  );
  return <>{content()}</>;
  function content() {
    if (state.data === undefined) return <Feedback {...state} />;
    if (state.data === null) return <p>{t("receipt.unavailable")}</p>;
    const lines = difference(state.data, props.text);
    return (
      <details>
        <summary>
          {t("hub.changes")} · {lines.length}
        </summary>
        <pre>
          {lines.map((l) => (
            <div class={l[0] === "+" ? "added" : "removed"}>{l}</div>
          ))}
        </pre>
      </details>
    );
  }
}
function Approval(props: { spec: Specification }) {
  const _hub = useHub(),
    api = useProjectApi();
  const state = useRead(
    () => props.spec.run,
    () => _hub.revision,
    () => api.runDetail(props.spec.run),
  );
  return <>{content()}</>;
  function content() {
    if (!state.data) return <Feedback {...state} />;
    const glance = state.data.glance;
    return glance.approval?.approval_id === props.spec.approval ? (
      <WorkflowPause glance={glance} onError={_hub.onError} />
    ) : null;
  }
}
function RequirementDetail(props: { row: Requirement; spec: Specification }) {
  const _hub2 = useHub();
  return <>{content()}</>;
  function content() {
    return (
      <div class="hub-section">
        <h2>
          {props.row.key} · {props.row.label}
        </h2>
        <code>{props.spec.hash}</code>
        <button onClick={() => _hub2.go("specs", { selected: specId(props.spec) })}>{props.spec.name}</button>
        <Stages row={props.row} />
        {props.row.parts.map((p) => (
          <div>
            <button onClick={() => _hub2.go("plans", { selected: p.plan })}>
              {p.key} · {p.title}
            </button>
            <Result id={p.result} />
          </div>
        ))}
        <Result id={props.row.implementation} label={t("hub.implemented")} />
        {props.row.qa ? (
          <Result id={props.row.qa} label={t("hub.verification")} />
        ) : (
          <p>
            {t("hub.verification")} · {t("hub.unknown")}
          </p>
        )}
        <Trace run={props.spec.run} except="specs" />
      </div>
    );
  }
}
function Stages(props: { row: Requirement }) {
  return (
    <span class="hub-progress">
      {(["planned", "implemented", "verified"] as const).map((k) => (
        <span>
          {props.row[k] ? "✓" : "—"} {t("hub." + k)}
        </span>
      ))}
    </span>
  );
}
function Document(props: { spec: Specification }) {
  const api = useProjectApi(),
    h = useHub();
  const versions = h.specs
    .filter(
      (v) =>
        v.run === props.spec.run &&
        (v.name === props.spec.name ||
          (!!props.spec.step && props.spec.step === v.step && v.index === props.spec.index)),
    )
    .sort(byDate);
  const previous = versions.slice(versions.indexOf(props.spec) + 1).find((v) => v.hash !== props.spec.hash);
  const owner = h.features.find((f) => f.id === runOwner(h, props.spec.run) && !f.archived_at);
  const state = useRead(
    () => specId(props.spec),
    () => 0,
    async () => {
      const [text, message] = await Promise.all([
        api.specificationText(props.spec),
        api.hubMessage(props.spec.message),
      ]);
      const file = message?.attachments[props.spec.index];
      return { text, file: file && file.sha256 === props.spec.hash ? file : null };
    },
  );
  return <>{content()}</>;
  function content() {
    const file = state.data?.file;
    const inferred = (state.data?.text ?? "").split("\n").flatMap((line) => {
      const match = /^- \*\*(R\w+):\*\*\s*\[inferred\](.*)$/.exec(line);
      return match ? [`${match[1]} —${match[2]}`] : [];
    });
    return (
      <>
        <h2>{props.spec.name}</h2>
        {inferred.length > 0 && (
          <section>
            <strong>{t("board.inferredRequirements")}</strong>
            <ul>{inferred.map((line) => <li>{line}</li>)}</ul>
          </section>
        )}
        <Status value={props.spec.status} /> · <DateTime date={props.spec.date} />
        <p>
          <code>{props.spec.hash ?? t("hub.unknown")}</code>
        </p>
        <Trace run={props.spec.run} except="specs" />
        {file && (
          <div class="hub-tools">
            <button
              onClick={() =>
                void api.openAttachment(props.spec.message, props.spec.index, opensPrograms(file.name)).catch(h.onError)
              }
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
            <div class="hub-line">
              <button onClick={() => h.update({ selected: specId(v) })}>
                <DateTime date={v.decided ?? v.date} /> · <Status value={v.status} /> · {v.hash?.slice(0, 10)}
              </button>
              <p>
                {v.by} {v.comment}
              </p>
            </div>
          ))}
        </details>
        {props.spec.current && props.spec.status === "waiting" && <Approval spec={props.spec} />}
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
        {props.spec.requirements?.map((r) => (
          <button onClick={() => h.go("specs", { view: "requirements", selected: specId(props.spec) + r.key })}>
            {r.key}
            <Stages row={r} />
          </button>
        ))}
        {h.reviews
          .filter((r) => r.run === props.spec.run && r.stage === "review_spec")
          .map((r) => (
            <Result id={r.message} label={r.title + " · " + t(["receipt.status." + r.status, "hub." + r.status])} />
          ))}
      </>
    );
  }
}
export default function Specifications() {
  const h = useHub();
  const search = (
    <Search>
      <Select
        field="status"
        options={
          h.filter.view !== "requirements"
            ? ["draft", "waiting", "approved", "changes_requested", "withdrawn", "outdated"]
            : ["planned", "implemented", "verified", "gaps"]
        }
      />
    </Search>
  );
  return (
    <>
      <Views options={["library", "requirements"]} />
      {search}
      {content()}
    </>
  );
  function content() {
    const q = h.filter;
    const library = q.view !== "requirements";
    const specs = h.specs.filter((s) => !q.feature || runOwner(h, s.run) === q.feature).sort(byDate);
    const rows = requirements(specs);
    const selected = h.specs.find((s) => specId(s) === q.selected);
    const requirement = rows.find(({ row, spec }) => specId(spec) + row.key === q.selected);
    const latest = specs.filter((s, i) => specs.findIndex((v) => s.run === v.run && s.name === v.name) === i);
    return (
      <>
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
}
