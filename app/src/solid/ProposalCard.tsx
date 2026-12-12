import { t } from "./i18n";
import type { Proposal } from "../proposals";
import { Icon } from "./ui";

interface Props {
  proposal: Proposal;
  /** The names of the attached files. */
  files: string[];
  /** Opens a task form filled in with the suggestion; none where the chat can only be read. */
  onOpen?: () => void;
}

/** A task a bot suggested: shown as the bot's words, in plain text, until the user creates the task from it. */
export default function ProposalCard(props: Props) {
  const { title, workflow, why, bot, review } = props.proposal;
  return (
    <section class="proposal-card" aria-label={t("system.delivery_proposal", { title, workflow })}>
      <p class="proposal-title">{title}</p>
      <p class="proposal-route">
        <Icon name="workflow" />
        {t("proposal.suggested", { workflow })}
      </p>
      <figure class="proposal-why">
        <figcaption>{t("proposal.why", { bot })}</figcaption>
        <blockquote>{why}</blockquote>
      </figure>
      {review && (
        <p class="proposal-review">{t("proposal.reviewDepth", { bot, depth: t(`work.reviewDepth_${review}`) })}</p>
      )}
      {props.files.length > 0 && (
        <ul class="proposal-files">
          {props.files.map((name) => (
            <li class="chip">
              <Icon name="attach" />
              <span>{name}</span>
            </li>
          ))}
        </ul>
      )}
      {props.onOpen && (
        <button type="button" class="primary" onClick={props.onOpen}>
          {t("proposal.open")}
        </button>
      )}
    </section>
  );
}
