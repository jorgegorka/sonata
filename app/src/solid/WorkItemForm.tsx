import { untrack, createEffect, onCleanup, onSettled } from "solid-js";
import { createUniqueId, createSignal } from "solid-js";
import { t } from "./i18n";
import { Dialog, DialogHeader, Icon, PropertyButton } from "./ui";

import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ask, open } from "@tauri-apps/plugin-dialog";
import type { BotView, DeliverySettings, NewWorkItem, ReviewDepth, WorkItem, Workflow } from "../api";
import { useProjectApi } from "./context";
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

export default function WorkItemForm(props: Props) {
  const api = useProjectApi();

  const { parent } = props.creation;
  const id = createUniqueId();
  let dialog!: HTMLDialogElement;
  let description!: HTMLTextAreaElement;
  let propertyButton: HTMLButtonElement | null = null;
  const [property, setProperty] = createSignal<"start" | "review" | "dependencies" | null>(null);
  const [workflows, setWorkflows] = createSignal<Workflow[]>([]);
  const [workflowError, setWorkflowError] = createSignal<unknown>(null);
  const [attempt, setAttempt] = createSignal(0);
  const [title, setTitle] = createSignal(props.creation.title ?? "");
  const [instructions, setInstructions] = createSignal(props.creation.instructions ?? "");
  const initialExecutor = untrack(() =>
    props.creation.executor
      ? `${props.creation.executor.kind}:${props.creation.executor.id}`
      : props.creation.drafted || props.creation.workflowOnly
        ? ""
        : `bot:${props.bots[0]?.id ?? ""}`,
  );
  const [executor, setExecutor] = createSignal(initialExecutor);
  const [manual, setManual] = createSignal(false);
  const [review, setReview] = createSignal<ReviewDepth>("one");
  const [dependencies, setDependencies] = createSignal<string[]>([]);
  const [files, setFiles] = createSignal<string[]>(props.creation.files ?? []);
  const [error, setError] = createSignal<unknown>(null);
  const [busy, setBusy] = createSignal(false);
  const [confirming, setConfirming] = createSignal(false);
  const [dragging, setDragging] = createSignal(false);
  let inFlight = false;
  let closing = false;
  let mounted = true;
  onCleanup(() => {
    mounted = false;
  });
  createEffect(attempt, () => {
    let disposed = false;
    setWorkflowError(null);
    api
      .listWorkflows()
      .then((items) => {
        if (!disposed) setWorkflows(items);
      })
      .catch((e) => {
        if (!disposed) setWorkflowError(e);
      });
    return () => {
      disposed = true;
    };
  });
  // The Delivery setup, read once: workflows with role steps take their bots from it. Null when the project has none
  // saved. Until it is read, or if the read fails, the form leaves the check to the engine, which refuses with the
  // role named.
  const [delivery, setDelivery] = createSignal<DeliverySettings | null | undefined>(undefined);
  onSettled(() => {
    let disposed = false;
    api
      .getDeliverySettings()
      .then((view) => {
        if (!disposed) setDelivery(view?.settings ?? null);
      })
      .catch(() => {});
    return () => {
      disposed = true;
    };
  });
  onSettled(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    getCurrentWebview()
      .onDragDropEvent(({ payload }) => {
        if (disposed || inFlight || closing) return;
        setDragging(payload.type !== "leave" && payload.type !== "drop");
        if (payload.type === "drop") setFiles((current) => addFiles(current, payload.paths));
      })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch((e) => {
        if (!disposed) setError(e);
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  });
  let executorSelect!: HTMLSelectElement;
  // The selected option may arrive after the initial value.
  createEffect(
    () => [workflows(), props.bots, executor()] as const,
    ([, , value]) => {
      executorSelect.value = value;
    },
  );
  const selectedBot = () => props.bots.find((b) => executor() === `bot:${b.id}`);
  const selectedWorkflow = () => workflows().find((w) => executor() === `workflow:${w.id}`);
  const inProject = (botId: string) => props.bots.some((b) => b.id === botId);
  const botSteps = () => selectedWorkflow()?.def.steps.filter((s) => !isApproval(s)) ?? [];
  const missingBot = () => botSteps().find((s) => !s.role && !inProject(s.bot_id));
  const needsSetup = () =>
    delivery() !== undefined && botSteps().some((s) => s.role && !inProject(botOf(s, delivery()?.roles ?? null)));
  // A workflow that proves a defect does so in the task's own copy of the code, which Delivery setup may give no new
  // delivery. A subtask works in its delivery's copy, which the form can't see, so the engine decides for it.
  const needsCopies = () =>
    Boolean(
      !parent && selectedWorkflow() && provesDefect(selectedWorkflow()!.def) && delivery()?.separate_copies === false,
    );
  const canSubmit = () =>
    instructions().trim() !== "" &&
    Boolean(selectedBot() || selectedWorkflow()) &&
    !missingBot() &&
    !needsSetup() &&
    !needsCopies();
  // A task may skip its review only at a loop its workflow scales, and only where Delivery setup allows it.
  const reviewOffered = () =>
    Boolean(selectedWorkflow() && scalesReview(selectedWorkflow()!.def) && delivery()?.allow_no_review);
  const depth = (): ReviewDepth => (reviewOffered() ? review() : "one");
  // The Development pack's routes in the pack's order, then any other workflow whose bots come from Delivery setup.
  const routes = () => inRouteOrder(workflows().filter((w) => usesRoles(w.def)));
  const otherWorkflows = () => workflows().filter((w) => !usesRoles(w.def));
  const workflowOption = (w: Workflow) => <option value={`workflow:${w.id}`}>{w.name}</option>;
  const whenToUse = () => selectedWorkflow()?.when_to_use.trim() ?? "";
  const locked = () => busy() || confirming();
  // Changed since it opened: what it opened with is still wherever it came from, such as the suggestion in a chat.
  const initialFiles = props.creation.files ?? [];
  const dirty = () =>
    title() !== (props.creation.title ?? "") ||
    instructions() !== (props.creation.instructions ?? "") ||
    manual() ||
    files().length !== initialFiles.length ||
    files().some((file, i) => file !== initialFiles[i]) ||
    dependencies().length > 0 ||
    executor() !== initialExecutor ||
    depth() !== "one";
  async function requestClose() {
    if (inFlight || closing) return;
    if (!dirty()) {
      props.onClose();
      return;
    }
    closing = true;
    setConfirming(true);
    try {
      const discard = await ask(t("work.discardMessage"), {
        title: t("work.discardTitle"),
        kind: "warning",
        okLabel: t("work.discard"),
        cancelLabel: t("work.keepEditing"),
      });
      if (discard && mounted) props.onClose();
    } catch (e) {
      if (mounted) setError(e);
    } finally {
      closing = false;
      if (mounted) setConfirming(false);
    }
  }
  function closeProperty() {
    setProperty(null);
    propertyButton?.focus();
  }
  function keys(e: KeyboardEvent) {
    if (e.key === "Escape" && property()) {
      e.preventDefault();
      e.stopPropagation();
      closeProperty();
    } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && !e.isComposing) {
      e.preventDefault();
      if (!locked() && canSubmit()) dialog?.querySelector("form")?.requestSubmit();
    }
  }
  async function pickFiles() {
    if (inFlight || closing) return;
    try {
      const picked = await open({ multiple: true, directory: false });
      if (picked && mounted && !inFlight && !closing)
        setFiles((current) => addFiles(current, Array.isArray(picked) ? picked : [picked]));
    } catch (e) {
      if (mounted) setError(e);
    }
  }
  async function submit(e: SubmitEvent) {
    e.preventDefault();
    if (!canSubmit() || inFlight || closing) return;
    const input: NewWorkItem = {
      parent_id: parent?.id ?? null,
      title: title(),
      instructions: instructions(),
      manual_start: manual(),
      depends_on: dependencies(),
      files: files(),
      executor: selectedBot()
        ? { kind: "bot", handle: selectedBot()!.handle }
        : { kind: "workflow", name: selectedWorkflow()!.name },
      ...(depth() === "none" ? { review_depth: depth() } : {}),
    };
    inFlight = true;
    setBusy(true);
    setError(null);
    try {
      const item = await (props.creation.feature
        ? api.createWorkItem(input, props.creation.feature)
        : api.createWorkItem(input));
      if (mounted) props.onSaved(item);
    } catch (e) {
      if (mounted) setError(e);
    } finally {
      inFlight = false;
      if (mounted) setBusy(false);
    }
  }
  return (
    <Dialog
      dialogRef={(el) => (dialog = el)}
      initialFocus={() => description}
      class={`task-dialog${dragging() ? " dragging" : ""}`}
      labelledBy={`${id}-heading`}
      onKeyDown={keys}
      onRequestClose={() => {
        if (property()) closeProperty();
        else void requestClose();
      }}
    >
      <form class="work-form" onSubmit={(e) => void submit(e)} aria-busy={busy() ? "true" : "false"}>
        <DialogHeader
          id={`${id}-heading`}
          title={t(parent ? "work.addSubtask" : "board.newTask")}
          icon="task"
          locked={locked()}
          onClose={() => void requestClose()}
        />
        <div class="dialog-body">
          {parent && (
            <p class="task-parent" title={parent.title}>
              {t("work.parent", { title: parent.title })}
            </p>
          )}
          <label class="sr-only" for={`${id}-title`}>
            {t("work.title")}
          </label>
          <input
            id={`${id}-title`}
            class="editor-title"
            placeholder={t("work.title")}
            aria-describedby={`${id}-hint`}
            value={title()}
            disabled={locked()}
            onInput={(e) => setTitle(e.currentTarget.value)}
          />
          <span id={`${id}-hint`} class="sr-only">
            {t("work.titleHint")}
          </span>
          {props.creation.drafted && (
            <p class="work-drafted">{t("work.drafted", { bot: props.creation.drafted.bot })}</p>
          )}
          <label class="sr-only" for={`${id}-description`}>
            {t("work.instructions")}
          </label>
          <textarea
            ref={description}
            id={`${id}-description`}
            class="editor-description"
            placeholder={t("work.descriptionPlaceholder")}
            required
            rows={6}
            value={instructions()}
            disabled={locked()}
            onInput={(e) => setInstructions(e.currentTarget.value)}
          />
          {files().length > 0 && (
            <ul class="pending-files task-files">
              {files().map((file) => (
                <li class="chip">
                  <Icon name="attach" />
                  <span title={fileName(file)}>{fileName(file)}</span>
                  <button
                    type="button"
                    disabled={locked()}
                    class="icon-button"
                    aria-label={t("chat.removeFile", { name: fileName(file) })}
                    onClick={() => setFiles((all) => all.filter((f) => f !== file))}
                  >
                    ×
                  </button>
                </li>
              ))}
            </ul>
          )}
          <div class="property-controls">
            <label class="property-select">
              <Icon name={selectedWorkflow() ? "workflow" : "bot"} />
              <span class="sr-only">{t("work.selectExecutor")}</span>
              <select
                ref={executorSelect}
                value={executor()}
                disabled={locked()}
                title={selectedBot()?.display_name ?? selectedWorkflow()?.name ?? t("work.selectExecutor")}
                aria-describedby={whenToUse() ? `${id}-when` : undefined}
                onChange={(e) => setExecutor(e.currentTarget.value)}
              >
                {!selectedBot() && !selectedWorkflow() && (
                  <option value={executor()}>{t("work.selectExecutor")}</option>
                )}
                {routes().length > 0 && (
                  <optgroup label={t("work.routeGroup")}>{routes().map(workflowOption)}</optgroup>
                )}
                {!props.creation.workflowOnly && (
                  <optgroup label={t("board.pickBots")}>
                    {props.bots.map((b) => (
                      <option value={`bot:${b.id}`}>{b.display_name}</option>
                    ))}
                  </optgroup>
                )}
                {otherWorkflows().length > 0 && (
                  <optgroup label={t("board.pickWorkflows")}>{otherWorkflows().map(workflowOption)}</optgroup>
                )}
              </select>
            </label>
            {props.creation.drafted && (
              <span class="work-suggested">
                {t("proposal.suggested", { workflow: props.creation.drafted.workflow })}
              </span>
            )}
            {reviewOffered() && (
              <PropertyButton
                icon="review"
                disabled={locked()}
                aria-expanded={property() === "review" ? "true" : "false"}
                aria-controls={`${id}-review`}
                onClick={(e) => {
                  propertyButton = e.currentTarget;
                  setProperty(property() === "review" ? null : "review");
                }}
              >
                {t(`work.reviewDepth_${depth()}`)}
              </PropertyButton>
            )}
            {reviewOffered() && props.creation.drafted?.review && (
              <span class="work-suggested">
                {t("proposal.reviewDepth", {
                  bot: props.creation.drafted.bot,
                  depth: t(`work.reviewDepth_${props.creation.drafted.review}`),
                })}
              </span>
            )}
            <PropertyButton
              icon={manual() ? "pause" : "play"}
              disabled={locked()}
              aria-expanded={property() === "start" ? "true" : "false"}
              aria-controls={`${id}-start`}
              onClick={(e) => {
                propertyButton = e.currentTarget;
                setProperty(property() === "start" ? null : "start");
              }}
            >
              {t(manual() ? "work.manual" : "work.automaticStart")}
            </PropertyButton>
            {props.siblings.length > 0 && (
              <PropertyButton
                icon="dependency"
                disabled={locked()}
                aria-expanded={property() === "dependencies" ? "true" : "false"}
                aria-controls={`${id}-dependencies`}
                onClick={(e) => {
                  propertyButton = e.currentTarget;
                  setProperty(property() === "dependencies" ? null : "dependencies");
                }}
              >
                {t("work.dependenciesLabel")}
                {dependencies().length > 0 && <span class="property-count">{dependencies().length}</span>}
              </PropertyButton>
            )}
          </div>
          {whenToUse() && (
            <p id={`${id}-when`} class="work-when">
              {whenToUse()}
            </p>
          )}
          {property() === "start" && (
            <fieldset id={`${id}-start`} class="property-panel" disabled={locked()}>
              <legend class="sr-only">{t("work.startMode")}</legend>
              <label class="work-check">
                <input type="radio" name={`${id}-start-mode`} checked={!manual()} onChange={() => setManual(false)} />
                {t("work.automaticStart")}
              </label>
              <label class="work-check">
                <input type="radio" name={`${id}-start-mode`} checked={manual()} onChange={() => setManual(true)} />
                {t("work.manual")}
              </label>
            </fieldset>
          )}
          {property() === "review" && reviewOffered() && (
            <fieldset id={`${id}-review`} class="property-panel" disabled={locked()}>
              <legend>{t("work.reviewDepth")}</legend>
              <p>{t("work.reviewPolicy")}</p>
              {(["one", "none"] as const).map((value) => (
                <label class="work-check">
                  <input
                    type="radio"
                    name={`${id}-review`}
                    checked={depth() === value}
                    onChange={() => setReview(value)}
                  />
                  {t(`work.reviewDepth_${value}`)}
                </label>
              ))}
            </fieldset>
          )}
          {property() === "dependencies" && (
            <fieldset id={`${id}-dependencies`} class="property-panel" disabled={locked()}>
              <legend class="sr-only">{t("work.dependenciesLabel")}</legend>
              {props.siblings.map((w) => (
                <label class="work-check">
                  <input
                    type="checkbox"
                    checked={dependencies().includes(w.id)}
                    onChange={(e) =>
                      setDependencies((ids) =>
                        e.currentTarget.checked ? [...ids, w.id] : ids.filter((value) => value !== w.id),
                      )
                    }
                  />
                  <span>{w.title}</span>
                </label>
              ))}
            </fieldset>
          )}
          {workflowError() != null && (
            <div role="alert" class="error">
              {errorMessage(t, workflowError())}{" "}
              <button type="button" disabled={locked()} onClick={() => setAttempt((n) => n + 1)}>
                {t("work.retry")}
              </button>
            </div>
          )}
          {missingBot() && (
            <p class="error" role="alert">
              {t("errors.workflowStepNoBot", { step: missingBot()!.name })}
            </p>
          )}
          {needsSetup() && (
            <p class="error" role="alert">
              {t("work.routeNeedsSetup")}
            </p>
          )}
          {needsCopies() && (
            <p class="error" role="alert">
              {t("errors.deliveryProofNeedsCopies", { workflow: selectedWorkflow()!.name })}
            </p>
          )}
          {error() != null && (
            <div class="error" role="alert">
              {errorMessage(t, error())}
            </div>
          )}
        </div>
        {dragging() && (
          <div class="task-drop-hint" role="status">
            <Icon name="attach" />
            {t("chat.dropHere")}
          </div>
        )}
        <footer class="dialog-footer">
          <button type="button" class="task-attach" disabled={locked()} onClick={() => void pickFiles()}>
            <Icon name="attach" />
            {t("chat.attach")}
          </button>
          <div class="task-submit">
            <span class="task-shortcut" aria-hidden="true">
              {navigator.platform.includes("Mac") ? "⌘" : "Ctrl"} ↵
            </span>
            <button type="submit" class="primary" disabled={locked() || !canSubmit()}>
              {t(busy() ? "work.creating" : "work.create")}
            </button>
          </div>
        </footer>
      </form>
    </Dialog>
  );
}
