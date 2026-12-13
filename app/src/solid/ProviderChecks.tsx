import { t } from "./i18n";
import type { ProviderStatus } from "../api";
import { providerState } from "../setup";

interface Props {
  providers: ProviderStatus[] | null;
  onCheck: () => void;
}

export default function ProviderChecks(props: Props) {
  return (
    <div class="checks">
      {props.providers === null ? (
        <p class="muted">{t("tools.checking")}</p>
      ) : (
        <ul>
          {props.providers.map((p) => {
            const state = providerState(p);
            return (
              <li class={`check-row ${state}`}>
                <strong>{t(`providers.${p.provider}`)}</strong>
                <span>{t(`tools.${state}`)}</span>
                {p.version && <span class="muted">{p.version}</span>}
                {(state === "missing" || state === "notLoggedIn") && (
                  <span class="muted">{t(`tools.fix.${p.provider}.${state}`)}</span>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {props.providers !== null && !props.providers.some((p) => p.path !== null) && (
        <p class="error-text">{t("tools.noneFound")}</p>
      )}
      <div>
        <button onClick={props.onCheck} disabled={props.providers === null}>
          {t("tools.checkAgain")}
        </button>
      </div>
    </div>
  );
}
