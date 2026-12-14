import i18next from "i18next";
import { describe, expect, it } from "vitest";
import de from "../locales/de.json";
import en from "../locales/en.json";
import es from "../locales/es.json";
import fr from "../locales/fr.json";

const SYSTEM_CODES = [
  "provider_unsupported",
  "session_reset",
  "config_new_session",
  "bot_start_failed",
  "bot_folder_outside",
  "prompt_failed",
  "bot_blocked",
  "no_output_captured",
  "chain_limit_reached",
  "bot_message_interrupted",
  "engine_error",
  "skill_folder_missing",
  "session_waiting",
  "usage_limit_wait",
  "usage_limit_retry",
  "master_added_skill",
  "master_created_bot",
  "master_created_task",
  "master_changed_task",
  "master_deleted_task",
  "master_created_workflow",
  "master_changed_workflow",
  "master_deleted_workflow",
  "master_archived_sessions",
  "master_changed_skill",
  "master_changed_unused_skill",
  "master_changed_bot",
  "workflow_finished",
  "workflow_finished_review_skipped",
  "workflow_continued_anyway",
  "workflow_approval_requested",
  "workflow_approved",
  "workflow_changes_requested",
  "workflow_sent_back",
  "workflow_decision_answered",
  "delivery_proposal",
  "step_turn_no_result",
  "copy_programs_stopped_one",
  "copy_programs_stopped_other",
  "copy_programs_left",
  "bot_programs_running",
  "review_required_risk",
  "review_not_skipped",
  "review_not_skipped_code_changed",
  "delivery_held",
  "delivery_kept",
  "delivery_discarded",
];
const ERROR_CODES = [
  "internal", "trashFailed", "skillTrashFailed", "fileGone", "receiptChanged", "opensPrograms", "openFailed", "browserBadUrl",
  "browserFailed",
  "nameRequired", "providerUnavailable", "modelFormat", "effortUnknown", "effortNotOffered", "messageEmpty", "fileNotFound",
  "fileIsFolder", "fileTooLarge",
  "fileCopyFailed", "botNotFound", "sessionNotFound", "sessionStarting", "sessionArchived", "messageNotFound", "attachmentNotFound",
  "alreadyDelivering", "notQueued",
  "notInterrupted", "notWorking", "stopFailed", "notWaiting", "notRunning", "answerFailed", "snapshotFailed",
  "botStarting", "databaseTooNew", "hopLimitRange", "botsFolderLocked", "badFolder", "botFolderOutside",
  "skillNameRequired", "skillDescriptionRequired", "skillNotFound", "skillInUse", "skillNoFile",
  "skillBadFrontmatter", "skillTooLarge", "languageUnknown",
  "taskNameRequired", "taskNameTooLong", "taskNameTaken", "taskPromptRequired", "taskEveryRange", "taskTimeInvalid",
  "taskStartInvalid", "taskNotFound",
  "workflowNameRequired", "workflowNameTooLong", "workflowNameTaken", "workflowWhenTooLong", "workflowNoSteps",
  "workflowTooManySteps", "workflowStepNameRequired", "workflowStepNameTooLong", "workflowStepNameReserved",
  "workflowStepNameTaken", "workflowStepNoBot", "workflowStepInstructionsRequired", "workflowNoStart",
  "workflowArrowTarget", "workflowOutcomeRequired", "workflowOutcomeTooLong", "workflowOutcomeLine",
  "workflowOutcomeTaken", "workflowTooManyArrows", "workflowUnreachable", "workflowBadDefinition",
  "workflowApprovalStart", "workflowApprovalArrows", "workflowApprovalToDone", "workflowVerdictArrow",
  "workflowReviewTarget", "workflowReviewArrows", "workflowReviewRounds", "workflowIndependentTarget",
  "workflowVendorUnknown", "workflowSameVendor", "workflowStepRoleAndBot", "workflowSameRole", "workflowNeedsDelivery",
  "workflowCoverageNeedsReceipt", "workflowProofNeedsReceipt",
  "workflowNotFound", "workflowRunNotFound", "workflowRunNotPaused", "workflowOwnVerdict", "workflowReviewRequired", "workflowNoteRequired",
  "workflowNoApproval", "workflowCommentRequired", "workflowNothingToSendBack", "workflowOutcomeUnknown", "workflowNoDecision",
  "workflowAnswerRequired",
  "masterMissing",
  "configFileTooLarge", "configFileNotYaml", "configFileWrongFormat", "configFileTooNew", "configFileTwoMasters", "configFileRepeats",
  "configExportTooLarge", "configBackupTooLarge", "skillSlugInvalid", "skillPathInvalid", "skillPathRepeated", "skillPathConflict", "skillFileContent",
  "skillNameNotSlug", "skillFolderTaken", "botColorInvalid", "providerUnknown", "skillUnknown", "importDependsOn",
  "deliveryGitMissing", "deliveryRepositoryNotGit", "deliveryRepositoryInsideSonata", "deliveryBaseBranchUnknown",
  "deliveryWorkflowOwnCopy", "deliveryWorkflowGone", "deliveryGuideInvalid", "deliveryTestCommandLines", "deliveryRoleMissing", "deliveryRoleVendorUnknown",
  "deliveryReviewerSameVendor", "deliveryTesterSameVendor", "deliveryRemoteUnknown", "deliveryRemoteUnsupported",
  "deliveryTargetRequired", "deliveryCopyFailed", "deliveryProofNeedsCopies", "deliveryProofStartedWithoutCopy",
  "deliveryNotSet", "deliveryCheckRunning", "deliveryCheckNoBot",
  "deliveryRolesBreakWorkflow", "deliveryRoleNotSet", "deliveryForgeMissing", "deliveryForgeSignedOut",
  "publicationNotAllowed", "publicationBranchMoved", "publicationUnreviewed", "publicationRemoteChanged",
  "publicationClosed", "publicationAmbiguous", "publicationUnderway", "publicationFailed", "publicationProgramFailed",
  "lessonNotFound", "lessonEmpty", "lessonTooLong", "reviewSkipNotAllowed",
  "projectBranchBusy", "projectBranchHeld", "projectBranchPublishing", "projectBranchNone", "deliveryTurnNotHeld",
  "deliveryDiscardMoved", "deliveryDiscardFailed", "deliveryDiscardUnfinished",
  "publicationBranchNotAllowed", "publicationBranchUnreviewed", "publicationBranchUnderway", "publicationBranchMerged",
  "publicationBranchClosed", "publicationNotFastForward", "publicationUpdateFailed", "publicationUpdateProgramFailed",
];
const STATUSES = ["offline", "starting", "idle", "working", "needs_attention", "limited"];

describe("en.json", () => {
  it("has the labels of a picked element", () => {
    for (const key of ["page", "title", "selector", "text", "html"]) expect(en.message.element).toHaveProperty(key);
  });

  it("has a string for every engine system code", () => {
    for (const code of SYSTEM_CODES) expect(en.system).toHaveProperty(code);
  });

  it("has a label for every bot status", () => {
    for (const status of STATUSES) expect(en.status).toHaveProperty(status);
  });

  it("has a text for every error code", () => {
    for (const code of ERROR_CODES) expect(en.errors).toHaveProperty(code);
  });

  it("says an effort refusal about a model in every language", () => {
    for (const file of [en, es, fr, de]) {
      for (const key of ["effortUnknown_model", "effortNotOffered_model"]) {
        expect(file.errors).toHaveProperty(key);
        expect((file.errors as Record<string, string>)[key]).toContain("{{model}}");
      }
    }
  });

  it("has the strings of the bot controls", () => {
    for (const key of ["continue", "cancel", "restart", "title", "dialog", "notRunning"]) {
      expect(en.attention).toHaveProperty(key);
    }
    for (const key of ["cancel", "cancelled", "retry", "retried", "failed"]) expect(en.message).toHaveProperty(key);
  });

  it("has the strings of the rail", () => {
    for (const key of ["board", "newBot", "waitingForYou", "tasks", "archive", "settings"]) {
      expect(en.sidebar).toHaveProperty(key);
    }
    expect(en.sidebar.board).toBe("Tasks");
    expect([en.sidebar.tasks, es.sidebar.tasks, fr.sidebar.tasks, de.sidebar.tasks]).toEqual([
      "Recurring tasks", "Tareas recurrentes", "Tâches récurrentes", "Wiederkehrende Aufgaben",
    ]);
    for (const key of [
      "bots", "showSessions", "hideSessions", "newSession", "collapse", "expand", "threads", "pause", "resume",
      "pausedNote",
    ]) {
      expect(en.sidebar).not.toHaveProperty(key);
    }
    for (const key of ["hideBrowser", "showBrowser"]) expect(en.menu).toHaveProperty(key);
    for (const key of ["hideSidebar", "showSidebar"]) expect(en.menu).not.toHaveProperty(key);
  });

  it("has the strings of the board", () => {
    for (const key of [
      "title", "running", "needsYou", "finished", "newTask", "pause", "resume", "pausedNote", "empty", "emptyColumn",
      "working", "starting", "queued", "paused", "asks", "blocked", "done", "cutOffTurn", "cutOffSent", "background",
      "owes", "moreNeeding", "memberNeedsYou", "answerPlaceholder", "send", "open", "markDone", "markDoneConfirm", "older",
      "markAllDone", "markAllDoneConfirm_one", "markAllDoneConfirm_other", "recurring", "unread", "more", "now",
      "minutes", "hours", "days", "back", "openFull", "close", "handoffs", "noHandoffs", "pickBot",
      "doneColumn", "showDone", "hideDone", "waitingTurn", "waitingLine", "turnHeld",
    ]) {
      expect(en).toHaveProperty(["board", key]);
    }
    expect(en.board.title).toBe("Tasks");
    expect(en.board.back).toBe("← Board");
    expect(en.board.openFull).toBe("Open the full chat");
    expect(en.board.handoffs).toBe("Hand-offs");
    expect(en.board.pickBot).toBe("Bot");
    expect(en.board.pause).toBe("Pause all bots");
    expect(en.board.resume).toBe("Resume all bots");
  });

  it("has the strings of a workflow run on the board, in the drawer and in the chat", () => {
    for (const key of [
      "pickBots", "pickWorkflows", "workflowPaused_visit_cap", "workflowPaused_no_result", "workflowPaused_bot_missing",
      "workflowAnotherRound", "workflowGoOn", "workflowRemind", "workflowStop",
      "workflowPaused_approval", "workflowPaused_decision", "workflowPaused_review_rounds", "workflowPaused_verdict",
      "workflowPaused_not_independent", "workflowPaused_not_independent_unknown", "workflowPaused_not_independent_removed",
      "workflowPaused_not_independent_fixed", "workflowPaused_not_independent_earlier", "workflowApprove",
      "workflowRequestChanges", "workflowApprovalNote", "workflowChangesComment", "workflowApprovalFiles",
      "workflowApprovalText", "workflowApprovalChanged", "workflowApprovalRemoved", "workflowAnswer",
      "workflowOtherAnswer", "workflowWhy",
      "workflowTryAgain", "workflowTryAgainNote", "workflowCheckAgain", "workflowContinueAnyway", "workflowContinueNote",
      "workflowRound", "workflowSendBack", "workflowSendBackNote", "workflowSendBackComment",
    ]) {
      expect(en).toHaveProperty(["board", key]);
    }
    for (const key of ["workflowStep", "workflowReminder", "workflowResult", "workflowFinished"]) {
      expect(en.message).toHaveProperty(key);
    }
    expect(en).toHaveProperty(["workflowStart", "placeholder"]);
  });

  it("counts the older tasks Mark all done takes in the singular and the plural", async () => {
    const t = await i18next.createInstance().init({
      lng: "en",
      resources: { en: { translation: en }, de: { translation: de } },
      interpolation: { escapeValue: false },
    });
    expect(t("board.markAllDoneConfirm", { count: 1 })).toContain("1 older task done?");
    expect(t("board.markAllDoneConfirm", { count: 3 })).toContain("3 older tasks done?");
    expect(t("board.markAllDoneConfirm", { count: 2, lng: "de" })).toContain("2 ältere Aufgaben");
  });

  it("has the strings of a session's chat", () => {
    for (const key of [
      "newSession", "closeSession", "closeSessionConfirm", "removeSession", "removeSessionConfirm",
      "removeSessionCascade_one", "removeSessionCascade_other", "archiveSession", "archiveSessionHint", "rename",
    ]) {
      expect(en.chat).toHaveProperty(key);
    }
    for (const key of ["numbered", "openedBy"]) expect(en.sessions).toHaveProperty(key);
  });

  it("counts the sessions a removal takes in the singular and the plural", async () => {
    const t = await i18next.createInstance().init({
      lng: "en",
      resources: { en: { translation: en }, de: { translation: de } },
      interpolation: { escapeValue: false },
    });
    expect(t("chat.removeSessionCascade", { count: 1 })).toBe("1 session it opened in another bot goes with it.");
    expect(t("chat.removeSessionCascade", { count: 3 })).toBe("3 sessions it opened in other bots go with it.");
    expect(t("chat.removeSessionCascade", { count: 2, lng: "de" })).toContain("2 Sitzungen");
  });

  it("has the strings of the archive", () => {
    for (const key of ["title", "intro", "empty", "archivedOn", "readOnly", "restore", "threads"]) {
      expect(en.archive).toHaveProperty(key);
    }
    expect(en.sidebar).toHaveProperty("archive");
    expect(en.thread).toHaveProperty("archived");
  });

  it("has the strings of the browser panel", () => {
    for (const key of ["title", "back", "forward", "reload", "address", "openInBrowser", "close", "stalled", "hide", "show"]) {
      expect(en.browser).toHaveProperty(key);
    }
  });

  it("has the strings of the recurring tasks", () => {
    for (const key of [
      "title", "intro", "new", "empty", "every_one", "every_other", "next", "off", "last", "never", "removed",
      "skipped", "on", "switch", "runNow", "running", "edit", "delete", "deleteTitle", "deleteConfirm",
    ]) {
      expect(en.tasks).toHaveProperty(key);
    }
    for (const key of [
      "createTitle", "editTitle", "name", "namePlaceholder", "bot", "prompt", "promptHint", "every", "days", "at",
      "startingOn", "create", "creating", "save", "saving", "cancel", "noBots", "nameRequired", "nameTooLong",
      "botRequired", "promptRequired", "everyRange", "timeInvalid", "startInvalid",
    ]) {
      expect(en.taskForm).toHaveProperty(key);
    }
    expect(en.sidebar).toHaveProperty("tasks");
    expect(en.message).toHaveProperty("taskRun");
    for (const key of ["deleteConfirmTasks_one", "deleteConfirmTasks_other"]) expect(en.botForm).toHaveProperty(key);
  });

  it("has the strings of the Delivery setup", () => {
    expect(en.projects).toHaveProperty("deliverySetup");
    for (const key of [
      "title", "intro", "back", "code", "repository", "repositoryHint", "chooseFolder", "baseBranch", "separateCopies",
      "separateCopiesHint", "workflows", "workflowsHint", "workflowsNone", "tests", "testCommand", "testEnvironment",
      "testEnvironmentHint", "browserQa", "bots", "writer", "reviewer", "qa", "roleNone", "rolesHint", "companyUnknown",
      "toolHint", "job", "bot", "tool", "model", "company", "noBot", "does", "doesNothing", "botNotes", "providerSwitch",
      "grokNewConversation", "antigravityNewConversation", "opencodeNewModel", "stepsByWorkflow",
      "youApprove", "setInWorkflow", "defaultModel", "publication", "publicationAllow", "forge", "forge_github", "forge_gitlab", "remote", "target",
      "draftsOnly", "publicationLater", "check", "checking", "checkTaskTitle", "checkOpenTask",
      ...["not_checked", "checking", "passed", "problems", "outdated"].map((status) => `status_${status}`),
      ...["repository", "copy", "roles", "publication", "forge", "tests", "browser"].map((item) => `item_${item}`),
      ...["passed", "failed", "skipped", "already_failing", "warning"].map((result) => `result_${result}`),
      "notReported", "running", "save", "saved", "saveNote", "saveFirst", "mcpServers", "mcpServer",
    ]) {
      expect(en).toHaveProperty(["deliverySetup", key]);
    }
    expect(en.projects.deliverySetup).toBe("Delivery setup");
    expect(en.deliverySetup.title).toBe("Delivery setup");
    expect(en.deliverySetup.checkTaskTitle).toBe("Check delivery setup");
    expect(en.deliverySetup.saveFirst).toBe("Save your changes to check them.");
    expect(en.deliverySetup.mcpServers).toBe("Bots can also use these tools from your own setup: {{names}}");
    expect(en.deliverySetup.item_forge).toBe("Sign-in to {{forge}}");
    expect(en.deliverySetup.publicationLater).toBe(
      "The person running deliveries opens one draft pull request for the project's branch, and updates it when new deliveries are done.",
    );
    expect(en.deliverySetup.separateCopies).toBe("Work in a separate copy of the code");
    expect(en.deliverySetup.result_warning).toBe("Passed, with advice");
    expect(en.deliverySetup).not.toHaveProperty("companyOf");
  });

  it("words a program's failure as the program's words, which the engine quotes", () => {
    expect(en.errors.publicationProgramFailed).toBe("Sonata could not open the draft pull request: {{program}} said {{said}}");
    expect(en.errors.publicationUpdateProgramFailed).toBe(
      "Sonata could not update the draft pull request: {{program}} said {{said}}",
    );
  });

  it("has the strings of a delivery's draft pull request", () => {
    expect(en.publication).toEqual({
      open: "Open a draft pull request",
      opening: "Opening the draft pull request…",
      opened: "Draft pull request opened",
      found: "A pull request was already open",
      behind: "The open pull request doesn't have the reviewed changes yet.",
      view: "View it on {{forge}}",
      failed: "Not published: {{reason}}",
      uncertain: "Sonata can't tell whether the pull request was opened. Check on {{forge}}, then try again.",
      tryAgain: "Try again",
      confirmCreate: "Sonata found no pull request for this branch. Open one now?",
      update_one: "Update pull request ({{count}} new delivery)",
      update_other: "Update pull request ({{count}} new deliveries)",
      updating: "Updating the pull request…",
      updated: "Pull request updated",
      upToDate: "Every finished delivery is in the pull request.",
      missing_one: "{{count}} finished delivery isn't in the pull request yet.",
      missing_other: "{{count}} finished deliveries aren't in the pull request yet.",
      unchanged: "Nothing to update: every finished delivery is already in the pull request.",
      merged: "The pull request was merged. Start a new branch for the next deliveries.",
      closed: "The pull request was closed. Reopen it on {{forge}}, or start a new branch.",
    });
  });

  it("has the strings of the project's branch and of a delivery's turn on it", () => {
    for (const key of ["waitsTurn", "waitsTurnNeedsYou", "waitsHeld", "waitsTidying", "waitsBranch", "waitsQueue", "ahead_one", "ahead_other"]) {
      expect(en).toHaveProperty(["overview", "now", key]);
    }
    for (const key of [
      "held", "heldRewritten", "heldMoved", "heldLeftovers", "heldLeftoversRef", "heldDiscarding", "keep", "discard", "discardConfirm",
      "keepConfirmRewritten", "kept", "discarded",
      "copyHandingOn", "copyHandOnFailed",
    ]) {
      expect(en).toHaveProperty(["overview", key]);
    }
    for (const key of [
      "title", "intro", "deliveries_one", "deliveries_other", "none", "working", "name", "startNew", "startNewConfirm", "startNewUnpublished_one",
      "startNewUnpublished_other", "retiring", "problem", "earlier", "putAway",
    ]) {
      expect(en).toHaveProperty(["overview", "branch", key]);
    }
    expect(en.overview.keep).toBe("Keep changes");
    expect(en.overview.discard).toBe("Discard changes");
    expect(en.overview.branch.startNew).toBe("Start a new branch");
    // A delivery that works on the branch has its commits there before it is counted: the count says "finished".
    expect(en.overview.branch.none).toBe("No finished delivery on it yet.");
    expect(en.overview.branch.working).toBe("“{{title}}” is working on it now.");
    expect(en.overview.heldLeftovers).toBe("This delivery also left unfinished work that isn't on the project's branch. Sonata saved "
      + "it aside: if you keep the changes, only what the delivery committed stays on the branch. Whoever set up this project can "
      + "get the saved work back.");
    expect(en.overview.heldLeftoversRef).toBe("Saved work: {{ref}}");
  });

  it("counts the deliveries of the project's branch in the singular and the plural", async () => {
    const t = await i18next.createInstance().init({
      lng: "en",
      resources: { en: { translation: en }, de: { translation: de } },
      interpolation: { escapeValue: false },
    });
    expect(t("publication.update", { count: 1 })).toBe("Update pull request (1 new delivery)");
    expect(t("publication.update", { count: 2 })).toBe("Update pull request (2 new deliveries)");
    expect(t("overview.now.ahead", { count: 1 })).toBe("1 delivery waits before it");
    expect(t("overview.branch.deliveries", { count: 3 })).toBe("3 finished deliveries on it");
    expect(t("overview.branch.deliveries", { count: 1 })).toBe("1 finished delivery on it");
    expect(t("publication.missing", { count: 1 })).toBe("1 finished delivery isn't in the pull request yet.");
    expect(t("publication.missing", { count: 2, lng: "de" })).toBe("2 fertige Lieferungen sind noch nicht im Pull Request.");
    expect(t("overview.branch.startNewUnpublished", { count: 1 })).toBe("1 finished delivery on this branch isn't in its pull request yet.");
    expect(t("overview.branch.startNewUnpublished", { count: 2, lng: "de" })).toContain("2 fertige Lieferungen");
  });

  it("has the strings of the Lessons list and a delivery's suggested lessons", () => {
    expect(en.lessons).toMatchObject({
      title: "Lessons",
      intro: "Short notes for the bots of later deliveries. Only the ones you keep are sent.",
      suggested: "Suggested by @{{bot}}",
      byUser: "Written by you",
      notSent: "Not sent: only the {{count}} newest go to the bots",
      retired: "Retired",
      empty: "No lessons yet. A reviewer suggests one when a change it asked for taught something.",
    });
    for (const key of ["keep", "discard", "edit", "retire", "delete", "add"]) expect(en.lessons).toHaveProperty(key);
    expect(en.workflowEditor.keepsLessons).toBe("The reviewer may suggest lessons for later work");
  });

  it("has the strings of the problems bots reported, which quote the bot's words in each language's marks", async () => {
    expect(en.overview.problems).toMatchObject({
      title: "Problems bots reported",
      by: "@{{bot}} reported",
      onCard: "@{{bot}} reported a problem: “{{text}}”",
      dismiss: "Dismiss",
    });
    expect([es, fr, de].map(file => file.overview.problems.onCard.match(/.\s?\{\{text\}\}\s?.$/)?.[0])).toEqual([
      "«{{text}}»", "« {{text}} »", "„{{text}}“",
    ]);
    const t = await i18next.createInstance().init({
      lng: "en",
      resources: { en: { translation: en }, de: { translation: de } },
      interpolation: { escapeValue: false },
    });
    expect(t("overview.problems.reported", { count: 1, date: "today" })).toBe("Reported on today");
    expect(t("overview.problems.reported", { count: 3, date: "today" })).toBe("Reported 3 times, last on today");
    expect(t("overview.problems.more", { count: 2 })).toBe("2 more problems");
    expect(t("overview.problems.more", { count: 1, lng: "de" })).toBe("1 weiteres Problem");
  });

  it("has the strings of a task's review depth", () => {
    expect([en.work.reviewDepth, en.work.reviewDepth_one, en.work.reviewDepth_none]).toEqual([
      "Review", "One reviewer", "No review",
    ]);
    expect(en.proposal.reviewDepth).toBe("@{{bot}} suggests: {{depth}}");
    expect(en.deliverySetup.allowNoReview).toBe("Tasks may skip the review of small changes");
    expect(en.deliverySetup.allowNoReviewHint).toBe("The writer's own test run then stands in for the review.");
    expect(en.system.review_not_skipped).toBe(
      "The task asked for no review, but @{{bot}} handed in no clean, passing run of the project's tests, so @{{reviewer}} reviews the change.",
    );
    expect(en.system.review_not_skipped_code_changed).toBe(
      "The task asked for no review, but the code changed after @{{bot}}'s test run, so @{{reviewer}} reviews the change.",
    );
    expect(en.overview.reviewSkipped).toBe("Review skipped: the task asked for none. @{{bot}}'s tests passed.");
    expect(en.system.workflow_finished_review_skipped).toBe(
      "{{name}} finished at step {{step}}. Review skipped: the task asked for none. @{{bot}}'s tests passed.",
    );
    expect(en.overview.testFirst).toBe("Test first: {{command}} failed before the fix and passes after it.");
    expect(en.overview.testChanged).toBe("The fix also changed the test: {{files}}");
    expect(en.errors.workflowProofNeedsReceipt).toBe("Step {{step}} can prove a defect with a test only if it hands in a receipt.");
    expect(en.board.visitSkipped).toBe("Skipped");
  });

  it("has the strings of the Development pack's update", () => {
    expect(en.builtinPack.retired).toBe("No longer part of the pack, and removed: {{workflows}}");
    expect(en.builtinPack.oldBatches).toBe(
      "These tasks use the earlier pack and stop working after the update: {{tasks}}. Finish or cancel them first if you can.",
    );
    expect(en.builtinPack).toHaveProperty("unused");
  });

  it("has the bot editor's advice on the AI company rules", () => {
    for (const key of ["companyRuleBreaks", "companyRuleUnknown", "deliveryRoleBreaks"]) {
      expect(en.botForm).toHaveProperty(key);
    }
    expect(en.botForm.companyRuleBreaks).toBe(
      "{{workflow}}: {{step}} and {{other}} would both use {{vendor}}. Runs go on; a check from another AI company catches more mistakes.",
    );
  });

  it("has the strings of picking an element", () => {
    for (const key of ["pick", "stopPick", "pickUnavailable", "pickNoChat", "pickRefused"]) expect(en.browser).toHaveProperty(key);
    for (const key of ["to", "hint", "placeholder", "keys", "send", "sending", "failed", "noTarget", "tooLong"]) {
      expect(en).toHaveProperty(["pick", key]);
    }
    expect(en.pick).not.toHaveProperty("changed");
  });
});

describe("the project folder hints", () => {
  for (const [code, file] of [["en", en], ["es", es], ["fr", fr], ["de", de]] as const) {
    it(`${code}.json counts Master among the Sonata bots`, () => {
      expect(file.setup.projectHint).toContain("Master");
      expect(file.settings.projectHint).toContain("Master");
    });
  }
  it("describe the first project's directory and default provider", () => {
    expect(en.setup.projectHint).toContain("source directory and default AI provider");
    expect(en.settings.projectHint).toContain("Master and bots it creates");
    expect(en.settings.projectHint).not.toContain("eight");
  });
});

describe("the Development pack's requirements", () => {
  for (const [code, file] of [["en", en], ["es", es], ["fr", fr], ["de", de]] as const) {
    it(`${code}.json no longer says the coordinator checks browser tools`, () => {
      expect(file.builtinPack.requirements).not.toMatch(/coordinat|koordinat/i);
      expect(file.builtinPack.requirements.toLocaleLowerCase(code)).toContain(file.deliverySetup.title.toLocaleLowerCase(code));
    });
  }
});

describe("Delivery setup refusals", () => {
  it("name the role whose bot left the project, and say a ticked workflow was deleted", () => {
    expect(en.errors.deliveryRoleMissing).toBe(
      "The bot chosen for “{{role}}” is no longer in this project. Choose another in Delivery setup.",
    );
    expect(en.errors.deliveryWorkflowGone).toBe("A workflow ticked here was deleted. Tick the workflows again.");
  });
});

/** Which AI companies the bots use only advises: one company is enough to work. */
describe("the AI company advice", () => {
  const advice = (file: typeof en) => [
    file.builtinPack.requirements,
    file.board.workflowPaused_not_independent,
    file.board.workflowPaused_not_independent_unknown,
    file.board.workflowPaused_not_independent_earlier,
    file.notifications.workflowPaused_not_independent,
    file.botForm.companyRuleBreaks,
    file.botForm.deliveryRoleBreaks,
    file.botForm.companyRuleUnknown,
    file.workflowEditor.independentOf,
    file.errors.workflowIndependentTarget,
    file.errors.workflowVendorUnknown,
    file.errors.workflowSameVendor,
    file.errors.workflowSameRole,
    file.errors.deliveryRoleVendorUnknown,
    file.errors.deliveryRolesBreakWorkflow,
    file.errors.deliveryReviewerSameVendor,
    file.errors.deliveryTesterSameVendor,
    file.deliverySetup.rolesHint,
  ];
  const required = { en: /\bmust\b|\bneeds?\b/i, es: /\bdeben?\b|necesita/i, fr: /\bdoi(t|vent)\b|exige/i, de: /\bmüssen\b|\bmuss\b|verlangt/i };

  for (const [code, file] of [["en", en], ["es", es], ["fr", fr], ["de", de]] as const) {
    it(`${code}.json never says a bot must use another AI company`, () => {
      for (const text of advice(file)) expect(text).not.toMatch(required[code]);
    });

    it(`${code}.json names the Delivery setup's jobs as its screen does`, () => {
      expect(file.errors.deliveryReviewerSameVendor).toContain(file.deliverySetup.reviewer);
      expect(file.errors.deliveryTesterSameVendor).toContain(file.deliverySetup.qa);
    });
  }

  it("says in en.json that work goes on, and that a check from another company catches more", () => {
    expect(en.errors.workflowSameVendor).toBe(
      "{{step}} and {{other}} both use {{vendor}}. The workflow runs either way, but a check from another AI company catches more mistakes: if you have a bot from another company, choose it for one of them.",
    );
    expect(en.errors.deliveryReviewerSameVendor).toBe(
      "The bot that reviews the code uses {{vendor}}, like the bot that writes it. Deliveries run either way; a reviewer from another AI company catches more mistakes. To change it, choose another tool or bot for Reviews the code.",
    );
    expect(en.notifications.workflowPaused_not_independent).toBe(
      "{{step}} is still paused by an earlier version of Sonata. Choose Check again to go on.",
    );
    expect(en.workflowEditor.independentOf).toBe("Ideally a different AI company than");
    expect(en.board.workflowPaused_not_independent_earlier).toBe(
      "An earlier version of Sonata paused {{step}} over the AI companies of its bots. Sonata no longer waits for this: choose Check again to go on.",
    );
  });
});

describe("the Delivery setup's name", () => {
  for (const [code, file] of [["en", en], ["es", es], ["fr", fr], ["de", de]] as const) {
    it(`${code}.json gives the screen the name its errors use`, () => {
      const name = file.deliverySetup.title.toLocaleLowerCase(code);
      expect(file.projects.deliverySetup).toBe(file.deliverySetup.title);
      expect(file.errors.deliveryNotSet.toLocaleLowerCase(code)).toContain(name);
      expect(file.botForm.companyRuleUnknown.toLocaleLowerCase(code)).toContain(name);
      expect(file.botForm.deliveryRoleBreaks.toLocaleLowerCase(code)).toContain(name);
      for (const text of [
        file.errors.deliveryRoleMissing,
        file.errors.deliveryRoleNotSet,
        file.errors.workflowSameRole,
        file.workflowEditor.roleUnset,
      ]) {
        expect(text.toLocaleLowerCase(code)).toContain(name);
      }
    });
  }
});

describe("a delivery's title inside the Overview's sentences", () => {
  // Each file quotes a name inside a sentence its own way, as it quotes a chat's name: “…” in English, «…» in Spanish,
  // „…“ in German, « … » in French.
  const TITLED = ["overview.now.waitsTurn", "overview.now.waitsTurnNeedsYou", "overview.now.waitsHeld", "overview.now.waitsTidying",
    "overview.discardConfirm", "overview.keepConfirmRewritten", "overview.branch.working"];
  const TASKED = ["errors.projectBranchBusy", "errors.projectBranchHeld"];
  for (const [code, file] of [["en", en], ["es", es], ["fr", fr], ["de", de]] as const) {
    it(`${code}.json quotes it as it quotes a chat's name`, () => {
      const [before, after] = file.chat.closeSessionConfirm.split("{{name}}");
      const opening = before.match(/[“«„] ?$/)?.[0], closing = after.match(/^ ?[”»“]/)?.[0];
      expect(opening && closing, "the chat's name is quoted").toBeTruthy();
      const quoted = (name: string) => `${opening}{{${name}}}${closing}`;
      for (const path of TITLED) expect(valueAt(file, path), path).toContain(quoted("title"));
      for (const path of TASKED) expect(valueAt(file, path), path).toContain(quoted("task"));
    });
  }
  it("quotes it in the engine's English refusals as en.json does", () => {
    expect(en.errors.projectBranchBusy).toBe("Sonata can't start a new branch while “{{task}}” is working on this one. Try again when it's done.");
    expect(en.errors.projectBranchHeld).toBe("Keep or discard the changes of “{{task}}” before you start a new branch.");
  });
});

describe("the refusals of a workflow that proves a defect", () => {
  for (const [code, file] of [["en", en], ["es", es], ["fr", fr], ["de", de]] as const) {
    it(`${code}.json quote the Delivery setup's label for the separate copy of the code`, () => {
      for (const text of [file.errors.deliveryProofNeedsCopies, file.errors.deliveryProofStartedWithoutCopy]) {
        expect(text).toContain(file.deliverySetup.separateCopies);
      }
    });
  }
});

function keyPaths(value: unknown, prefix = ""): string[] {
  if (typeof value !== "object" || value === null) return [prefix];
  return Object.entries(value)
    .flatMap(([k, v]) => keyPaths(v, prefix ? `${prefix}.${k}` : k))
    .sort();
}

function valueAt(value: unknown, path: string): unknown {
  return path.split(".").reduce<unknown>((v, part) => (v as Record<string, unknown>)[part], value);
}

function placeholders(text: string): string[] {
  return [...text.matchAll(/\{\{(\w+)\}\}/g)].map((m) => m[1]).sort();
}

describe("es, fr and de", () => {
  const paths = keyPaths(en);
  for (const [code, file] of [["es", es], ["fr", fr], ["de", de]] as const) {
    it(`${code}.json has the keys of en.json, no empty value, and the same placeholders`, () => {
      expect(keyPaths(file)).toEqual(paths);
      for (const path of paths) {
        const text = valueAt(file, path);
        expect(typeof text === "string" && text.trim().length > 0, `${code}: ${path} is empty`).toBe(true);
        expect(placeholders(text as string), `${code}: ${path} placeholders`).toEqual(
          placeholders(valueAt(en, path) as string),
        );
      }
    });
  }
});
