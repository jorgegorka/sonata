import { createEffect, onCleanup, onSettled, Show } from "solid-js";
import { createUniqueId, createSignal } from "solid-js";
import { t } from "./i18n";
import { open } from "@tauri-apps/plugin-dialog";
import {
  ofOtherProject,
  type Bot,
  type BotView,
  type DeliveryProblem,
  type DeliveryView,
  type Forge,
  type Project,
  type Provider,
  type ProviderStatus,
  type Workflow,
} from "../api";
import { EFFORT_LEVELS, PROVIDERS, effortOptions, modelPlaceholderKey } from "../botForm";
import {
  BOT_CHECKS,
  ROLES,
  adviceByJob,
  botUpdate,
  changedBots,
  checkLines,
  companyWarning,
  draftOf,
  editNotesOf,
  editOf,
  inputOf,
  stepsByWorkflow,
  stepsOfJob,
  targetOf,
  withBotEdits,
  withPackHelpers,
  withTool,
  type BotEdit,
  type DeliveryDraft,
  type StepDoer,
} from "../delivery";
import { errorMessage } from "../errors";
import { useProjectApi } from "./context";
import { availableProviders } from "../setup";
import { toggleId } from "../skills";
import { usesRoles, vendorName, vendorOf } from "../workflows";
import { Button, EditorSection, Field, Icon, PageHeader } from "./ui";
import { useEffortLevels } from "./useEffortLevels";
import { createFormGuard } from "./actions";

const FORGES: Forge[] = ["github", "gitlab"];
const GUIDE_FIELDS = ["startup", "shutdown", "sign_in", "journeys", "diagnostics", "documentation"];

interface Props {
  project: Project;
  /** The project's bots and workflows. */
  bots: BotView[];
  workflows: Workflow[];
  /** The coding tools on this computer; null until they are checked. */
  providers: ProviderStatus[] | null;
  /** The ids of the project's bots with open chats, which a new tool or model reaches. */
  chatting: string[];
  /** A bot whose tool or model Save changed, as it was saved. `update_bot` sends no `bot_updated` event, so the app
   * learns of it from here. */
  onBotSaved: (bot: Bot) => void;
  onBack: () => void;
  /** Opens a task of the project on its board. */
  onOpenTask: (taskId: string) => void;
}

/** How the project delivers code, set up once by whoever looks after the code: where it is, which workflows change
 * it, how to test it, which bots write, review and test it, and whether Sonata may open draft pull requests. Each
 * job shows its bot's coding tool and model, which Save keeps on that bot, and the steps it does. */
export default function DeliverySetup(props: Props) {
  const api = useProjectApi();
  const id = createUniqueId();
  const [view, setView] = createSignal<DeliveryView | null>(null);
  const [loadError, setLoadError] = createSignal<unknown>(null);
  const [draft, setDraft] = createSignal(() => draftOf(null, props.bots));
  const [baseline, setBaseline] = createSignal(draft());
  const [saved, setSaved] = createSignal(false);
  const [picking, setPicking] = createSignal(false);
  const [pickerError, setPickerError] = createSignal<unknown>(null);
  const [checkBusy, setCheckBusy] = createSignal(false);
  const [checkError, setCheckError] = createSignal<unknown>(null);
  /** The admin's unsaved tool and model of each bot they edited, by bot id: a bot chosen for two jobs is edited once. */
  const [botEdits, setBotEdits] = createSignal<Record<string, BotEdit>>({});
  const changed = () => changedBots(props.bots, draft().roles, botEdits());
  const dirty = () => JSON.stringify(draft()) !== JSON.stringify(baseline()) || changed().length > 0;
  const guard = createFormGuard(dirty, props.onBack);
  let mounted = true,
    reads = 0;
  onCleanup(() => {
    mounted = false;
  });
  /** Shows `next` and edits its settings from now on. On opening, with no role chosen yet, the form suggests the
   * Development pack's helpers: unsaved edits until Save, so the check waits for them. */
  function adopt(next: DeliveryView, opening = false) {
    const fresh = draftOf(next.settings, props.bots);
    setView(next);
    setBaseline(fresh);
    setDraft(opening ? withPackHelpers(fresh, props.bots) : fresh);
  }

  onSettled(() => {
    const read = ++reads;
    api
      .getDeliverySettings()
      .then((next) => {
        if (mounted && read === reads) adopt(next, true);
      })
      .catch((e) => {
        if (mounted) setLoadError(e);
      });
  });

  // The check task's result comes in when the task finishes: read the check again whenever tasks change meanwhile.
  const running = () => view()?.check.status === "checking";
  createEffect(running, (checking) => {
    if (!checking) return;
    let disposed = false;
    let stop: (() => void) | undefined;
    api
      .onUiEvent((event) => {
        if (event.type !== "work_items_changed" || ofOtherProject(event, props.project.id)) return;
        const read = ++reads;
        api
          .getDeliverySettings()
          .then((next) => {
            if (mounted && read === reads) setView(next);
          })
          .catch((e) => {
            if (mounted) setCheckError(e);
          });
      })
      .then((unlisten) => {
        if (disposed) unlisten();
        else stop = unlisten;
      })
      .catch((e) => {
        if (mounted) setCheckError(e);
      });
    return () => {
      disposed = true;
      stop?.();
    };
  });

  const edit = (change: Partial<DeliveryDraft>) => {
    setDraft((d) => ({ ...d, ...change }));
    setSaved(false);
  };
  const editBot = (bot: BotView, change: Partial<BotEdit>) => {
    setBotEdits((edits) => ({ ...edits, [bot.id]: { ...editOf(bot, edits), ...change } }));
    setSaved(false);
  };
  const ready = () => draft().repository !== "" && draft().base_branch.trim() !== "";

  async function chooseFolder() {
    if (picking()) return;
    setPicking(true);
    setPickerError(null);
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        defaultPath: draft().repository || props.project.default_directory || undefined,
      });
      if (mounted && typeof picked === "string") edit({ repository: picked });
    } catch (e) {
      if (mounted) setPickerError(e);
    } finally {
      if (mounted) setPicking(false);
    }
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (guard.locked() || !ready()) return;
    // The bots first, one at a time: one that fails stops the save, so the settings wait until every bot's tool and
    // model are kept. The bots saved before it stay saved.
    void guard.save(
      async () => {
        for (const bot of changed()) props.onBotSaved(await api.updateBot(bot.id, botUpdate(bot, botEdits()[bot.id])));
        return api.saveDeliverySettings(inputOf(draft(), props.workflows));
      },
      (next) => {
        reads++;
        adopt(next);
        setBotEdits({});
        setSaved(true);
      },
    );
  }

  /** Checks the saved setup; while the admin's changes are unsaved, there is nothing to check yet. */
  async function check() {
    if (checkBusy() || dirty()) return;
    setCheckBusy(true);
    setCheckError(null);
    try {
      const next = await api.checkDeliverySetup(t("deliverySetup.checkTaskTitle"));
      reads++;
      if (mounted) setView(next);
    } catch (e) {
      if (mounted) setCheckError(e);
    } finally {
      if (mounted) setCheckBusy(false);
    }
  }

  const word = (p: DeliveryProblem) => errorMessage(t, p);
  const company = (bot: Pick<BotView, "provider" | "model">) => {
    const vendor = vendorOf(bot.provider, bot.model);
    return vendor ? vendorName(vendor) : t("deliverySetup.companyUnknown");
  };
  /** The AI company and model of a step's bot; no model is its tool's default. */
  const companyAndModel = (bot: BotView) =>
    `${company(bot)} · ${bot.model ?? t("deliverySetup.defaultModel", { tool: t(`providers.${bot.provider}`) })}`;
  /** A bot's name, with its handle while another bot of the project has the same name. */
  const botName = (bot: BotView) =>
    props.bots.some((b) => b.id !== bot.id && b.display_name === bot.display_name)
      ? `${bot.display_name} (@${bot.handle})`
      : bot.display_name;
  const header = (
    <PageHeader
      title={t("deliverySetup.title")}
      description={`${props.project.name} · ${t("deliverySetup.intro")}`}
      actions={
        <Button variant="ghost" disabled={guard.locked()} onClick={() => void guard.requestClose()}>
          {t("deliverySetup.back")}
        </Button>
      }
    />
  );
  return (
    <Show
      when={view()}
      fallback={
        <div class="editor-page delivery-setup">
          {header}
          {loadError() != null && (
            <div class="error" role="alert">
              {errorMessage(t, loadError())}
            </div>
          )}
        </div>
      }
    >
      {(current) => form(current)}
    </Show>
  );
  function form(snapshot: () => DeliveryView) {
    // The bots as Save would keep them: the jobs' advice, companies and steps follow the admin's edits as they type.
    const edited = () => withBotEdits(props.bots, draft().roles, botEdits());
    const advice = () => adviceByJob(draft().roles, edited());
    const routes = () => stepsByWorkflow(props.workflows, draft().workflows, draft().roles, edited());
    const available = () => availableProviders(props.providers, PROVIDERS);
    const notes = () =>
      changed()
        .filter((b) => props.chatting.includes(b.id))
        .map((b) => ({ bot: b, keys: editNotesOf(b, botEdits()[b.id]) }));
    // The rules the saved setup broke since. Advice on the AI companies shows where it applies instead: by the jobs,
    // and by the steps.
    const problems = () => snapshot().problems.filter((p) => !companyWarning(p));
    const lines = () => checkLines(snapshot().check);
    // The forge whose sign-in the check looked at: the one saved, which the check reads.
    const forge = () => t(`deliverySetup.forge_${snapshot().settings?.publication?.forge ?? draft().forge}`);
    const taskId = () => snapshot().check.task_id;
    const mcpServers = () => snapshot().check.mcp_servers ?? [];
    const reporter = () => snapshot().check.reported_by;
    return (
      <form class="editor-page delivery-setup" onSubmit={submit} aria-busy={guard.busy() ? "true" : "false"}>
        {header}
        {problems().length > 0 && (
          <ul class="notes delivery-problems">
            {problems().map((p) => (
              <li class="error-text">{word(p)}</li>
            ))}
          </ul>
        )}
        <fieldset class="delivery-fields" disabled={guard.locked()}>
          <EditorSection title={t("deliverySetup.code")}>
            <div class="form-field">
              <span id={`${id}-repository`} class="field-label">
                {t("deliverySetup.repository")}
              </span>
              <div class="directory-control">
                <span class="path">{draft().repository || t("setup.projectNone")}</span>
                <Button
                  disabled={picking()}
                  aria-describedby={`${id}-repository ${id}-repository-hint`}
                  onClick={() => void chooseFolder()}
                >
                  <Icon name="folder" />
                  {t("deliverySetup.chooseFolder")}
                </Button>
              </div>
              <span id={`${id}-repository-hint`} class="field-hint muted">
                {t("deliverySetup.repositoryHint")}
              </span>
              {pickerError() != null && (
                <div class="error" role="alert">
                  {errorMessage(t, pickerError())}
                </div>
              )}
            </div>
            <Field label={t("deliverySetup.baseBranch")}>
              <input
                value={draft().base_branch}
                placeholder="main"
                spellcheck={false}
                onInput={(e) => edit({ base_branch: e.currentTarget.value })}
              />
            </Field>
            <Toggle
              label={t("deliverySetup.separateCopies")}
              hint={t("deliverySetup.separateCopiesHint")}
              checked={draft().separate_copies}
              onChange={(on) => edit({ separate_copies: on })}
            />
          </EditorSection>
          <EditorSection title={t("deliverySetup.workflows")}>
            <p class="muted">
              {t(props.workflows.length > 0 ? "deliverySetup.workflowsHint" : "deliverySetup.workflowsNone")}
            </p>
            {props.workflows.length > 0 && (
              <fieldset>
                <legend class="sr-only">{t("deliverySetup.workflows")}</legend>
                {/* A workflow with role steps works on the code with the bots chosen below, whether ticked or not. */}
                <ul class="checkbox-list">
                  {props.workflows.map((w) => {
                    const byRoles = usesRoles(w.def);
                    return (
                      <li>
                        <label class="check">
                          <input
                            type="checkbox"
                            checked={byRoles || draft().workflows.includes(w.id)}
                            disabled={byRoles}
                            onChange={() => edit({ workflows: toggleId(draft().workflows, w.id) })}
                          />
                          <span>{w.name}</span>
                          {byRoles && <span class="muted">{t("deliverySetup.usesRoles")}</span>}
                        </label>
                      </li>
                    );
                  })}
                </ul>
              </fieldset>
            )}
          </EditorSection>
          <EditorSection title={t("deliverySetup.tests")}>
            <Field label={t("deliverySetup.testCommand")}>
              <input
                value={draft().test_command}
                placeholder="npm test"
                spellcheck={false}
                onInput={(e) => edit({ test_command: e.currentTarget.value })}
              />
            </Field>
            <Field label={t("deliverySetup.testEnvironment")} hint={t("deliverySetup.testEnvironmentHint")}>
              <textarea
                rows={4}
                value={draft().test_environment}
                onInput={(e) => edit({ test_environment: e.currentTarget.value })}
              />
            </Field>
            <details open={Object.keys(draft().qa_guide ?? {}).length > 0}>
              <summary>{t("deliverySetup.guide")}</summary>
              <p class="muted">{t("deliverySetup.guideHint")}</p>
              {GUIDE_FIELDS.map((key) => (
                <Field label={t(`deliverySetup.item_${key}`)}>
                  <textarea
                    rows={2}
                    autocomplete="off"
                    value={draft().qa_guide?.[key] ?? ""}
                    onInput={(e) => edit({ qa_guide: { ...draft().qa_guide, [key]: e.currentTarget.value } })}
                  />
                </Field>
              ))}
            </details>
            <Toggle
              label={t("deliverySetup.browserQa")}
              checked={draft().browser_qa}
              onChange={(on) => edit({ browser_qa: on })}
            />
            <Toggle
              label={t("deliverySetup.allowNoReview")}
              hint={t("deliverySetup.allowNoReviewHint")}
              checked={draft().allow_no_review}
              onChange={(on) => edit({ allow_no_review: on })}
            />
          </EditorSection>
          <EditorSection title={t("deliverySetup.bots")}>
            <p class="muted">
              {t("deliverySetup.rolesHint")} {t("deliverySetup.toolHint")} {t("deliverySetup.effortHint")}
            </p>
            <div class="delivery-jobs">
              <div class="delivery-jobs-head">
                <span>{t("deliverySetup.job")}</span>
                <span>{t("deliverySetup.bot")}</span>
                <span id={`${id}-tool`}>{t("deliverySetup.tool")}</span>
                <span id={`${id}-model`}>{t("deliverySetup.model")}</span>
                <span id={`${id}-effort`}>{t("deliverySetup.effort")}</span>
                <span>{t("deliverySetup.company")}</span>
              </div>
              {ROLES.map((role) => {
                const bot = props.bots.find((b) => b.id === draft().roles[role]);
                const botEdit = () => bot && editOf(bot, botEdits());
                const steps = stepsOfJob(role, props.workflows);
                const labelled = (column: string) => `${id}-${role} ${id}-${column}`;
                return (
                  <div class="delivery-job">
                    <label>
                      <span id={`${id}-${role}`} class="field-label delivery-job-name">
                        {t(`deliverySetup.${role}`)}
                      </span>
                      <select
                        value={draft().roles[role]}
                        aria-describedby={`${id}-${role}-does`}
                        onChange={(e) => edit({ roles: { ...draft().roles, [role]: e.currentTarget.value } })}
                      >
                        <option value="">{t("deliverySetup.roleNone")}</option>
                        {props.bots.map((b) => (
                          <option value={b.id}>{botName(b)}</option>
                        ))}
                      </select>
                    </label>
                    {bot && botEdit() ? (
                      <BotControls
                        bot={bot}
                        edit={botEdit()!}
                        available={available()}
                        labelled={labelled}
                        company={company(botEdit()!)}
                        onEdit={(change) => editBot(bot, change)}
                      />
                    ) : (
                      <span class="delivery-job-none muted">{t("deliverySetup.noBot")}</span>
                    )}
                    <p id={`${id}-${role}-does`} class="delivery-does muted">
                      {steps.length > 0
                        ? t("deliverySetup.does", { steps: steps.join(", ") })
                        : t("deliverySetup.doesNothing")}
                    </p>
                    <div class="delivery-roles-problems">
                      {advice()[role].map((p) => (
                        <p class="warning-text" role="status">
                          {word(p)}
                        </p>
                      ))}
                    </div>
                  </div>
                );
              })}
            </div>
            {notes().length > 0 && (
              <ul class="notes delivery-bot-notes">
                {notes().map(({ bot, keys }) => (
                  <li class="muted">
                    {t("deliverySetup.botNotes", { bot: bot.display_name, notes: keys.map((key) => t(key)).join(" ") })}
                  </li>
                ))}
              </ul>
            )}
            {routes().length > 0 && (
              <details class="delivery-by-workflow">
                <summary>{t("deliverySetup.stepsByWorkflow")}</summary>
                {routes().map((w) => (
                  <section class="delivery-route" aria-labelledby={`${id}-route-${w.id}`}>
                    <h3 id={`${id}-route-${w.id}`}>{w.name}</h3>
                    <ul>
                      {w.steps.map((s) => (
                        <li class="delivery-route-step">
                          <span class="delivery-advice-mark warning-text" aria-hidden="true">
                            {s.advice.length > 0 ? "!" : ""}
                          </span>
                          <span class="delivery-route-name">{s.name}</span>
                          <StepWho doer={s.doer} />
                          <span class="delivery-route-model muted">
                            {s.doer.kind !== "approval" && s.doer.bot ? companyAndModel(s.doer.bot) : ""}
                          </span>
                          {s.advice.map((p) => (
                            <span class="delivery-route-advice warning-text">{word(p)}</span>
                          ))}
                        </li>
                      ))}
                    </ul>
                  </section>
                ))}
              </details>
            )}
          </EditorSection>
          <EditorSection title={t("deliverySetup.publication")}>
            <Toggle
              label={t("deliverySetup.publicationAllow")}
              hint={`${t("deliverySetup.draftsOnly")} ${t("deliverySetup.publicationLater")}`}
              checked={draft().publish}
              onChange={(on) => edit({ publish: on })}
            />
            {draft().publish && (
              <div class="delivery-grid">
                <Field label={t("deliverySetup.forge")}>
                  <select value={draft().forge} onChange={(e) => edit({ forge: e.currentTarget.value as Forge })}>
                    {FORGES.map((forge) => (
                      <option value={forge}>{t(`deliverySetup.forge_${forge}`)}</option>
                    ))}
                  </select>
                </Field>
                <Field label={t("deliverySetup.remote")}>
                  <input
                    value={draft().remote}
                    spellcheck={false}
                    onInput={(e) => edit({ remote: e.currentTarget.value })}
                  />
                </Field>
                <Field label={t("deliverySetup.target")}>
                  <input
                    value={targetOf(draft())}
                    spellcheck={false}
                    onInput={(e) => edit({ target: e.currentTarget.value })}
                  />
                </Field>
              </div>
            )}
          </EditorSection>
        </fieldset>
        <EditorSection title={t("deliverySetup.check")}>
          <div class="checks delivery-check">
            <div class="delivery-check-head">
              <Button
                disabled={checkBusy() || dirty()}
                aria-busy={checkBusy() ? "true" : "false"}
                aria-describedby={dirty() ? `${id}-save-first` : undefined}
                onClick={() => void check()}
              >
                {t(checkBusy() ? "deliverySetup.checking" : "deliverySetup.check")}
              </Button>
              {dirty() && (
                <span id={`${id}-save-first`} class="muted">
                  {t("deliverySetup.saveFirst")}
                </span>
              )}
              <p class={`delivery-check-status ${snapshot().check.status}`} role="status">
                {t(`deliverySetup.status_${snapshot().check.status}`)}
              </p>
            </div>
            {checkError() != null && (
              <div class="error" role="alert">
                {errorMessage(t, checkError())}
              </div>
            )}
            <Show when={snapshot().check.checked_at}>
              {(date) => <time datetime={date()}>{new Date(date()).toLocaleString()}</time>}
            </Show>
            {lines().length > 0 && (
              <ul>
                {lines().map((line) => (
                  <li class={`check-row ${line.result}`}>
                    <strong>{t(`deliverySetup.item_${line.name}`, { forge: forge() })}</strong>
                    <span>
                      {t(line.missing && line.name !== "tests"
                        ? "deliverySetup.unverified"
                        : line.result === "running" ? "deliverySetup.running" : `deliverySetup.result_${line.result}`)}
                    </span>
                    {line.problems.map((p) => (
                      <span class={`delivery-detail ${companyWarning(p) ? "warning-text" : "error-text"}`}>
                        {word(p)}
                      </span>
                    ))}
                    {/* Tests that run and already fail are a notice: deliveries may pass while these still fail. */}
                    {line.result === "already_failing" && (
                      <span class="delivery-detail delivery-notice">{t("deliverySetup.alreadyFailing")}</span>
                    )}
                    {/* What the bot found is its own words: quoted under its handle, never as part of Sonata's. Git's words, and
                 Sonata's own, are the rest's details. */}
                    {line.detail?.trim() &&
                      (BOT_CHECKS.includes(line.name) || line.name in (draft().qa_guide ?? {}) ? (
                        <figure class="delivery-detail delivery-reported">
                          <figcaption>
                            {reporter()
                              ? t("deliverySetup.reportedBy", { bot: reporter() })
                              : t("deliverySetup.reportedByBot")}
                          </figcaption>
                          <blockquote>{line.detail.trim()}</blockquote>
                        </figure>
                      ) : (
                        <span class="delivery-detail muted">{line.detail}</span>
                      ))}
                    {line.missing && <span class="delivery-detail muted">{t("deliverySetup.notReported")}</span>}
                  </li>
                ))}
              </ul>
            )}
            {/* The user's own MCP servers are a notice: the bots start with them, and Sonata can't turn them off. */}
            {mcpServers().length > 0 && (
              <p class="delivery-mcp-servers muted">
                {t("deliverySetup.mcpServers", {
                  names: mcpServers()
                    .map((s) => t("deliverySetup.mcpServer", { name: s.name, provider: t(`providers.${s.provider}`) }))
                    .join(", "),
                })}
              </p>
            )}
            {taskId() && (
              <div>
                <button type="button" class="link-button" onClick={() => props.onOpenTask(taskId()!)}>
                  {t("deliverySetup.checkOpenTask")}
                </button>
              </div>
            )}
          </div>
        </EditorSection>
        <footer class="editor-footer delivery-footer">
          {guard.error() && (
            <div class="error" role="alert">
              {guard.error()}
            </div>
          )}
          <div class="actions">
            {saved() && (
              <span class="muted" role="status">
                {t("deliverySetup.saved")}
              </span>
            )}
            <Button type="submit" variant="primary" disabled={guard.locked() || !ready()}>
              {t(guard.busy() ? "botForm.saving" : "deliverySetup.save")}
            </Button>
          </div>
          <p class="muted">{t("deliverySetup.saveNote")}</p>
        </footer>
      </form>
    );
  }
}

/** A job's bot's coding tool, model and effort, edited in place, and the AI company they give it. As in the bot
 * editor, a tool that isn't installed can't be chosen, unless the bot uses it already. A new tool starts at its default
 * model, and at Default effort unless its CLI takes the one chosen (`withTool`). The effort offers the levels the tool
 * and model take (`useEffortLevels`); a tool with no effort setting shows none. */
function BotControls(props: {
  bot: BotView;
  edit: BotEdit;
  available: Provider[];
  labelled: (column: string) => string;
  company: string;
  onEdit: (change: Partial<BotEdit>) => void;
}) {
  const selectable = (p: Provider) => props.available.includes(p) || p === props.bot.provider;
  const tools = PROVIDERS.includes(props.bot.provider) ? PROVIDERS : [...PROVIDERS, props.bot.provider];
  const hasEffort = () => (EFFORT_LEVELS[props.edit.provider] ?? []).length > 0;
  const effort = useEffortLevels(
    () => props.edit.provider,
    () => props.edit.model,
  );
  const levels = () => effortOptions(effort(), props.edit.effort);
  let select: HTMLSelectElement | undefined;
  createEffect(
    () => [levels(), props.edit.effort] as const,
    ([, value]) => {
      if (select) select.value = value;
    },
  );
  return (
    <>
      <select
        class="delivery-tool"
        aria-labelledby={props.labelled("tool")}
        value={props.edit.provider}
        onChange={(e) => props.onEdit(withTool(props.bot, props.edit, e.currentTarget.value as Provider))}
      >
        {tools.map((p) => (
          <option value={p} disabled={!selectable(p)}>
            {selectable(p) ? t(`providers.${p}`) : t("createBot.notInstalled", { name: t(`providers.${p}`) })}
          </option>
        ))}
      </select>
      {/* The column is narrow: a short placeholder, with the bot form's full hint on hover. */}
      <input
        class="delivery-model"
        aria-labelledby={props.labelled("model")}
        value={props.edit.model}
        spellcheck={false}
        placeholder={props.edit.provider === "opencode" ? "provider/model" : t("createBot.effortDefault")}
        title={t(modelPlaceholderKey(props.edit.provider))}
        onInput={(e) => props.onEdit({ model: e.currentTarget.value })}
      />
      {hasEffort() ? (
        <select
          ref={(el) => {
            select = el;
          }}
          class="delivery-effort"
          aria-labelledby={props.labelled("effort")}
          value={props.edit.effort}
          onChange={(e) => props.onEdit({ effort: e.currentTarget.value })}
        >
          <option value="">{t("createBot.effortDefault")}</option>
          {levels().map((level) => (
            <option value={level}>{level}</option>
          ))}
        </select>
      ) : (
        <span class="delivery-effort" />
      )}
      <span class="delivery-company">{props.company}</span>
    </>
  );
}

/** Who does a step: the user, or its bot with the job it does the step for, or as the workflow names it. */
function StepWho(props: { doer: StepDoer<BotView> }) {
  function label(doer: StepDoer<BotView>) {
    if (doer.kind === "approval") return t("deliverySetup.youApprove");
    const how = doer.kind === "job" ? t(`deliverySetup.${doer.role}`) : doer.bot && t("deliverySetup.setInWorkflow");
    return (
      <>
        {doer.bot?.display_name ?? t("deliverySetup.noBot")}
        {how && (
          <>
            {" "}
            <span class="muted">{how}</span>
          </>
        )}
      </>
    );
  }
  return <span class="delivery-route-who">{label(props.doer)}</span>;
}

/** A checkbox, with what it means below it. */
function Toggle(props: { label: string; hint?: string; checked: boolean; onChange: (on: boolean) => void }) {
  const id = createUniqueId();
  return (
    <div class="delivery-toggle">
      <label class="check">
        <input
          type="checkbox"
          checked={props.checked}
          aria-describedby={props.hint ? `${id}-hint` : undefined}
          onChange={(e) => props.onChange(e.currentTarget.checked)}
        />
        <span>{props.label}</span>
      </label>
      {props.hint && (
        <span id={`${id}-hint`} class="field-hint muted">
          {props.hint}
        </span>
      )}
    </div>
  );
}
