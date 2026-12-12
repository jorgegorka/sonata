import { createAction } from "./actions";
import i18n, { t } from "./i18n";
import ProposalCard from "./ProposalCard";
import ReceiptDetails from "./ReceiptDetails";
import { Markdown } from "./Markdown";

import type { TFunction } from "i18next";

import { MessageLink } from "./Markdown";
import { useProjectApi } from "./context";
import { USER, type Message, type WorkflowMark } from "../api";
import { opensPrograms } from "../files";
import { systemParams } from "../errors";
import { formatReset } from "../limits";
import { elementSummary, splitPageElements } from "../pick";
import { proposalOf, type Proposal } from "../proposals";

export { MessageLink } from "./Markdown";

function resetTime(params: Record<string, string> | null, language: string): { time?: string } {
  return params?.resets_at ? { time: formatReset(params.resets_at, new Date(), language) } : {};
}

function markLabel(mark: WorkflowMark, t: TFunction): string {
  const { workflow, step, visit } = mark;
  switch (mark.role) {
    case "request":
      return t("message.workflowStep", { workflow, step, visit });
    case "reminder":
      return t("message.workflowReminder", { step });
    case "result":
      return t("message.workflowResult", { step }) + (mark.outcome ? ` → ${mark.outcome}` : "");
    case "finished":
      return t("message.workflowFinished", { workflow });
  }
}

export function senderName(message: Message, botName: string, t: TFunction): string {
  if (message.sender !== USER) return botName;
  return message.workflow_mark || message.system_code === "orchestration_event" ? t("app.title") : t("message.you");
}

interface Props {
  message: Message;
  senderName: string;
  /** The sending bot's handle, which marks the words of a task it suggested as its own. */
  senderHandle?: string;
  mine: boolean;
  onError: (error: unknown) => void;
  readOnly?: boolean;
  /** Opens the task form filled in with a task a bot suggested. */
  onProposal?: (proposal: Proposal) => void;
}

export default function MessageItem(props: Props) {
  const api = useProjectApi();
  const { busy, act } = createAction(props.onError);
  const proposal =
    props.message.kind === "system" ? proposalOf(props.message, props.senderHandle ?? props.senderName) : null;
  if (proposal) {
    const open = props.onProposal && !(props.readOnly ?? false) ? () => props.onProposal!(proposal) : undefined;
    return (
      <ProposalCard proposal={proposal} files={props.message.attachments.map((file) => file.name)} onOpen={open} />
    );
  }
  if (props.message.kind === "system") {
    return (
      <div class="system-message">
        {t(`system.${props.message.system_code}`, {
          ...systemParams(t, props.message.system_params),
          ...resetTime(props.message.system_params, i18n.language),
          defaultValue: props.message.system_code ?? "",
        })}
        {/* A step's or a part's turn that ended without its result keeps the bot's terminal text, folded: evidence,
             never shown as a message of its own. */}
        {props.message.system_code === "step_turn_no_result" && props.message.body !== "" && (
          <details class="raw-output">
            <summary>{t("message.showTerminalText")}</summary>
            <pre>{props.message.body}</pre>
          </details>
        )}
      </div>
    );
  }
  const time = () =>
    new Date(props.message.created_at).toLocaleTimeString(i18n.language, { hour: "2-digit", minute: "2-digit" });
  return (
    <article class={props.mine ? "message mine" : "message"}>
      {props.message.task_name && (
        <div class="muted task-run-label">{t("message.taskRun", { name: props.message.task_name })}</div>
      )}
      {props.message.workflow_mark && (
        <div class="muted task-run-label">{markLabel(props.message.workflow_mark, t)}</div>
      )}
      {props.message.workflow_request && <div class="muted task-run-label">{t("message.workflowRequest")}</div>}
      <div class="message-meta">
        <strong>{props.senderName}</strong>
        <time datetime={props.message.created_at}>{time()}</time>
        {props.message.status === "queued" && <span class="badge">{t("message.queued")}</span>}
        {props.message.status === "cancelled" && <span class="badge">{t("message.cancelled")}</span>}
        {props.message.status === "failed" && <span class="badge">{t("message.failed")}</span>}
        {props.message.status === "retried" && <span class="badge">{t("message.retried")}</span>}
        {props.mine && props.message.status === "queued" && !(props.readOnly ?? false) && (
          <button class="link-button" disabled={busy()} onClick={() => act(() => api.cancelMessage(props.message.id))}>
            {t("message.cancel")}
          </button>
        )}
      </div>
      {props.message.kind === "raw_fallback" ? (
        <details class="raw-output">
          <summary>{t("message.rawOutput")}</summary>
          <pre>{props.message.body}</pre>
        </details>
      ) : (
        splitPageElements(props.message.body).map((segment) =>
          segment.kind === "markdown" ? (
            <div class="markdown">
              <Markdown owner={props.message} text={segment.text} />
            </div>
          ) : (
            <details class="picked-element">
              <summary>{elementSummary(segment.element)}</summary>
              <dl>
                <dt>{t("message.element.page")}</dt>
                <dd>
                  <MessageLink href={segment.element.url}>{segment.element.url}</MessageLink>
                </dd>
                <dt>{t("message.element.title")}</dt>
                <dd>{segment.element.title}</dd>
                <dt>{t("message.element.selector")}</dt>
                <dd>
                  <code>{segment.element.selector}</code>
                </dd>
                <dt>{t("message.element.text")}</dt>
                <dd>{segment.element.text}</dd>
                <dt>{t("message.element.html")}</dt>
                <dd>
                  <pre>{segment.element.html}</pre>
                </dd>
              </dl>
            </details>
          ),
        )
      )}
      {props.message.attachments.length > 0 && (
        <ul class="attachments">
          {props.message.attachments.map((a, i) => (
            <li class="attachment">
              <span class="attachment-name">
                📎 {a.name}
                {!a.sha256 &&
                  (props.message.receipts?.length ||
                    ["result", "finished"].includes(props.message.workflow_mark?.role ?? "")) && (
                    <small class="muted"> · {t("receipt.unverified")}</small>
                  )}
              </span>
              {!opensPrograms(a.name) && (
                <button onClick={() => void api.openAttachment(props.message.id, i, false).catch(props.onError)}>
                  {t("message.open")}
                </button>
              )}
              <button onClick={() => void api.openAttachment(props.message.id, i, true).catch(props.onError)}>
                {t("message.reveal")}
              </button>
            </li>
          ))}
        </ul>
      )}
      {((props.message.receipts?.length ?? 0) > 0 ||
        (props.message.workflow_mark?.workflow.startsWith("Dev: ") &&
          ["result", "finished"].includes(props.message.workflow_mark?.role ?? ""))) && (
        <ReceiptDetails receipts={props.message.receipts} messageId={props.message.id} onError={props.onError} />
      )}
      {props.message.status === "interrupted" && (
        <div class="muted">
          {t("message.interrupted")}{" "}
          {!(props.readOnly ?? false) && (
            <button class="link-button" disabled={busy()} onClick={() => act(() => api.retryMessage(props.message.id))}>
              {t("message.retry")}
            </button>
          )}
        </div>
      )}
    </article>
  );
}
