import type { JSX } from "@solidjs/web";
import { t } from "./i18n";
export type SettingsTab = "settings" | "skills";

interface Props {
  tab: SettingsTab;
  onTab: (tab: SettingsTab) => void;
  children: JSX.Element;
}

export default function SettingsPage(props: Props) {
  const tabs: () => Array<[SettingsTab, string]> = () => [
    ["settings", t("settings.title")],
    ["skills", t("skills.title")],
  ];

  return (
    <div class="page settings">
      <div class="tabs" role="tablist">
        {tabs().map(([id, label]) => (
          <button
            id={`settings-tab-${id}`}
            role="tab"
            aria-selected={props.tab === id ? "true" : "false"}
            class={props.tab === id ? "tab selected" : "tab"}
            onClick={() => props.onTab(id)}
          >
            {label}
          </button>
        ))}
      </div>
      <div class="tab-panel" role="tabpanel" aria-labelledby={`settings-tab-${props.tab}`}>
        {props.children}
      </div>
    </div>
  );
}
