import { t } from "../i18n";
import type { Feature } from "../../hub/types";
import { requirements, useHub, type Hub } from "./shared";

export function progress(h: Hub, f: Feature) {
  const deliveries = h.deliveries.filter((d) => d.feature === f.id);
  const links = new Set(deliveries.map((d) => d.id));
  const plans = h.plans.filter((p) => p.delivery && links.has(p.delivery) && p.status !== "cancelled");
  const runs = h.runs.filter((r) => r.delivery && links.has(r.delivery));
  const rows = requirements(h.specs.filter((s) => runs.some((r) => r.id === s.run)));
  const dependencies = h.features.filter((d) => f.dependencies.includes(d.id) && !d.completed_at);
  const pending = deliveries.filter((d) => d.outcome !== "succeeded");
  const verified = rows.filter(({ row }) => row.verified).length;
  const done = plans.reduce((n, p) => n + p.done, 0),
    total = plans.reduce((n, p) => n + p.total, 0);
  return { deliveries, pending, runs, plans, dependencies, verified, rows, done, total };
}
export function Progress(props: { feature: Feature }) {
  const hub = useHub();
  return <>{content()}</>;
  function content() {
    const { deliveries, pending, dependencies, rows, verified, done, total } = progress(hub, props.feature);
    return (
      <span class="hub-progress">
        {total > 0 ? (
          <span>{t("overview.parts", { done, total })}</span>
        ) : (
          <span>
            {t("overview.deliveries")} ·{" "}
            {deliveries.length ? deliveries.length - pending.length + "/" + deliveries.length : 0}
          </span>
        )}
        {rows.length > 0 && (
          <span>
            {t("hub.verified")} · {verified}/{rows.length}
          </span>
        )}
        {dependencies.length > 0 && (
          <span class="warning-text">
            {t("hub.depends")} · {dependencies.map((d) => d.title).join(", ")}
          </span>
        )}
      </span>
    );
  }
}
