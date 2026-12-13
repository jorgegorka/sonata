import { createSignal, createEffect } from "solid-js";
import { t } from "./i18n";
import { PageHeader } from "./ui";

import { useProjectApi } from "./context";

import { ask } from "@tauri-apps/plugin-dialog";
import {
  type Bot,
  type BotView,
  type DeliverySettings,
  type Provider,
  type ProviderStatus,
  type SkillView,
  type Workflow,
} from "../api";
import {
  EFFORT_LEVELS,
  PROVIDERS,
  deletedAnyway,
  draftOf,
  editNotes,
  effortFor,
  effortOptions,
  modelPlaceholderKey,
  type BotDraft,
} from "../botForm";
import { errorMessage } from "../errors";
import { availableProviders } from "../setup";
import { toggleId } from "../skills";
import { companyRuleWarnings } from "../workflows";
import { useEffortLevels } from "./useEffortLevels";

const COLORS = [
  "#2563eb",
  "#16a34a",
  "#dc2626",
  "#9333ea",
  "#ea580c",
  "#0891b2",
  "#db2777",
  "#ca8a04",
  "#0d9488",
  "#475569",
];

/** What the "different AI company" rules of the project name: its workflows and its Delivery setup. */
interface CompanyRules {
  workflows: Workflow[];
  delivery: DeliverySettings | null;
}

interface Props {
  defaultProvider?: Provider;
  bot?: BotView;
  /** The project's bots, which the company rules compare `bot` with. */
  bots?: BotView[];
  providers: ProviderStatus[] | null;
  skills: SkillView[];
  taskCount?: number;
  onSaved: (bot: Bot) => void;
  onDeleted?: (botId: string) => void;
  onCancel?: () => void;
  onError: (error: unknown) => void;
}

export default function BotForm(props: Props) {
  const api = useProjectApi();

  const [inheritProvider, setInheritProvider] = createSignal(!props.bot);

  const available = () => availableProviders(props.providers, PROVIDERS);
  const [draft, setDraft] = createSignal<BotDraft>(
    props.bot
      ? draftOf(props.bot)
      : {
          display_name: "",
          color: COLORS[0],
          provider: props.defaultProvider ?? available()[0] ?? PROVIDERS[0],
          model: "",
          effort: "",
          instructions: t("createBot.instructionsTemplate"),
          skill_ids: [],
        },
  );
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  const set = <K extends keyof BotDraft>(key: K, value: BotDraft[K]) => setDraft((d) => ({ ...d, [key]: value }));
  /** Another tool keeps the effort if its CLI takes it, else goes back to Default. */
  const setProvider = (provider: Provider) =>
    setDraft((d) => ({ ...d, provider, effort: effortFor(provider, d.effort) }));
  /** A tool with an effort setting shows the Effort select: Default, then the levels the tool and model take. */
  const hasEffort = () => (EFFORT_LEVELS[draft().provider] ?? []).length > 0;
  const detected = useEffortLevels(
    () => draft().provider,
    () => draft().model,
  );
  const levels = () => effortOptions(detected(), draft().effort);
  let effortSelect: HTMLSelectElement | undefined;
  createEffect(levels, () => {
    if (effortSelect) effortSelect.value = draft().effort;
  });
  const selectable = (p: Provider) => available().includes(p) || p === props.bot?.provider;
  const custom = () => !COLORS.includes(draft().color);

  createEffect(
    () => [props.bot, props.providers, draft().provider],
    () => {
      if (props.bot || props.defaultProvider) return;
      const found = availableProviders(props.providers, PROVIDERS);
      if (found.length > 0 && !found.includes(draft().provider)) {
        setDraft((d) => ({ ...d, provider: found[0], effort: effortFor(found[0], d.effort) }));
      }
    },
  );

  // Only a saved bot can be named by a rule. The warnings only advise: if either read fails, the form shows none.
  const [rules, setRules] = createSignal<CompanyRules | null>(null);
  const botId = props.bot?.id;
  createEffect(
    () => [api, botId],
    () => {
      if (!botId) return;
      let live = true;
      Promise.all([api.listWorkflows(), api.getDeliverySettings()])
        .then(([workflows, view]) => {
          if (live) setRules({ workflows, delivery: view.settings });
        })
        .catch(() => {});
      return () => {
        live = false;
      };
    },
  );

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    const input = {
      display_name: draft().display_name,
      color: draft().color,
      provider: !props.bot && inheritProvider() ? null : draft().provider,
      model: draft().model.trim() || null,
      effort: draft().effort || null,
      instructions: draft().instructions,
      skill_ids: draft().skill_ids,
    };
    try {
      props.onSaved(props.bot ? await api.updateBot(props.bot.id, input) : await api.createBot(input));
    } catch (err) {
      setError(errorMessage(t, err));
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    if (!props.bot) return;
    const confirmed = await ask(
      t((props.taskCount ?? 0) > 0 ? "botForm.deleteConfirmTasks" : "botForm.deleteConfirm", {
        name: props.bot.display_name,
        count: props.taskCount ?? 0,
      }),
      {
        title: t("botForm.deleteTitle"),
        kind: "warning",
        okLabel: t("botForm.delete"),
        cancelLabel: t("createBot.cancel"),
      },
    );
    if (!confirmed) return;
    setBusy(true);
    try {
      await api.deleteBot(props.bot.id);
      props.onDeleted?.(props.bot.id);
    } catch (err) {
      if (deletedAnyway(err)) {
        props.onDeleted?.(props.bot.id);
        props.onError(err);
        return;
      }
      setError(errorMessage(t, err));
      setBusy(false);
    }
  }

  const notes = () => (props.bot ? editNotes(props.bot, draft()) : []);
  const warnings = () =>
    props.bot && rules()
      ? companyRuleWarnings(props.bot, draft(), rules()!.workflows, props.bots ?? [], rules()!.delivery)
      : [];
  return (
    <form class="editor-page" onSubmit={submit}>
      <PageHeader title={props.bot ? t("botForm.editTitle", { name: props.bot.display_name }) : t("createBot.title")} />
      {props.bot && (
        <p class="muted">
          @{props.bot.handle} · {t("botForm.handleFixed")}
        </p>
      )}
      <label>
        {t("createBot.name")}
        <input
          class="editor-title"
          value={draft().display_name}
          onInput={(e) => set("display_name", e.currentTarget.value)}
          placeholder={t("createBot.namePlaceholder")}
          required
          autofocus
        />
      </label>
      <fieldset>
        <legend>{t("createBot.color")}</legend>
        <div class="swatches">
          {COLORS.map((c) => (
            <button
              type="button"

              class={c === draft().color ? "swatch selected" : "swatch"}
              style={{ background: c }}
              onClick={() => set("color", c)}
              aria-label={c}
              aria-pressed={c === draft().color ? "true" : "false"}
            />
          ))}
          <span
            class={custom() ? "swatch custom selected" : "swatch custom"}
            style={custom() ? { background: draft().color } : undefined}
            title={t("createBot.customColor")}
          >
            <input
              type="color"
              value={draft().color}
              onInput={(e) => set("color", e.currentTarget.value)}
              aria-label={t("createBot.customColor")}
            />
          </span>
        </div>
      </fieldset>
      <label>
        {t("createBot.provider")}
        <select
          value={!props.bot && inheritProvider() ? "default" : draft().provider}
          onChange={(e) => {
            setInheritProvider(e.currentTarget.value === "default");
            setProvider(
              e.currentTarget.value === "default"
                ? (props.defaultProvider ?? draft().provider)
                : (e.currentTarget.value as Provider),
            );
          }}
        >
          {!props.bot && (
            <option value="default">
              {t("projects.inherit", { provider: props.defaultProvider ?? draft().provider })}
            </option>
          )}
          {PROVIDERS.map((p) => (
            <option value={p} disabled={!selectable(p)}>
              {selectable(p) ? t(`providers.${p}`) : t("createBot.notInstalled", { name: t(`providers.${p}`) })}
            </option>
          ))}
        </select>
      </label>
      {!props.bot && available().length === 0 && <p class="muted">{t("createBot.noProviders")}</p>}
      <label>
        {t("createBot.model")}
        <input
          value={draft().model}
          onInput={(e) => set("model", e.currentTarget.value)}
          placeholder={t(modelPlaceholderKey(draft().provider))}
        />
      </label>
      {hasEffort() && (
        <label>
          {t("createBot.effort")}
          <select
            ref={(el) => {
              effortSelect = el;
            }}
            value={draft().effort}
            onChange={(e) => set("effort", e.currentTarget.value)}
          >
            <option value="">{t("createBot.effortDefault")}</option>
            {levels().map((level) => (
              <option value={level}>{level}</option>
            ))}
          </select>
          <span class="field-hint muted">
            {t("createBot.effortHint", { tool: t(`providers.${draft().provider}`) })}
          </span>
        </label>
      )}
      <label>
        {t("createBot.instructions")}
        <textarea value={draft().instructions} onInput={(e) => set("instructions", e.currentTarget.value)} rows={10} />
      </label>
      <fieldset>
        <legend>{t("createBot.skills")}</legend>
        {props.skills.length === 0 && <p class="muted">{t("createBot.noSkills")}</p>}
        <ul class="checkbox-list">
          {props.skills.map((s) => (
            <li>
              <label class="check">
                <input
                  type="checkbox"
                  checked={draft().skill_ids.includes(s.id)}
                  onChange={() => set("skill_ids", toggleId(draft().skill_ids, s.id))}
                />

                <span>
                  {s.name} <span class="muted">{s.description}</span>
                </span>
              </label>
            </li>
          ))}
        </ul>
      </fieldset>
      {warnings().map((w) => (
        <p class="warning-text" role="status">
          {t(w.key, w.params)}
        </p>
      ))}
      {notes().length > 0 && (
        <ul class="notes">
          {notes().map((key) => (
            <li class="muted">{t(key)}</li>
          ))}
        </ul>
      )}
      {error() && (
        <div class="error" role="alert">
          {error()}
        </div>
      )}

      {props.bot && (
        <section class="danger-zone">
          <h2>{t("botForm.deleteTitle")}</h2>
          <p class="muted">{t("botForm.deleteHint")}</p>
          <div>
            <button type="button" class="danger" disabled={busy()} onClick={() => void remove()}>
              {t("botForm.delete")}
            </button>
          </div>
        </section>
      )}
      <footer class="editor-footer actions">
        {props.onCancel && (
          <button type="button" onClick={props.onCancel}>
            {t("createBot.cancel")}
          </button>
        )}
        <button type="submit" class="primary" disabled={busy() || !draft().display_name.trim()}>
          {busy()
            ? t(props.bot ? "botForm.saving" : "createBot.creating")
            : t(props.bot ? "botForm.save" : "createBot.create")}
        </button>
      </footer>
    </form>
  );
}
