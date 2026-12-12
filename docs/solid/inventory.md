# Reference UI at de25fbf

| Module under app/src | Components and custom hooks |
|---|---|
| App.tsx | App |
| components/AboutView.tsx | AboutView |
| components/ArchiveView.tsx | ArchiveView |
| components/ArchivedSessionView.tsx | ArchivedSessionView |
| components/AttentionCard.tsx | AttentionCard |
| components/Board.tsx | Board |
| components/BotForm.tsx | BotForm |
| components/BotsView.tsx | BotsView |
| components/BrowserPanel.tsx | BrowserPanel |
| components/BuiltinPackInstaller.tsx | BuiltinPackInstaller |
| components/Chat.tsx | Chat |
| components/Composer.tsx | Composer |
| components/DeliverySetup.tsx | DeliverySetup, BotControls, StepWho, Toggle |
| components/HerdrCheck.tsx | HerdrCheck |
| components/ImportPanel.tsx | ImportPanel |
| components/ImportProviders.tsx | ModelInput, ImportProvidersForm |
| components/ImportResult.tsx | ImportResult |
| components/LessonsPanel.tsx | useChange, LessonQuote, LessonsPanel, LessonRow, SuggestedLessons |
| components/MessageItem.tsx | MessageItem |
| components/MessageLink.tsx | MessageLink |
| components/OnboardingView.tsx | OnboardingView |
| components/OrchestrationCard.tsx | OrchestrationSummary, OrchestrationTaskCard, OrchestrationTaskDetails |
| components/PanelGlyph.tsx | PanelGlyph |
| components/PartsPanel.tsx | usePartsPlans, PartsPanel |
| components/PlanReviewDetails.tsx | PlanReviewDetails |
| components/ProblemsPanel.tsx | ProblemQuote, ProblemsPanel, DeliveryProblems |
| components/ProjectBranchPanel.tsx | ProjectBranchPanel, CurrentBranch |
| components/ProjectForm.tsx | ProjectForm |
| components/ProjectOverview.tsx | useSetUp, ProjectOverview, DeliveryCard, WaitsLine, HeldChanges |
| components/ProjectsView.tsx | ProjectsView |
| components/ProposalCard.tsx | ProposalCard |
| components/ProviderChecks.tsx | ProviderChecks |
| components/PublicationPanel.tsx | PublicationPanel, ForgeLink, TaskPublication |
| components/Rail.tsx | Rail |
| components/ReceiptDetails.tsx | ReceiptDetails |
| components/RestoreTaskButton.tsx | RestoreTaskButton |
| components/SessionName.tsx | SessionName, SessionNameInput |
| components/SettingsPage.tsx | SettingsPage |
| components/SettingsView.tsx | SettingsView |
| components/SetupView.tsx | SetupView |
| components/SkillForm.tsx | SkillForm |
| components/SkillsView.tsx | SkillsView |
| components/TaskCard.tsx | TaskCard, Trail, RunningBody, QuestionBody, DialogBody, CutOffBody, FinishedBody |
| components/TaskDrawer.tsx | DrawerChatLayout, TaskDrawer, TaskLine, RunPanel, HandoffList |
| components/TaskForm.tsx | TaskForm |
| components/TasksView.tsx | TasksView |
| components/TerminalView.tsx | TerminalView |
| components/ThreadView.tsx | ThreadView |
| components/UpdatePrompt.tsx | UpdatePrompt |
| components/WorkBoard.tsx | WorkBoard |
| components/WorkItemForm.tsx | WorkItemForm |
| components/WorkItemReceipts.tsx | WorkItemReceipts |
| components/WorkflowEditor.tsx | WorkflowEditor |
| components/WorkflowImportPanel.tsx | WorkflowImportPanel |
| components/WorkflowMap.tsx | useNodeSizes, StartNode, DoneNode, StepNode, OutcomeEdge, MapView, WorkflowMap |
| components/WorkflowPause.tsx | WorkflowPause, useChatText, ApprovalBlock, DecisionBlock, RoundsBlock, TryAgainBlock, StopRun |
| components/WorkflowsView.tsx | WorkflowsView |
| components/ui.tsx | Icon, Button, PageHeader, EditorSection, Field, StatusBadge, ActionMenu, PropertyButton, Dialog, DialogHeader |
| components/useAct.ts | useAct |
| components/useBoardData.ts | useBoardData |
| components/useEffortLevels.ts | useEffortLevels |
| components/useFormGuard.ts | useFormGuard |
| components/useLessons.ts | useLessons |
| components/useProblems.ts | useProblems |
| components/useProjectOverview.ts | useProjectOverview |
| components/useWorkItems.ts | useWorkItems |
| hub/Dashboard.tsx | Dashboard |
| hub/Graph.tsx | Graph |
| hub/Plans.tsx | PlanDetail, Plans |
| hub/Quality.tsx | Lessons, PlanRounds, ReviewDetail, Reviews |
| hub/Roadmap.tsx | Progress, useChange, Editor, DeliveryRow, FeatureDetail, Roadmap |
| hub/Runs.tsx | Answer, Run, Runs |
| hub/Specifications.tsx | Diff, Approval, RequirementDetail, Stages, Document, Specifications |
| hub/WorkflowHub.tsx | WorkflowHub |
| hub/shared.tsx | useHub, useMounted, useRead, Feedback, DateTime, Status, Search, Select, Day, Views, Records, Markdown, Evidence, Result, Trace |
| main.tsx | Application mount |
| pickbox/box.ts | Picker key handling |
| pickbox/main.ts | Native pick overlay |
| projectContext.tsx | useProjectApi, useProject |
| updates.ts | useUpdates |

## Acceptance journeys

The [reference cases](tests.json) list individual behaviors by suite. Keep the same names through migration. Use the [benchmark and coverage audit](../../scripts/ui-bench/README.md) to compare candidates. Each row also needs interactive verification.

| Area | Journeys |
|---|---|
| Application | Fresh setup, missing providers, retry and recovery, existing projects, language and palette changes, native menu navigation, update prompts and About |
| Projects | Switch, create, edit and archive, return to a task by ID, manage branch and worktree changes, keep projects isolated |
| Board | Toggle Pending and Done, pause, create nested tasks, show direct progress, dependencies and held turns, start, cancel, review, retry, answer, finish, archive and restore |
| Conversations | Open drawer, follow handoffs and threads, expand, return, scroll independently, attach and drop files, send concurrently, recover failed drafts, remove or rename sessions, approve proposals and inspect receipts |
| Native tools | Open, resize and close browser, follow external links with modifiers, pick and comment, cancel, open and close terminal, switch theme and session |
| Schedules | Create, edit, run and remove recurring tasks, inspect history |
| Definitions | Create, import, edit, lay out, connect, validate, save, reopen, execute and inspect workflows with loops, approvals, roles and skipped steps |
| Delivery | Set up delivery, open dashboard, filter history, follow runs, plan and review, resolve decisions, edit milestones and specifications, inspect evidence, lessons and problems, publish |
| Administration | Configure bots, providers, effort, skills, settings and imports, check exports, warnings, dirty forms, keyboard focus and recovery |

## SOL-01 measurements

The original build passed strict TypeScript and all 1,037 tests in 70 files. The four initial JavaScript assets total 1,585.72 kB before compression. Chrome 158 and Playwright WebKit 27.2 completed the synthetic workload and 144 combined reference captures. Three example images are retained here. The other captures are local under scripts/ui-bench/results/base.

[Raw smoke measurements](reference.jsonl) cover one macOS release probe launch per size. At 200 and 500 tasks respectively, typing used 511.3 and 751.0 ms of WebContent CPU. Mixed activity used 508.0 and 700.5 ms. Background events caused 2,000 and 5,000 card calls. These values establish reproducibility only. Rerun both builds for acceptance.
