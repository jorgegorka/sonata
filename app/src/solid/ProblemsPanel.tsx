import { createSignal } from "solid-js";
import i18n, { t } from "./i18n";
import type { DeliveryGlance, ProblemReport, WorkItem, Workflow } from "../api";
import { useProjectApi } from "./context";
import type { ProblemsOf } from "./feedback";
import { Button, withNode } from "./ui";

/** How many characters of a bot's report a delivery's card quotes; the Overview's list has it all. */
const CARD_QUOTE = 100;

interface Props {
  /** The project's open reports, the last reported first, as last read or answered; null until read. */
  problems: ProblemReport[] | null;
  /** Which of them each delivery has. */
  of: ProblemsOf;
  deliveries: DeliveryGlance[];
  /** The project's workflows, which name the step of a delivery's run a report came from. */
  workflows: Workflow[];
  /** Shows the list a dismissal answered with. */
  onAnswer: (problems: ProblemReport[]) => void;
  onOpenTask: (item: WorkItem) => void;
  onError: (e: unknown) => void;
}

/** A bot's report on one line, cut to `max` characters. */
export function oneLine(text: string, max: number): string {
  const chars = Array.from(text.replace(/\s+/g, " ").trim());
  return chars.length > max
    ? `${chars
        .slice(0, max - 1)
        .join("")
        .trimEnd()}…`
    : chars.join("");
}

/** When a report was last made, in the UI's language, as an earlier branch is dated. */
function reportedDate(iso: string, locale: string): string {
  return new Date(iso).toLocaleString(locale, { dateStyle: "medium", timeStyle: "short" });
}

/** The step of the delivery's own run a report came from, named as the delivery's route names it; none for a part's
 * run, whose route the Overview doesn't give, or once the route no longer has that step. */
function stepOf(problem: ProblemReport, delivery: DeliveryGlance, workflows: Workflow[]): string | null {
  if (!problem.run_id || !problem.step_id || problem.run_id !== delivery.task.workflow_run_id) return null;
  const name = workflows.find((w) => w.name === delivery.route)?.def.steps.find((s) => s.id === problem.step_id)?.name;
  return name && delivery.steps.some((s) => s.name === name) ? name : null;
}

/** Who reported a problem, then its text in quotes: the bot's own words, never Sonata's, shown as plain text. */
function ProblemQuote(props: { problem: ProblemReport }) {
  const handle = props.problem.handle.trim();
  return (
    <figure class="problem-quote">
      <figcaption>{handle ? t("overview.problems.by", { bot: handle }) : t("overview.problems.byBot")}</figcaption>
      <blockquote>{props.problem.text}</blockquote>
    </figure>
  );
}

/** The Overview's list of what bots reported broken around them, the last reported first, until the user dismisses each.
 * Each names the delivery it came from, which opens its task, and the step when the Overview can name it. Hidden while
 * there are none. */
export default function ProblemsPanel(props: Props) {
  const api = useProjectApi();
  const [busy, setBusy] = createSignal(false);
  if (!props.problems?.length) return null;
  const dismiss = async (id: string) => {
    if (busy()) return;
    setBusy(true);
    try {
      props.onAnswer(await api.dismissProblem(id));
    } catch (error) {
      props.onError(error);
    } finally {
      setBusy(false);
    }
  };
  return (
    <section class="overview-problems">
      <div class="overview-section-heading">
        <h2>{t("overview.problems.title")}</h2>
      </div>
      <p class="muted">{t("overview.problems.intro")}</p>
      <ul class="problem-list">
        {props.problems.map((problem) => {
          const delivery = props.deliveries.find((d) => props.of.get(d.task.id)?.has(problem.id));
          const step = delivery && stepOf(problem, delivery, props.workflows);
          return (
            <li class="problem">
              <ProblemQuote problem={problem} />
              <p class="problem-meta muted">
                {delivery && (
                  <>
                    {withNode(
                      t,
                      "overview.problems.from",
                      "title",
                      <button class="link-button" onClick={() => props.onOpenTask(delivery.task)}>
                        {delivery.task.title}
                      </button>,
                    )}
                    {step && ` · ${step}`} ·{" "}
                  </>
                )}
                {t("overview.problems.reported", {
                  count: problem.count,
                  date: reportedDate(problem.last_at, i18n.language),
                })}
              </p>
              <div class="actions start">
                <Button disabled={busy()} onClick={() => void dismiss(problem.id)}>
                  {t("overview.problems.dismiss")}
                </Button>
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** A delivery's open reports on its card, its own and its parts', the last reported first: the newest on one line, cut
 * short and quoted under its bot's handle, and how many more the Overview's list has. */
export function DeliveryProblems(props: { problems: ProblemReport[] }) {
  const [newest] = props.problems;
  if (!newest) return null;
  const handle = newest.handle.trim();
  // The quote marks are the sentence's, in the UI's language; the bot's words are in their own element.
  const quote = <q>{oneLine(newest.text, CARD_QUOTE)}</q>;
  return (
    <p class="delivery-problem">
      {handle
        ? withNode(t, "overview.problems.onCard", "text", quote, { bot: handle })
        : withNode(t, "overview.problems.onCardByBot", "text", quote)}
      {props.problems.length > 1 && ` · ${t("overview.problems.more", { count: props.problems.length - 1 })}`}
    </p>
  );
}
