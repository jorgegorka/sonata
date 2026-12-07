import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { open } from "@tauri-apps/plugin-dialog";
import { ofOtherProject, type BotView, type DeliveryProblem, type DeliveryView, type Forge, type Project, type Workflow } from "../api";
import { BOT_CHECKS, ROLES, checkLines, companyWarning, draftOf, inputOf, roleProblems, sameProblem, targetOf, withPackHelpers, type DeliveryDraft } from "../delivery";
import { errorMessage } from "../errors";
import { useProjectApi } from "../projectContext";
import { toggleId } from "../skills";
import { usesRoles, vendorName, vendorOf } from "../workflows";
import { Button, EditorSection, Field, Icon, PageHeader } from "./ui";
import { useFormGuard } from "./useFormGuard";

const FORGES: Forge[] = ["github", "gitlab"];
const problemKey = (p: DeliveryProblem) => `${p.code}:${JSON.stringify(p.params)}`;

interface Props {
  project: Project;
  /** The project's bots and workflows. */
  bots: BotView[];
  workflows: Workflow[];
  onBack: () => void;
  /** Opens a task of the project on its board. */
  onOpenTask: (taskId: string) => void;
}

/** How the project delivers code, set up once by whoever looks after the code: where it is, which workflows change
 * it, how to test it, which bots write, review and test it, and whether Sonata may open draft pull requests. */
export default function DeliverySetup({ project, bots, workflows, onBack, onOpenTask }: Props) {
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
  const dirty = JSON.stringify(draft) !== JSON.stringify(baseline);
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
    void guard.save(() => api.saveDeliverySettings(inputOf(draft, workflows)), (next) => {
      reads.current++;
      adopt(next);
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
  const company = (bot: BotView) => {
    const vendor = vendorOf(bot.provider, bot.model);
    return vendor
      ? t("deliverySetup.companyOf", { bot: bot.display_name, company: vendorName(vendor) })
      : t("deliverySetup.companyUnknown", { bot: bot.display_name });
  };
  const header = <PageHeader title={t("deliverySetup.title")} description={`${project.name} · ${t("deliverySetup.intro")}`}
    actions={<Button variant="ghost" disabled={guard.locked} onClick={() => void guard.requestClose()}>{t("deliverySetup.back")}</Button>} />;
  if (!view) {
    return <div className="editor-page delivery-setup">
      {header}
      {loadError != null && <div className="error" role="alert">{errorMessage(t, loadError)}</div>}
    </div>;
  }

  const warnings = roleProblems(draft.roles, bots);
  // The rules the saved setup broke since; one the admin's choice still breaks shows once, by the bots.
  const problems = view.problems.filter((p) => !warnings.some((w) => sameProblem(w, p)));
  const lines = checkLines(view.check);
  // The forge whose sign-in the check looked at: the one saved, which the check reads.
  const forge = t(`deliverySetup.forge_${view.settings?.publication?.forge ?? draft.forge}`);
  const taskId = view.check.task_id;
  const mcpServers = view.check.mcp_servers ?? [];
  const reporter = view.check.reported_by;
  return <form className="editor-page delivery-setup" onSubmit={submit} aria-busy={guard.busy}>
    {header}
    {problems.length > 0 && <ul className="notes delivery-problems">
      {problems.map((p) => <li key={problemKey(p)} className={companyWarning(p) ? "warning-text" : "error-text"}>{word(p)}</li>)}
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
        <Toggle label={t("deliverySetup.browserQa")} checked={draft.browser_qa} onChange={(on) => edit({ browser_qa: on })} />
        <Toggle label={t("deliverySetup.allowNoReview")} hint={t("deliverySetup.allowNoReviewHint")} checked={draft.allow_no_review}
          onChange={(on) => edit({ allow_no_review: on })} />
      </EditorSection>
      <EditorSection title={t("deliverySetup.bots")}>
        <p className="muted">{t("deliverySetup.rolesHint")}</p>
        <div className="delivery-grid">{ROLES.map((role) => <Field key={role} label={t(`deliverySetup.${role}`)}>
          <select value={draft.roles[role]} onChange={(e) => edit({ roles: { ...draft.roles, [role]: e.target.value } })}>
            <option value="">{t("deliverySetup.roleNone")}</option>
            {bots.map((b) => <option key={b.id} value={b.id}>{company(b)}</option>)}
          </select>
        </Field>)}</div>
        <div className="delivery-roles-problems">
          {warnings.map((p) => <p key={problemKey(p)} className="warning-text" role="status">{word(p)}</p>)}
        </div>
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
        {lines.length > 0 && <ul>{lines.map((line) => <li key={line.name} className={`check-row ${line.result}`}>
          <strong>{t(`deliverySetup.item_${line.name}`, { forge })}</strong>
          <span>{t(line.result === "running" ? "deliverySetup.running" : `deliverySetup.result_${line.result}`)}</span>
          {line.problems.map((p) => <span key={problemKey(p)} className={`delivery-detail ${companyWarning(p) ? "warning-text" : "error-text"}`}>{word(p)}</span>)}
          {/* Tests that run and already fail are a notice: deliveries may pass while these still fail. */}
          {line.result === "already_failing" && <span className="delivery-detail delivery-notice">{t("deliverySetup.alreadyFailing")}</span>}
          {/* What the bot found is its own words: quoted under its handle, never as part of Sonata's. Git's words, and
              Sonata's own, are the rest's details. */}
          {line.detail?.trim() && (BOT_CHECKS.includes(line.name) ? <figure className="delivery-detail delivery-reported">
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
