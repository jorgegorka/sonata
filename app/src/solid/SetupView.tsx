import { createSignal, createEffect } from "solid-js";
import { t } from "./i18n";
import { PROVIDERS } from "../botForm";
import { useProjectApi } from "./context";

import { open } from "@tauri-apps/plugin-dialog";
import { type AppSettings, type Provider, type ProviderStatus, type ProjectInput } from "../api";
import HerdrCheck from "./HerdrCheck";
import ProviderChecks from "./ProviderChecks";

interface Props {
  providers: ProviderStatus[] | null;
  onCheckProviders: () => void;
  onError: (error: unknown) => void;
  onDone: () => void;
  initialProject?: ProjectInput | null;
  onProjectChange?: (project: ProjectInput) => void;
  embedded?: boolean;
}

export default function SetupView(props: Props) {
  const api = useProjectApi();

  const [settings, setSettings] = createSignal<AppSettings | null>(null);
  const [checkout, setCheckout] = createSignal<string | null>(props.initialProject?.default_directory ?? null);
  const [name, setName] = createSignal(props.initialProject?.name ?? "Default");
  const [provider, setProvider] = createSignal<Provider>(
    props.initialProject?.default_provider ??
      props.providers?.find((p) => p.path && p.logged_in !== false)?.provider ??
      "claude",
  );
  const [busy, setBusy] = createSignal(false);
  createEffect(
    () => [name(), checkout(), provider(), props.onProjectChange],
    () => {
      props.onProjectChange?.({ name: name(), default_directory: checkout(), default_provider: provider() });
    },
  );

  createEffect(
    () => props.onError,
    () => {
      api.getSettings().then(setSettings).catch(props.onError);
    },
  );

  async function chooseFolder() {
    try {
      const picked = await open({ directory: true, multiple: false, defaultPath: settings()?.bots_root });
      if (typeof picked !== "string") return;
      await api.setBotsRoot(picked);
      setSettings(await api.getSettings());
    } catch (e) {
      props.onError(e);
    }
  }

  async function chooseCheckout() {
    try {
      const picked = await open({ directory: true, multiple: false });
      if (typeof picked === "string") setCheckout(picked);
    } catch (e) {
      props.onError(e);
    }
  }

  async function finish() {
    setBusy(true);
    try {
      await api.finishProjectSetup({ name: name(), default_directory: checkout(), default_provider: provider() });
      props.onDone();
    } catch (e) {
      props.onError(e);
      setBusy(false);
      api.getSettings().then(setSettings).catch(props.onError);
    }
  }

  return (
    <div class={props.embedded ? "setup embedded" : "setup"}>
      {!props.embedded && (
        <>
          <h1>{t("setup.title")}</h1>
          <p>{t("setup.intro")}</p>
        </>
      )}
      <section>
        <h2>{t("setup.safetyTitle")}</h2>
        <p>{t("setup.safety")}</p>
      </section>
      <details>
        <summary>{t("onboarding.advanced")}</summary>
        <h2>{t("setup.folderTitle")}</h2>
        <p class="muted">{t("setup.folderHint")}</p>
        <p class="path">{settings()?.bots_root}</p>
        {settings() &&
          (settings()!.bots_exist ? (
            <p class="muted">{t("setup.folderLocked")}</p>
          ) : (
            <div>
              <button disabled={busy()} onClick={() => void chooseFolder()}>
                {t("setup.changeFolder")}
              </button>
            </div>
          ))}
      </details>
      <section>
        <h2>{t("setup.projectTitle")}</h2>
        <label>
          {t("projects.name")}
          <input disabled={busy()} value={name()} onInput={(e) => setName(e.currentTarget.value)} required />
        </label>
        <label>
          {t("projects.provider")}
          <select disabled={busy()} value={provider()} onChange={(e) => setProvider(e.currentTarget.value as Provider)}>
            {PROVIDERS.map((p) => (
              <option value={p}>{t(`providers.${p}`)}</option>
            ))}
          </select>
        </label>
        <p class="muted">{t(props.embedded ? "onboarding.folderHint" : "setup.projectHint")}</p>
        <p class="path">{checkout() ?? t("setup.projectNone")}</p>
        <div>
          <button disabled={busy()} onClick={() => void chooseCheckout()}>
            {t("setup.chooseCheckout")}
          </button>
        </div>
      </section>
      <section>
        <h2>{t("setup.toolsTitle")}</h2>
        <p class="muted">{t("setup.toolsHint")}</p>
        <ProviderChecks providers={props.providers} onCheck={props.onCheckProviders} />
        <HerdrCheck onError={props.onError} />
      </section>
      <div class="actions">
        <button class="primary" disabled={busy() || !name().trim() || !checkout()} onClick={() => void finish()}>
          {t(props.embedded ? "onboarding.next" : "setup.finish")}
        </button>
      </div>
    </div>
  );
}
