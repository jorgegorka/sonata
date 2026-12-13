import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { open } from "@tauri-apps/plugin-dialog";
import { ofOtherProject, type Bot, type BotView, type DeliveryProblem, type DeliveryView, type Forge, type Project, type Provider, type ProviderStatus, type Workflow } from "../api";
import { EFFORT_LEVELS, PROVIDERS, effortOptions, modelPlaceholderKey } from "../botForm";
import {
  BOT_CHECKS, ROLES, adviceByJob, botUpdate, changedBots, checkLines, companyWarning, draftOf, editNotesOf, editOf, inputOf,
  stepsByWorkflow, stepsOfJob, targetOf, withBotEdits, withPackHelpers, withTool, type BotEdit, type DeliveryDraft, type StepDoer,
} from "../delivery";
import { errorMessage } from "../errors";
import { useProjectApi } from "../projectContext";
import { availableProviders } from "../setup";
import { toggleId } from "../skills";
import { usesRoles, vendorName, vendorOf } from "../workflows";
import { Button, EditorSection, Field, Icon, PageHeader } from "./ui";
import { useEffortLevels } from "./useEffortLevels";
import { useFormGuard } from "./useFormGuard";

const FORGES: Forge[] = ["github", "gitlab"];
const problemKey = (p: { code: string; params: Record<string, string> }) => `${p.code}:${JSON.stringify(p.params)}`;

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
export default function DeliverySetup({ project, bots, workflows, providers, chatting, onBotSaved, onBack, onOpenTask }: Props) {
  const { t } = useTranslation();
  const api = useProjectApi();
  const id = useId();
  const [view, setView] = useState<DeliveryView | null>(null);
  const [loadError, setLoadError] = useState<unknown>(null);
  const [draft, setDraft] = useState(() => draftOf(null, bots));
  const [baseline, setBaseline] = useState(draft);
  const [saved, setSaved] = useState(false);
  const [picking, setPicking] = useState(false);
  const [pickerError, setPickerError] = useState<unknown>(null);
  const [checkBusy, setCheckBusy] = useState(false);
  const [checkError, setCheckError] = useState<unknown>(null);
  /** The admin's unsaved tool and model of each bot they edited, by bot id: a bot chosen for two jobs is edited once. */
  const [botEdits, setBotEdits] = useState<Record<string, BotEdit>>({});
  const changed = changedBots(bots, draft.roles, botEdits);
  const dirty = JSON.stringify(draft) !== JSON.stringify(baseline) || changed.length > 0;
  const guard = useFormGuard(dirty, onBack);
  const mounted = useRef(true);
  /** Counts the reads of the view, so that an older read never replaces a newer view. */
  const reads = useRef(0);
  const botsRef = useRef(bots);
  botsRef.current = bots;
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);

  /** Shows `next` and edits its settings from now on. On opening, with no role chosen yet, the form suggests the
   * Development pack's helpers: unsaved edits until Save, so the check waits for them. */
  function adopt(next: DeliveryView, opening = false) {
    const fresh = draftOf(next.settings, botsRef.current);
    setView(next); setBaseline(fresh); setDraft(opening ? withPackHelpers(fresh, botsRef.current) : fresh);
  }

  useEffect(() => {
    const read = ++reads.current;
    api.getDeliverySettings()
      .then((next) => { if (mounted.current && read === reads.current) adopt(next, true); })
      .catch((e) => { if (mounted.current) setLoadError(e); });
  }, [api]);

  // The check task's result comes in when the task finishes: read the check again whenever tasks change meanwhile.
  const running = view?.check.status === "checking";
  useEffect(() => {
    if (!running) return;
    let disposed = false;
    let stop: (() => void) | undefined;
    api.onUiEvent((event) => {
      if (event.type !== "work_items_changed" || ofOtherProject(event, project.id)) return;
      const read = ++reads.current;
      api.getDeliverySettings()
        .then((next) => { if (mounted.current && read === reads.current) setView(next); })
        .catch((e) => { if (mounted.current) setCheckError(e); });
    }).then((unlisten) => { if (disposed) unlisten(); else stop = unlisten; })
      .catch((e) => { if (mounted.current) setCheckError(e); });
    return () => { disposed = true; stop?.(); };
  }, [api, running, project.id]);

  const edit = (change: Partial<DeliveryDraft>) => { setDraft((d) => ({ ...d, ...change })); setSaved(false); };
  const editBot = (bot: BotView, change: Partial<BotEdit>) => {
    setBotEdits((edits) => ({ ...edits, [bot.id]: { ...editOf(bot, edits), ...change } })); setSaved(false);
  };
  const ready = draft.repository !== "" && draft.base_branch.trim() !== "";

  async function chooseFolder() {
    if (picking) return;
    setPicking(true); setPickerError(null);
    try {
      const picked = await open({ directory: true, multiple: false, defaultPath: draft.repository || project.default_directory || undefined });
      if (mounted.current && typeof picked === "string") edit({ repository: picked });
    } catch (e) { if (mounted.current) setPickerError(e); }
    finally { if (mounted.current) setPicking(false); }
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    if (guard.locked || !ready) return;
    // The bots first, one at a time: one that fails stops the save, so the settings wait until every bot's tool and
    // model are kept. The bots saved before it stay saved.
    void guard.save(async () => {
      for (const bot of changed) onBotSaved(await api.updateBot(bot.id, botUpdate(bot, botEdits[bot.id])));
      return api.saveDeliverySettings(inputOf(draft, workflows));
    }, (next) => {
      reads.current++;
      adopt(next);
      setBotEdits({});
      setSaved(true);
    });
  }

  /** Checks the saved setup; while the admin's changes are unsaved, there is nothing to check yet. */
  async function check() {
    if (checkBusy || dirty) return;
    setCheckBusy(true); setCheckError(null);
    try {
      const next = await api.checkDeliverySetup(t("deliverySetup.checkTaskTitle"));
      reads.current++;
      if (mounted.current) setView(next);
    } catch (e) { if (mounted.current) setCheckError(e); }
    finally { if (mounted.current) setCheckBusy(false); }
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
    bots.some((b) => b.id !== bot.id && b.display_name === bot.display_name) ? `${bot.display_name} (@${bot.handle})` : bot.display_name;
  const header = <PageHeader title={t("deliverySetup.title")} description={`${project.name} · ${t("deliverySetup.intro")}`}
    actions={<Button variant="ghost" disabled={guard.locked} onClick={() => void guard.requestClose()}>{t("deliverySetup.back")}</Button>} />;
  if (!view) {
    return <div className="editor-page delivery-setup">
      {header}
      {loadError != null && <div className="error" role="alert">{errorMessage(t, loadError)}</div>}
    </div>;
  }

  // The bots as Save would keep them: the jobs' advice, companies and steps follow the admin's edits as they type.
  const edited = withBotEdits(bots, draft.roles, botEdits);
  const advice = adviceByJob(draft.roles, edited);
  const routes = stepsByWorkflow(workflows, draft.workflows, draft.roles, edited);
  const available = availableProviders(providers, PROVIDERS);
  const notes = changed.filter((b) => chatting.includes(b.id)).map((b) => ({ bot: b, keys: editNotesOf(b, botEdits[b.id]) }));
  // The rules the saved setup broke since. Advice on the AI companies shows where it applies instead: by the jobs,
  // and by the steps.
  const problems = view.problems.filter((p) => !companyWarning(p));
  const lines = checkLines(view.check);
  // The forge whose sign-in the check looked at: the one saved, which the check reads.
  const forge = t(`deliverySetup.forge_${view.settings?.publication?.forge ?? draft.forge}`);
  const taskId = view.check.task_id;
  const mcpServers = view.check.mcp_servers ?? [];
  const reporter = view.check.reported_by;
  return <form className="editor-page delivery-setup" onSubmit={submit} aria-busy={guard.busy}>
    {header}
    {problems.length > 0 && <ul className="notes delivery-problems">
      {problems.map((p) => <li key={problemKey(p)} className="error-text">{word(p)}</li>)}
    </ul>}
    <fieldset className="delivery-fields" disabled={guard.locked}>
      <EditorSection title={t("deliverySetup.code")}>
        <div className="form-field">
          <span id={`${id}-repository`} className="field-label">{t("deliverySetup.repository")}</span>
          <div className="directory-control">
            <span className="path">{draft.repository || t("setup.projectNone")}</span>
            <Button disabled={picking} aria-describedby={`${id}-repository ${id}-repository-hint`} onClick={() => void chooseFolder()}>
              <Icon name="folder" />{t("deliverySetup.chooseFolder")}
            </Button>
          </div>
          <span id={`${id}-repository-hint`} className="field-hint muted">{t("deliverySetup.repositoryHint")}</span>
          {pickerError != null && <div className="error" role="alert">{errorMessage(t, pickerError)}</div>}
        </div>
        <Field label={t("deliverySetup.baseBranch")}>
          <input value={draft.base_branch} placeholder="main" spellCheck={false} onChange={(e) => edit({ base_branch: e.target.value })} />
        </Field>
        <Toggle label={t("deliverySetup.separateCopies")} hint={t("deliverySetup.separateCopiesHint")}
          checked={draft.separate_copies} onChange={(on) => edit({ separate_copies: on })} />
      </EditorSection>
      <EditorSection title={t("deliverySetup.workflows")}>
        <p className="muted">{t(workflows.length > 0 ? "deliverySetup.workflowsHint" : "deliverySetup.workflowsNone")}</p>
        {workflows.length > 0 && <fieldset>
          <legend className="sr-only">{t("deliverySetup.workflows")}</legend>
          {/* A workflow with role steps works on the code with the bots chosen below, whether ticked or not. */}
          <ul className="checkbox-list">{workflows.map((w) => { const byRoles = usesRoles(w.def); return <li key={w.id}>
            <label className="check">
              <input type="checkbox" checked={byRoles || draft.workflows.includes(w.id)} disabled={byRoles}
                onChange={() => edit({ workflows: toggleId(draft.workflows, w.id) })} />
              <span>{w.name}</span>
              {byRoles && <span className="muted">{t("deliverySetup.usesRoles")}</span>}
            </label>
          </li>; })}</ul>
        </fieldset>}
      </EditorSection>
      <EditorSection title={t("deliverySetup.tests")}>
        <Field label={t("deliverySetup.testCommand")}>
          <input value={draft.test_command} placeholder="npm test" spellCheck={false} onChange={(e) => edit({ test_command: e.target.value })} />
        </Field>
        <Field label={t("deliverySetup.testEnvironment")} hint={t("deliverySetup.testEnvironmentHint")}>
          <textarea rows={4} value={draft.test_environment} onChange={(e) => edit({ test_environment: e.target.value })} />
        </Field>
        <details open={!!draft.qa_guide && Object.keys(draft.qa_guide).length > 0}>
          <summary>{t("deliverySetup.guide")}</summary>
          <p className="muted">{t("deliverySetup.guideHint")}</p>
          {["startup","shutdown","sign_in","journeys","diagnostics","documentation"].map(key =>
            <Field key={key} label={t("deliverySetup.item_"+key)}>
              <textarea rows={2} autoComplete="off" value={draft.qa_guide?.[key] ?? ""} onChange={e => edit({qa_guide:{...draft.qa_guide,[key]:e.target.value}})} />
            </Field>)}
        </details>
        <Toggle label={t("deliverySetup.browserQa")} checked={draft.browser_qa} onChange={(on) => edit({ browser_qa: on })} />
        <Toggle label={t("deliverySetup.allowNoReview")} hint={t("deliverySetup.allowNoReviewHint")} checked={draft.allow_no_review}
          onChange={(on) => edit({ allow_no_review: on })} />
      </EditorSection>
      <EditorSection title={t("deliverySetup.bots")}>
        <p className="muted">{t("deliverySetup.rolesHint")} {t("deliverySetup.toolHint")} {t("deliverySetup.effortHint")}</p>
        <div className="delivery-jobs">
          <div className="delivery-jobs-head">
            <span>{t("deliverySetup.job")}</span>
            <span>{t("deliverySetup.bot")}</span>
            <span id={`${id}-tool`}>{t("deliverySetup.tool")}</span>
            <span id={`${id}-model`}>{t("deliverySetup.model")}</span>
            <span id={`${id}-effort`}>{t("deliverySetup.effort")}</span>
            <span>{t("deliverySetup.company")}</span>
          </div>
          {ROLES.map((role) => {
            const bot = bots.find((b) => b.id === draft.roles[role]);
            const botEdit = bot && editOf(bot, botEdits);
            const steps = stepsOfJob(role, workflows);
            const labelled = (column: string) => `${id}-${role} ${id}-${column}`;
            return <div key={role} className="delivery-job">
              <label>
                <span id={`${id}-${role}`} className="field-label delivery-job-name">{t(`deliverySetup.${role}`)}</span>
                <select value={draft.roles[role]} aria-describedby={`${id}-${role}-does`}
                  onChange={(e) => edit({ roles: { ...draft.roles, [role]: e.target.value } })}>
                  <option value="">{t("deliverySetup.roleNone")}</option>
                  {bots.map((b) => <option key={b.id} value={b.id}>{botName(b)}</option>)}
                </select>
              </label>
              {bot && botEdit ? <BotControls bot={bot} edit={botEdit} available={available} labelled={labelled}
                company={company(botEdit)} onEdit={(change) => editBot(bot, change)} />
                : <span className="delivery-job-none muted">{t("deliverySetup.noBot")}</span>}
              <p id={`${id}-${role}-does`} className="delivery-does muted">
                {steps.length > 0 ? t("deliverySetup.does", { steps: steps.join(", ") }) : t("deliverySetup.doesNothing")}
              </p>
              <div className="delivery-roles-problems">
                {advice[role].map((p) => <p key={problemKey(p)} className="warning-text" role="status">{word(p)}</p>)}
              </div>
            </div>;
          })}
        </div>
        {notes.length > 0 && <ul className="notes delivery-bot-notes">{notes.map(({ bot, keys }) => <li key={bot.id} className="muted">
          {t("deliverySetup.botNotes", { bot: bot.display_name, notes: keys.map((key) => t(key)).join(" ") })}
        </li>)}</ul>}
        {routes.length > 0 && <details className="delivery-by-workflow">
          <summary>{t("deliverySetup.stepsByWorkflow")}</summary>
          {routes.map((w) => <section key={w.id} className="delivery-route" aria-labelledby={`${id}-route-${w.id}`}>
            <h3 id={`${id}-route-${w.id}`}>{w.name}</h3>
            <ul>{w.steps.map((s) => <li key={s.id} className="delivery-route-step">
              <span className="delivery-advice-mark warning-text" aria-hidden="true">{s.advice.length > 0 ? "!" : ""}</span>
              <span className="delivery-route-name">{s.name}</span>
              <StepWho doer={s.doer} />
              <span className="delivery-route-model muted">{s.doer.kind !== "approval" && s.doer.bot ? companyAndModel(s.doer.bot) : ""}</span>
              {s.advice.map((p) => <span key={problemKey(p)} className="delivery-route-advice warning-text">{word(p)}</span>)}
            </li>)}</ul>
          </section>)}
        </details>}
      </EditorSection>
      <EditorSection title={t("deliverySetup.publication")}>
        <Toggle label={t("deliverySetup.publicationAllow")} hint={`${t("deliverySetup.draftsOnly")} ${t("deliverySetup.publicationLater")}`}
          checked={draft.publish} onChange={(on) => edit({ publish: on })} />
        {draft.publish && <div className="delivery-grid">
          <Field label={t("deliverySetup.forge")}>
            <select value={draft.forge} onChange={(e) => edit({ forge: e.target.value as Forge })}>
              {FORGES.map((forge) => <option key={forge} value={forge}>{t(`deliverySetup.forge_${forge}`)}</option>)}
            </select>
          </Field>
          <Field label={t("deliverySetup.remote")}>
            <input value={draft.remote} spellCheck={false} onChange={(e) => edit({ remote: e.target.value })} />
          </Field>
          <Field label={t("deliverySetup.target")}>
            <input value={targetOf(draft)} spellCheck={false} onChange={(e) => edit({ target: e.target.value })} />
          </Field>
        </div>}
      </EditorSection>
    </fieldset>
    <EditorSection title={t("deliverySetup.check")}>
      <div className="checks delivery-check">
        <div className="delivery-check-head">
          <Button disabled={checkBusy || dirty} aria-busy={checkBusy} aria-describedby={dirty ? `${id}-save-first` : undefined}
            onClick={() => void check()}>
            {t(checkBusy ? "deliverySetup.checking" : "deliverySetup.check")}
          </Button>
          {dirty && <span id={`${id}-save-first`} className="muted">{t("deliverySetup.saveFirst")}</span>}
          <p className={`delivery-check-status ${view.check.status}`} role="status">{t(`deliverySetup.status_${view.check.status}`)}</p>
        </div>
        {checkError != null && <div className="error" role="alert">{errorMessage(t, checkError)}</div>}
        {view.check.checked_at && <time dateTime={view.check.checked_at}>{new Date(view.check.checked_at).toLocaleString()}</time>}
        {lines.length > 0 && <ul>{lines.map((line) => <li key={line.name} className={`check-row ${line.result}`}>
          <strong>{t(`deliverySetup.item_${line.name}`, { forge })}</strong>
          <span>{t(line.missing && line.name !== "tests" ? "deliverySetup.unverified" : line.result === "running" ? "deliverySetup.running" : `deliverySetup.result_${line.result}`)}</span>
          {line.problems.map((p) => <span key={problemKey(p)} className={`delivery-detail ${companyWarning(p) ? "warning-text" : "error-text"}`}>{word(p)}</span>)}
          {/* Tests that run and already fail are a notice: deliveries may pass while these still fail. */}
          {line.result === "already_failing" && <span className="delivery-detail delivery-notice">{t("deliverySetup.alreadyFailing")}</span>}
          {/* What the bot found is its own words: quoted under its handle, never as part of Sonata's. Git's words, and
              Sonata's own, are the rest's details. */}
          {line.detail?.trim() && ((BOT_CHECKS.includes(line.name) || line.name in (draft.qa_guide ?? {})) ? <figure className="delivery-detail delivery-reported">
            <figcaption>{reporter ? t("deliverySetup.reportedBy", { bot: reporter }) : t("deliverySetup.reportedByBot")}</figcaption>
            <blockquote>{line.detail.trim()}</blockquote>
          </figure> : <span className="delivery-detail muted">{line.detail}</span>)}
          {line.missing && <span className="delivery-detail muted">{t("deliverySetup.notReported")}</span>}
        </li>)}</ul>}
        {/* The user's own MCP servers are a notice: the bots start with them, and Sonata can't turn them off. */}
        {mcpServers.length > 0 && <p className="delivery-mcp-servers muted">{t("deliverySetup.mcpServers", {
          names: mcpServers.map((s) => t("deliverySetup.mcpServer", { name: s.name, provider: t(`providers.${s.provider}`) })).join(", "),
        })}</p>}
        {taskId && <div><button type="button" className="link-button" onClick={() => onOpenTask(taskId)}>{t("deliverySetup.checkOpenTask")}</button></div>}
      </div>
    </EditorSection>
    <footer className="editor-footer delivery-footer">
      {guard.error && <div className="error" role="alert">{guard.error}</div>}
      <div className="actions">
        {saved && <span className="muted" role="status">{t("deliverySetup.saved")}</span>}
        <Button type="submit" variant="primary" disabled={guard.locked || !ready}>{t(guard.busy ? "botForm.saving" : "deliverySetup.save")}</Button>
      </div>
      <p className="muted">{t("deliverySetup.saveNote")}</p>
    </footer>
  </form>;
}

/** A job's bot's coding tool, model and effort, edited in place, and the AI company they give it. As in the bot
 * editor, a tool that isn't installed can't be chosen, unless the bot uses it already. A new tool starts at its default
 * model, and at Default effort unless its CLI takes the one chosen (`withTool`). The effort offers the levels the tool
 * and model take (`useEffortLevels`); a tool with no effort setting shows none. */
function BotControls({ bot, edit, available, labelled, company, onEdit }: {
  bot: BotView; edit: BotEdit; available: Provider[]; labelled: (column: string) => string; company: string;
  onEdit: (change: Partial<BotEdit>) => void;
}) {
  const { t } = useTranslation();
  const selectable = (p: Provider) => available.includes(p) || p === bot.provider;
  const tools = PROVIDERS.includes(bot.provider) ? PROVIDERS : [...PROVIDERS, bot.provider];
  const hasEffort = (EFFORT_LEVELS[edit.provider] ?? []).length > 0;
  const levels = effortOptions(useEffortLevels(edit.provider, edit.model), edit.effort);
  return <>
    <select className="delivery-tool" aria-labelledby={labelled("tool")} value={edit.provider}
      onChange={(e) => onEdit(withTool(bot, edit, e.target.value as Provider))}>
      {tools.map((p) => <option key={p} value={p} disabled={!selectable(p)}>
        {selectable(p) ? t(`providers.${p}`) : t("createBot.notInstalled", { name: t(`providers.${p}`) })}
      </option>)}
    </select>
    {/* The column is narrow: a short placeholder, with the bot form's full hint on hover. */}
    <input className="delivery-model" aria-labelledby={labelled("model")} value={edit.model} spellCheck={false}
      placeholder={edit.provider === "opencode" ? "provider/model" : t("createBot.effortDefault")}
      title={t(modelPlaceholderKey(edit.provider))} onChange={(e) => onEdit({ model: e.target.value })} />
    {hasEffort
      ? <select className="delivery-effort" aria-labelledby={labelled("effort")} value={edit.effort}
        onChange={(e) => onEdit({ effort: e.target.value })}>
        <option value="">{t("createBot.effortDefault")}</option>
        {levels.map((level) => <option key={level} value={level}>{level}</option>)}
      </select>
      : <span className="delivery-effort" />}
    <span className="delivery-company">{company}</span>
  </>;
}

/** Who does a step: the user, or its bot with the job it does the step for, or as the workflow names it. */
function StepWho({ doer }: { doer: StepDoer<BotView> }) {
  const { t } = useTranslation();
  if (doer.kind === "approval") return <span className="delivery-route-who">{t("deliverySetup.youApprove")}</span>;
  const how = doer.kind === "job" ? t(`deliverySetup.${doer.role}`) : doer.bot && t("deliverySetup.setInWorkflow");
  return <span className="delivery-route-who">
    {doer.bot?.display_name ?? t("deliverySetup.noBot")}{how && <> <span className="muted">{how}</span></>}
  </span>;
}

/** A checkbox, with what it means below it. */
function Toggle({ label, hint, checked, onChange }: { label: string; hint?: string; checked: boolean; onChange: (on: boolean) => void }) {
  const id = useId();
  return <div className="delivery-toggle">
    <label className="check">
      <input type="checkbox" checked={checked} aria-describedby={hint ? `${id}-hint` : undefined} onChange={(e) => onChange(e.target.checked)} />
      <span>{label}</span>
    </label>
    {hint && <span id={`${id}-hint`} className="field-hint muted">{hint}</span>}
  </div>;
}
