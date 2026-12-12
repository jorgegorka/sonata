import { createSignal, createEffect } from "solid-js";
import { t } from "./i18n";
import type { ImportProviderChoice, ImportProviders, Provider } from "../api";
import { PROVIDERS, modelPlaceholderKey } from "../botForm";

function ModelInput(props: {
  value: string;
  provider: Provider | "";
  label: string;
  onApply: (model: string) => void;
}) {
  const [draft, setDraft] = createSignal(props.value);
  createEffect(
    () => [props.value, props.provider],
    () => {
      setDraft(props.value);
    },
  );
  return (
    <label>
      {props.label}
      <input
        value={draft()}
        disabled={!props.provider}
        placeholder={t(props.provider ? modelPlaceholderKey(props.provider) : "config.defaultModel")}
        onInput={(event) => setDraft(event.target.value)}
        onBlur={() => {
          if (draft() !== props.value) props.onApply(draft());
        }}
      />
    </label>
  );
}

export default function ImportProvidersForm(props: {
  choices: ImportProviderChoice[];
  selections: ImportProviders;
  disabled: boolean;
  onChange: (next: ImportProviders) => void;
  allowEmpty?: boolean;
}) {
  return (
    <>
      {props.choices.length > 0 && (
        <fieldset disabled={props.disabled} class="import-providers">
          <legend>{t("config.providers")}</legend>
          <p class="muted">{t("config.providersHelp")}</p>
          {props.choices.map((choice) => {
            const selection = props.selections[choice.handle];
            const provider = (selection?.provider ?? choice.provider ?? "") as Provider | "";
            const model = selection ? (selection.model ?? "") : (choice.model ?? "");
            return (
              <div>
                <label>
                  {t("config.providerFor", { handle: choice.handle })}
                  <select
                    value={provider}
                    onChange={(event) => {
                      const next = { ...props.selections };
                      if (event.target.value)
                        next[choice.handle] = { provider: event.target.value as Provider, model: null };
                      else delete next[choice.handle];
                      props.onChange(next);
                    }}
                  >
                    {(props.allowEmpty ?? true) && <option value="">{t("config.selectProvider")}</option>}
                    {PROVIDERS.map((id) => (
                      <option value={id}>{t(`providers.${id}`)}</option>
                    ))}
                  </select>
                </label>
                <ModelInput
                  value={model}
                  provider={provider}
                  label={t("config.modelFor", { handle: choice.handle })}
                  onApply={(model) =>
                    props.onChange({
                      ...props.selections,
                      [choice.handle]: { provider: provider as Provider, model: model || null },
                    })
                  }
                />
              </div>
            );
          })}
        </fieldset>
      )}
    </>
  );
}
