import { t } from "./i18n";
import type { BotView, SessionView } from "../api";
import { avatarTextColor } from "../colors";
import { botWaits } from "../state";
import { Button, Icon, PageHeader } from "./ui";

interface Props {
  bots: BotView[];
  sessions: SessionView[];
  onOpen: (botId: string) => void;
  onNew: () => void;
}

export default function BotsView(props: Props) {
  return (
    <div class="page bots-page">
      <PageHeader
        title={t("bots.title")}
        description={t("bots.intro")}
        actions={
          <Button variant="primary" onClick={props.onNew}>
            <Icon name="plus" />
            {t("sidebar.newBot")}
          </Button>
        }
      />
      {props.bots.length === 0 && <p class="empty-state">{t("bots.empty")}</p>}
      <ul class="bots-grid">
        {props.bots.map((bot) => (
          <li>
            <button type="button" class="bot-card" onClick={() => props.onOpen(bot.id)}>
              <span class="bot-card-heading">
                <span
                  class="avatar"
                  aria-hidden="true"
                  style={{ background: bot.color, color: avatarTextColor(bot.color) }}
                >
                  {bot.display_name.slice(0, 1).toUpperCase()}
                </span>
                <span class="bot-card-identity">
                  <strong>{bot.display_name}</strong>
                  <span class="muted">@{bot.handle}</span>
                </span>
              </span>
              <span class="bot-card-config">
                <span>{t(`providers.${bot.provider}`)}</span>
                <span class="muted">{bot.model || t("bots.defaultModel")}</span>
              </span>
              <span class="bot-card-status">
                <span class="bot-card-indicator">
                  <span class={`status-dot ${bot.status}`} aria-hidden="true" />
                  {t(`status.${bot.status}`)}
                </span>
                {botWaits(props.sessions, bot.id) && (
                  <span class="bot-card-indicator">
                    <span class="waiting-mark" aria-hidden="true" />
                    {t("sidebar.waitingForYou")}
                  </span>
                )}
              </span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
