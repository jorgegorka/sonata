import i18n from "i18next";
import { createSignal } from "solid-js";
import type { TFunction } from "i18next";
import de from "../../locales/de.json";
import en from "../../locales/en.json";
import es from "../../locales/es.json";
import fr from "../../locales/fr.json";
import { platformStrings } from "../platform";

void i18n.init({
  resources: Object.fromEntries(Object.entries({ en, es, fr, de }).map(([code, strings]) => [code, { translation: platformStrings(strings) }])),
  lng: "en",
  fallbackLng: "en",
  interpolation: { escapeValue: false },
});

const [language, setLanguage] = createSignal(i18n.language);
function changed(code: string) {
  setLanguage(code);
  document.documentElement.lang = code;
}
i18n.on("languageChanged", changed);
if (import.meta.hot) import.meta.hot.dispose(() => { i18n.off("languageChanged", changed); });

export const t = ((key: string, options?: Record<string, unknown>) => {
  language();
  return i18n.t(key, options);
}) as TFunction;
export { language };
export default i18n;
