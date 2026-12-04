import { useTranslation } from "react-i18next";
import { useEffect, useState } from "react";
import type { ImportProviderChoice, ImportProviders, Provider } from "../api";
import { PROVIDERS, modelPlaceholderKey } from "../botForm";

function ModelInput({ value, provider, label, onApply }: {
  value: string; provider: Provider | ""; label: string; onApply: (model: string) => void;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value, provider]);
  return <label>{label}
    <input value={draft} disabled={!provider} placeholder={t(provider ? modelPlaceholderKey(provider) : "config.defaultModel")}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={() => { if (draft !== value) onApply(draft); }} />
  </label>;
}

export default function ImportProvidersForm({ choices, selections, disabled, onChange, allowEmpty = true }: {
  choices: ImportProviderChoice[]; selections: ImportProviders; disabled: boolean;
  onChange: (next: ImportProviders) => void;
  allowEmpty?: boolean;
}) {
  const { t } = useTranslation();
  if (!choices.length) return null;
  return <fieldset disabled={disabled} className="import-providers">
    <legend>{t("config.providers")}</legend>
    <p className="muted">{t("config.providersHelp")}</p>
    {choices.map((choice) => {
      const selection = selections[choice.handle];
      const provider = (selection?.provider ?? choice.provider ?? "") as Provider | "";
      const model = selection ? selection.model ?? "" : choice.model ?? "";
      return <div key={choice.handle}>
        <label>{t("config.providerFor", { handle: choice.handle })}
          <select value={provider} onChange={(event) => {
            const next = { ...selections };
            if (event.target.value) next[choice.handle] = { provider: event.target.value as Provider, model: null };
            else delete next[choice.handle];
            onChange(next);
          }}>
            {allowEmpty && <option value="">{t("config.selectProvider")}</option>}
            {PROVIDERS.map((id) => <option key={id} value={id}>{t(`providers.${id}`)}</option>)}
          </select>
        </label>
        <ModelInput value={model} provider={provider} label={t("config.modelFor", { handle: choice.handle })}
          onApply={(model) => onChange({ ...selections, [choice.handle]: { provider: provider as Provider, model: model || null } })} />
      </div>;
    })}
  </fieldset>;
}
