import { Show, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { createUniqueId, createSignal } from "solid-js";
import { t } from "./i18n";
import { PageHeader } from "./ui";
import { useProjectApi } from "./context";

import { ask, open, save } from "@tauri-apps/plugin-dialog";
import { type BotView, type SentMessage, type Workflow, type WorkflowFileEntry } from "../api";
import { errorMessage } from "../errors";
import { exportFileName, workflowExportFileName } from "../configImport";
import { isApproval } from "../workflows";
import WorkflowImportPanel from "./WorkflowImportPanel";
import BuiltinPackInstaller from "./BuiltinPackInstaller";

export interface Props {
  summary?: (workflow: Workflow) => JSX.Element;
  onDeliverySetup?: () => void;
  workflows: Workflow[];
  bots: BotView[];
  onNew: () => void;
  onImported: () => void;
  onEdit: (workflowId: string) => void;
  onRun: (workflowId: string) => void;
  onRequested: (sent: SentMessage) => void;
}

export default function WorkflowsView(props: Props) {
  const api = useProjectApi();
  let alive = true;
  onCleanup(() => {
    alive = false;
  });

  const exportAllHintId = createUniqueId();
  const [error, setError] = createSignal<string | null>(null);
  const [configBusy, setConfigBusy] = createSignal(false);
  const [exported, setExported] = createSignal<string | null>(null);
  const [importing, setImporting] = createSignal<{ path: string; workflows: WorkflowFileEntry[]; key: number } | null>(
    null,
  );
  const [picks, setPicks] = createSignal(0);
  const [description, setDescription] = createSignal("");
  const [sending, setSending] = createSignal(false);
  const [requestError, setRequestError] = createSignal<string | null>(null);

  const filters = () => [{ name: t("config.fileFilter"), extensions: ["yaml", "yml"] }];

  async function exportConfiguration(workflow?: Workflow) {
    setConfigBusy(true);
    setError(null);
    setExported(null);
    try {
      const defaultPath = workflow ? workflowExportFileName(workflow.name, new Date()) : exportFileName(new Date());
      const path = await save({ defaultPath, filters: filters() });
      if (typeof path !== "string") return;
      const summary = workflow ? await api.exportWorkflowConfig(workflow.id, path) : await api.exportConfig(path);
      setImporting(null);
      setExported(t("config.exported", { file: path.split("/").pop(), ...summary }));
    } catch (err) {
      setError(errorMessage(t, err));
    } finally {
      setConfigBusy(false);
    }
  }

  async function importWorkflow() {
    setConfigBusy(true);
    setError(null);
    try {
      const path = await open({ multiple: false, directory: false, filters: filters() });
      if (typeof path !== "string") return;
      const entries = await api.workflowsInConfig(path);
      if (entries.length === 0) {
        setError(t("workflowTransfer.noWorkflows"));
        return;
      }
      setExported(null);
      setPicks(picks() + 1);
      setImporting({ path, workflows: entries, key: picks() + 1 });
    } catch (err) {
      setError(errorMessage(t, err));
    } finally {
      setConfigBusy(false);
    }
  }

  async function request(e?: SubmitEvent) {
    e?.preventDefault();
    if (sending() || description().trim() === "") return;
    setRequestError(null);
    setSending(true);
    try {
      const sent = await api.requestWorkflow(description());
      setDescription("");
      if (alive) props.onRequested(sent);
    } catch (err) {
      setRequestError(errorMessage(t, err));
    } finally {
      setSending(false);
    }
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && !e.isComposing) {
      e.preventDefault();
      void request();
    }
  }

  async function remove(workflow: Workflow) {
    const confirmed = await ask(t("workflows.deleteConfirm", { name: workflow.name }), {
      title: t("workflows.deleteTitle"),
      kind: "warning",
      okLabel: t("workflows.delete"),
      cancelLabel: t("workflowEditor.cancel"),
    });
    if (!confirmed) return;
    setError(null);
    try {
      await api.deleteWorkflow(workflow.id);
    } catch (e) {
      setError(errorMessage(t, e));
    }
  }

  return (
    <div class="page resource-page">
      <PageHeader
        title={t(props.summary ? "hub.definitions" : "workflows.title")}
        description={t("workflows.intro")}
        actions={
          <>
            {props.onDeliverySetup && <button onClick={props.onDeliverySetup}>{t("overview.setupDelivery")}</button>}
            <button class="primary" onClick={props.onNew}>
              {t("workflows.new")}
            </button>
            <button disabled={configBusy()} onClick={() => void importWorkflow()}>
              {t("workflowTransfer.import")}
            </button>
            <button
              disabled={configBusy()}
              aria-describedby={exportAllHintId}
              onClick={() => void exportConfiguration()}
            >
              {t("config.exportAll")}
            </button>
          </>
        }
      />
      <p id={exportAllHintId} class="muted">
        {t("config.exportAllHint")}
      </p>
      {error() && (
        <div class="error" role="alert" onClick={() => setError(null)}>
          {error()}
        </div>
      )}
      {exported() && (
        <p role="status" class="muted">
          {exported()}
        </p>
      )}
      <Show keyed when={importing()}>
        {(file) => (
          <WorkflowImportPanel
            path={file.path}
            workflows={file.workflows}
            onBusy={setConfigBusy}
            onClose={() => setImporting(null)}
            onImported={props.onImported}
          />
        )}
      </Show>
      <BuiltinPackInstaller
        disabled={configBusy() || !!importing()}
        onBusy={setConfigBusy}
        onImported={props.onImported}
        onRun={props.onRun}
      />
      {props.workflows.length === 0 && <p class="empty-state">{t("workflows.empty")}</p>}
      <ul class="resource-list">
        {props.workflows.map((workflow) => {
          const botless = workflow.def.steps.filter(
            (s) => !isApproval(s) && !s.role && !props.bots.some((b) => b.id === s.bot_id),
          );
          return (
            <li class="task-row">
              <strong>{workflow.name}</strong>
              {workflow.when_to_use && <span>{workflow.when_to_use}</span>}
              <span class="muted">{workflow.def.steps.map((s) => s.name).join(" → ")}</span>
              {props.summary?.(workflow)}
              {botless.map((s) => (
                <span class="error-text">{t("errors.workflowStepNoBot", { step: s.name })}</span>
              ))}
              <div class="actions start">
                <button onClick={() => props.onRun(workflow.id)}>{t("workflows.run")}</button>
                <button onClick={() => props.onEdit(workflow.id)}>{t("workflows.edit")}</button>
                <button disabled={configBusy()} onClick={() => void exportConfiguration(workflow)}>
                  {t("config.export")}
                </button>
                <button class="danger" disabled={configBusy()} onClick={() => void remove(workflow)}>
                  {t("workflows.delete")}
                </button>
              </div>
            </li>
          );
        })}
      </ul>
      <form class="workflow-request" onSubmit={(e) => void request(e)}>
        <h2>{t("workflows.describeTitle")}</h2>
        <p class="muted">{t("workflows.describeHint")}</p>
        <textarea
          aria-label={t("workflows.describeTitle")}
          value={description()}
          onInput={(e) => setDescription(e.currentTarget.value)}
          onKeyDown={onKeyDown}
          placeholder={t("workflows.describePlaceholder")}
          rows={5}
        />

        {requestError() && (
          <div class="error" role="alert" onClick={() => setRequestError(null)}>
            {requestError()}
          </div>
        )}
        <div class="actions">
          <button type="submit" class="primary" disabled={sending() || description().trim() === ""}>
            {t("workflows.describeSend")}
          </button>
        </div>
      </form>
    </div>
  );
}
