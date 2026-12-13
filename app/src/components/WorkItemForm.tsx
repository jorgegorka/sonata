import { Dialog, DialogHeader, Icon, PropertyButton } from "./ui";
import { useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ask, open } from "@tauri-apps/plugin-dialog";
import type { BotView, DeliverySettings, NewWorkItem, ReviewDepth, WorkItem, Workflow } from "../api";
import { useProjectApi } from "../projectContext";
import { errorMessage } from "../errors";
import { addFiles, fileName } from "../files";
import { inRouteOrder } from "../delivery";
import { botOf, isApproval, provesDefect, scalesReview, usesRoles } from "../workflows";

export interface TaskCreation {
  feature?: string;
  workflowOnly?: boolean;
  id: number;
  parent?: WorkItem;
  executor?: { kind: "bot" | "workflow"; id: string };
  title?: string;
  instructions?: string;
  files?: string[];
  /** A task a bot suggested: who drafted it, and the workflow it suggested, by name. With no executor, the suggested
   * workflow is no longer in the project and the form selects none. `review`: the review the bot suggested, which the
   * form shows as the bot's and leaves to the user. */
  drafted?: { bot: string; workflow: string; review?: ReviewDepth };
}

interface Props {
  creation: TaskCreation;
  bots: BotView[];
  siblings: WorkItem[];
  onClose: () => void;
  onSaved: (item: WorkItem) => void;
}

export default function WorkItemForm({ creation, bots, siblings, onClose, onSaved }: Props) {
  const api = useProjectApi();
  const { t } = useTranslation();
  const { parent } = creation;
  const id = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const description = useRef<HTMLTextAreaElement>(null);
  const propertyButton = useRef<HTMLButtonElement | null>(null);
  const [property, setProperty] = useState<"start" | "review" | "dependencies" | null>(null);
  const [workflows, setWorkflows] = useState<Workflow[]>([]);
  const [workflowError, setWorkflowError] = useState<unknown>(null);
  const [attempt, setAttempt] = useState(0);
  const [title, setTitle] = useState(creation.title ?? "");
  const [instructions, setInstructions] = useState(creation.instructions ?? "");
  const [initialExecutor] = useState(() => creation.executor
    ? `${creation.executor.kind}:${creation.executor.id}` : creation.drafted || creation.workflowOnly ? "" : `bot:${bots[0]?.id ?? ""}`);
  const [executor, setExecutor] = useState(initialExecutor);
  const [manual, setManual] = useState(false);
  const [review, setReview] = useState<ReviewDepth>("one");
  const [dependencies, setDependencies] = useState<string[]>([]);
  const [files, setFiles] = useState<string[]>(creation.files ?? []);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [dragging, setDragging] = useState(false);
  const inFlight = useRef(false);
  const closing = useRef(false);
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  useEffect(() => {
    let disposed = false;
    setWorkflowError(null);
    api.listWorkflows().then((items) => { if (!disposed) setWorkflows(items); })
      .catch((e) => { if (!disposed) setWorkflowError(e); });
    return () => { disposed = true; };
  }, [api, attempt]);
  // The Delivery setup, read once: workflows with role steps take their bots from it. Null when the project has none
  // saved. Until it is read, or if the read fails, the form leaves the check to the engine, which refuses with the
  // role named.
  const [delivery, setDelivery] = useState<DeliverySettings | null | undefined>(undefined);
  useEffect(() => {
    let disposed = false;
    api.getDeliverySettings().then((view) => { if (!disposed) setDelivery(view?.settings ?? null); }).catch(() => {});
    return () => { disposed = true; };
  }, [api]);
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (disposed || inFlight.current || closing.current) return;
      setDragging(payload.type !== "leave" && payload.type !== "drop");
      if (payload.type === "drop") setFiles((current) => addFiles(current, payload.paths));
    }).then((stop) => { if (disposed) stop(); else unlisten = stop; })
      .catch((e) => { if (!disposed) setError(e); });
    return () => { disposed = true; unlisten?.(); };
  }, []);
  const selectedBot = bots.find((b) => executor === `bot:${b.id}`);
  const selectedWorkflow = workflows.find((w) => executor === `workflow:${w.id}`);
  const inProject = (botId: string) => bots.some((b) => b.id === botId);
  const botSteps = selectedWorkflow?.def.steps.filter((s) => !isApproval(s)) ?? [];
  const missingBot = botSteps.find((s) => !s.role && !inProject(s.bot_id));
  const needsSetup = delivery !== undefined
    && botSteps.some((s) => s.role && !inProject(botOf(s, delivery?.roles ?? null)));
  // A workflow that proves a defect does so in the task's own copy of the code, which Delivery setup may give no new
  // delivery. A subtask works in its delivery's copy, which the form can't see, so the engine decides for it.
  const needsCopies = Boolean(!parent && selectedWorkflow && provesDefect(selectedWorkflow.def)
    && delivery?.separate_copies === false);
  const canSubmit = instructions.trim() !== "" && Boolean(selectedBot || selectedWorkflow) && !missingBot && !needsSetup
    && !needsCopies;
  // A task may skip its review only at a loop its workflow scales, and only where Delivery setup allows it.
  const reviewOffered = Boolean(selectedWorkflow && scalesReview(selectedWorkflow.def) && delivery?.allow_no_review);
  const depth: ReviewDepth = reviewOffered ? review : "one";
  // The Development pack's routes in the pack's order, then any other workflow whose bots come from Delivery setup.
  const routes = inRouteOrder(workflows.filter((w) => usesRoles(w.def)));
  const otherWorkflows = workflows.filter((w) => !usesRoles(w.def));
  const workflowOption = (w: Workflow) => <option key={w.id} value={`workflow:${w.id}`}>{w.name}</option>;
  const whenToUse = selectedWorkflow?.when_to_use.trim() ?? "";
  const locked = busy || confirming;
  // Changed since it opened: what it opened with is still wherever it came from, such as the suggestion in a chat.
  const initialFiles = creation.files ?? [];
  const dirty = title !== (creation.title ?? "") || instructions !== (creation.instructions ?? "") || manual
    || files.length !== initialFiles.length || files.some((file, i) => file !== initialFiles[i])
    || dependencies.length > 0 || executor !== initialExecutor || depth !== "one";
  async function requestClose() {
    if (inFlight.current || closing.current) return;
    if (!dirty) { onClose(); return; }
    closing.current = true; setConfirming(true);
    try {
      const discard = await ask(t("work.discardMessage"), {
        title: t("work.discardTitle"), kind: "warning",
        okLabel: t("work.discard"), cancelLabel: t("work.keepEditing"),
      });
      if (discard && mounted.current) onClose();
    } catch (e) { if (mounted.current) setError(e); }
    finally { closing.current = false; if (mounted.current) setConfirming(false); }
  }
  function closeProperty() {
    setProperty(null);
    propertyButton.current?.focus();
  }
  function keys(e: KeyboardEvent<HTMLDialogElement>) {
    if (e.key === "Escape" && property) {
      e.preventDefault(); e.stopPropagation(); closeProperty();
    } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && !e.nativeEvent.isComposing) {
      e.preventDefault();
      if (!locked && canSubmit) dialog.current?.querySelector("form")?.requestSubmit();
    }
  }
  async function pickFiles() {
    if (inFlight.current || closing.current) return;
    try {
      const picked = await open({ multiple: true, directory: false });
      if (picked && mounted.current && !inFlight.current && !closing.current) setFiles((current) => addFiles(current, Array.isArray(picked) ? picked : [picked]));
    } catch (e) { if (mounted.current) setError(e); }
  }
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!canSubmit || inFlight.current || closing.current) return;
    const input: NewWorkItem = {
      parent_id: parent?.id ?? null, title, instructions, manual_start: manual, depends_on: dependencies, files,
      executor: selectedBot ? { kind: "bot", handle: selectedBot.handle } : { kind: "workflow", name: selectedWorkflow!.name },
      ...(depth === "none" ? { review_depth: depth } : {}),
    };
    inFlight.current = true; setBusy(true); setError(null);
    try {
      const item = await (creation.feature ? api.createWorkItem(input, creation.feature) : api.createWorkItem(input));
      if (mounted.current) onSaved(item);
    } catch (e) { if (mounted.current) setError(e); }
    finally { inFlight.current = false; if (mounted.current) setBusy(false); }
  }
  return <Dialog dialogRef={dialog} initialFocus={description} className={`task-dialog${dragging ? " dragging" : ""}`} labelledBy={`${id}-heading`}
    onKeyDown={keys} onRequestClose={() => { if (property) closeProperty(); else void requestClose(); }}>
    <form className="work-form" onSubmit={(e) => void submit(e)} aria-busy={busy}>
      <DialogHeader id={`${id}-heading`} title={t(parent ? "work.addSubtask" : "board.newTask")} icon="task" locked={locked} onClose={() => void requestClose()} />
      <div className="dialog-body">
        {parent && <p className="task-parent" title={parent.title}>{t("work.parent", { title: parent.title })}</p>}
        <label className="sr-only" htmlFor={`${id}-title`}>{t("work.title")}</label>
        <input id={`${id}-title`} className="editor-title" placeholder={t("work.title")} aria-describedby={`${id}-hint`} value={title} disabled={locked} onChange={(e) => setTitle(e.target.value)} />
        <span id={`${id}-hint`} className="sr-only">{t("work.titleHint")}</span>
        {creation.drafted && <p className="work-drafted">{t("work.drafted", { bot: creation.drafted.bot })}</p>}
        <label className="sr-only" htmlFor={`${id}-description`}>{t("work.instructions")}</label>
        <textarea ref={description} id={`${id}-description`} className="editor-description" placeholder={t("work.descriptionPlaceholder")} required rows={6} value={instructions} disabled={locked} onChange={(e) => setInstructions(e.target.value)} />
        {files.length > 0 && <ul className="pending-files task-files">{files.map((file) => <li key={file} className="chip"><Icon name="attach" /><span title={fileName(file)}>{fileName(file)}</span><button type="button" disabled={locked} className="icon-button" aria-label={t("chat.removeFile", { name: fileName(file) })} onClick={() => setFiles((all) => all.filter((f) => f !== file))}>×</button></li>)}</ul>}
        <div className="property-controls">
          <label className="property-select"><Icon name={selectedWorkflow ? "workflow" : "bot"} /><span className="sr-only">{t("work.selectExecutor")}</span>
            <select value={executor} disabled={locked} title={selectedBot?.display_name ?? selectedWorkflow?.name ?? t("work.selectExecutor")} aria-describedby={whenToUse ? `${id}-when` : undefined} onChange={(e) => setExecutor(e.target.value)}>
              {!selectedBot && !selectedWorkflow && <option value={executor}>{t("work.selectExecutor")}</option>}
              {routes.length > 0 && <optgroup label={t("work.routeGroup")}>{routes.map(workflowOption)}</optgroup>}
              {!creation.workflowOnly && <optgroup label={t("board.pickBots")}>{bots.map((b) => <option key={b.id} value={`bot:${b.id}`}>{b.display_name}</option>)}</optgroup>}
              {otherWorkflows.length > 0 && <optgroup label={t("board.pickWorkflows")}>{otherWorkflows.map(workflowOption)}</optgroup>}
            </select>
          </label>
          {creation.drafted && <span className="work-suggested">{t("proposal.suggested", { workflow: creation.drafted.workflow })}</span>}
          {reviewOffered && <PropertyButton icon="review" disabled={locked} aria-expanded={property === "review"} aria-controls={`${id}-review`} onClick={(e) => { propertyButton.current = e.currentTarget; setProperty(property === "review" ? null : "review"); }}>{t(`work.reviewDepth_${depth}`)}</PropertyButton>}
          {reviewOffered && creation.drafted?.review && <span className="work-suggested">{t("proposal.reviewDepth", { bot: creation.drafted.bot, depth: t(`work.reviewDepth_${creation.drafted.review}`) })}</span>}
          <PropertyButton icon={manual ? "pause" : "play"} disabled={locked} aria-expanded={property === "start"} aria-controls={`${id}-start`} onClick={(e) => { propertyButton.current = e.currentTarget; setProperty(property === "start" ? null : "start"); }}>{t(manual ? "work.manual" : "work.automaticStart")}</PropertyButton>
          {siblings.length > 0 && <PropertyButton icon="dependency" disabled={locked} aria-expanded={property === "dependencies"} aria-controls={`${id}-dependencies`} onClick={(e) => { propertyButton.current = e.currentTarget; setProperty(property === "dependencies" ? null : "dependencies"); }}>{t("work.dependenciesLabel")}{dependencies.length > 0 && <span className="property-count">{dependencies.length}</span>}</PropertyButton>}
        </div>
        {whenToUse && <p id={`${id}-when`} className="work-when">{whenToUse}</p>}
        {property === "start" && <fieldset id={`${id}-start`} className="property-panel" disabled={locked}><legend className="sr-only">{t("work.startMode")}</legend>
          <label className="work-check"><input type="radio" name={`${id}-start-mode`} checked={!manual} onChange={() => setManual(false)} />{t("work.automaticStart")}</label>
          <label className="work-check"><input type="radio" name={`${id}-start-mode`} checked={manual} onChange={() => setManual(true)} />{t("work.manual")}</label>
        </fieldset>}
        {property === "review" && reviewOffered && <fieldset id={`${id}-review`} className="property-panel" disabled={locked}><legend>{t("work.reviewDepth")}</legend><p>{t("work.reviewPolicy")}</p>
          {(["one", "none"] as const).map((value) => <label key={value} className="work-check"><input type="radio" name={`${id}-review`} checked={depth === value} onChange={() => setReview(value)} />{t(`work.reviewDepth_${value}`)}</label>)}
        </fieldset>}
        {property === "dependencies" && <fieldset id={`${id}-dependencies`} className="property-panel" disabled={locked}><legend className="sr-only">{t("work.dependenciesLabel")}</legend>{siblings.map((w) => <label key={w.id} className="work-check"><input type="checkbox" checked={dependencies.includes(w.id)} onChange={(e) => setDependencies((ids) => e.target.checked ? [...ids, w.id] : ids.filter((value) => value !== w.id))} /><span>{w.title}</span></label>)}</fieldset>}
        {workflowError != null && <div role="alert" className="error">{errorMessage(t, workflowError)} <button type="button" disabled={locked} onClick={() => setAttempt((n) => n + 1)}>{t("work.retry")}</button></div>}
        {missingBot && <p className="error" role="alert">{t("errors.workflowStepNoBot", { step: missingBot.name })}</p>}
        {needsSetup && <p className="error" role="alert">{t("work.routeNeedsSetup")}</p>}
        {needsCopies && <p className="error" role="alert">{t("errors.deliveryProofNeedsCopies", { workflow: selectedWorkflow!.name })}</p>}
        {error != null && <div className="error" role="alert">{errorMessage(t, error)}</div>}
      </div>
      {dragging && <div className="task-drop-hint" role="status"><Icon name="attach" />{t("chat.dropHere")}</div>}
      <footer className="dialog-footer">
        <button type="button" className="task-attach" disabled={locked} onClick={() => void pickFiles()}><Icon name="attach" />{t("chat.attach")}</button>
        <div className="task-submit"><span className="task-shortcut" aria-hidden="true">{navigator.platform.includes("Mac") ? "⌘" : "Ctrl"} ↵</span><button type="submit" className="primary" disabled={locked || !canSubmit}>{t(busy ? "work.creating" : "work.create")}</button></div>
      </footer>
    </form>
  </Dialog>;
}
