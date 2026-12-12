import i18n from "i18next";
import { createSignal } from "solid-js";
import type { TFunction } from "i18next";
import en from "../../locales/en.json";
import { platformStrings } from "../platform";

const locales = {
  es: () => import("../../locales/es.json"),
  de: () => import("../../locales/de.json"),
  fr: () => import("../../locales/fr.json"),
};

void i18n
  .use({
    type: "backend" as const,
    async read(code: string, _namespace: string) {
      const load = locales[code as keyof typeof locales];
      return load ? platformStrings((await load()).default) : {};
    },
  })
  .init({
    resources: { en: { translation: platformStrings(en) } },
    partialBundledLanguages: true,
    supportedLngs: ["en", ...Object.keys(locales)],
    lng: "en",
    fallbackLng: "en",
    interpolation: { escapeValue: false },
  });

const [language, setLanguage] = createSignal(i18n.language);
// Repeated board labels are constant within a language. Interpolated and
// fallback-key translations always go through i18next.
const labels = new Map<string, string>();
function changed(code: string) {
  labels.clear();
  setLanguage(code);
  document.documentElement.lang = code;
}
i18n.on("languageChanged", changed);
if (import.meta.hot)
  import.meta.hot.dispose(() => {
    i18n.off("languageChanged", changed);
  });

export const t = ((key: string, options?: Record<string, unknown>) => {
  language();
  if (options !== undefined || typeof key !== "string") return i18n.t(key, options);
  const known = labels.get(key);
  if (known !== undefined) return known;
  const label = i18n.t(key);
  labels.set(key, label);
  return label;
}) as TFunction;
export { language };
export default i18n;
