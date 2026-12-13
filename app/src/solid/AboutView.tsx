import { createSignal, onSettled } from "solid-js";
import { t } from "./i18n";
/// <reference types="vite/client" />

import { getVersion } from "@tauri-apps/api/app";
import appIcon from "../../app-icon.svg";

interface Props {
  onError: (error: unknown) => void;
}

export default function AboutView(props: Props) {
  const [version, setVersion] = createSignal<string | null>(null);
  onSettled(() => {
    let alive = true;
    void getVersion()
      .then((value) => {
        if (alive) setVersion(value);
      })
      .catch((e) => {
        if (alive) props.onError(e);
      });
    return () => {
      alive = false;
    };
  });
  return (
    <div class="about">
      <div class="logo" role="img" aria-label={t("about.logoAlt")}>
        <img src={appIcon} width={136} height={136} alt="" />
      </div>
      <h1>{t("app.title")}</h1>
      <p>{t("about.contributors")}</p>
      {version() && <p class="muted">{t("about.version", { version: version() })}</p>}
    </div>
  );
}
