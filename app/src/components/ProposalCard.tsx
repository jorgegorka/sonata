import { useTranslation } from "react-i18next";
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
export default function ProposalCard({ proposal, files, onOpen }: Props) {
  const { t } = useTranslation();
  const { title, workflow, why, bot, review } = proposal;
  return (
    <section className="proposal-card" aria-label={t("system.delivery_proposal", { title, workflow })}>
      <p className="proposal-title">{title}</p>
      <p className="proposal-route"><Icon name="workflow" />{t("proposal.suggested", { workflow })}</p>
      <figure className="proposal-why">
        <figcaption>{t("proposal.why", { bot })}</figcaption>
        <blockquote>{why}</blockquote>
      </figure>
      {review && <p className="proposal-review">{t("proposal.reviewDepth", { bot, depth: t(`work.reviewDepth_${review}`) })}</p>}
      {files.length > 0 && (
        <ul className="proposal-files">
          {files.map((name, i) => <li key={`${i}-${name}`} className="chip"><Icon name="attach" /><span>{name}</span></li>)}
        </ul>
      )}
      {onOpen && <button type="button" className="primary" onClick={onOpen}>{t("proposal.open")}</button>}
    </section>
  );
}
