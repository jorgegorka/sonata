import SettingsPage, { type SettingsTab } from "./SettingsPage";
import OnboardingView from "./OnboardingView";
import { lazy, Loading } from "solid-js";
import WorkflowHub from "./hub/WorkflowHub";
const BotForm = lazy(() => import("./BotForm"));
const SettingsView = lazy(() => import("./SettingsView"));
const SkillsView = lazy(() => import("./SkillsView"));
const SkillForm = lazy(() => import("./SkillForm"));
const DeliverySetup = lazy(() => import("./DeliverySetup"));
const ArchiveView = lazy(() => import("./ArchiveView"));
const BotsView = lazy(() => import("./BotsView"));
const TasksView = lazy(() => import("./TasksView"));
const WorkflowEditor = lazy(() => import("./WorkflowEditor"));
import TaskForm from "./TaskForm";
import type { TaskCreation } from "./WorkItemForm";
import { gridColumns } from "../browser";
import BrowserPanel from "./BrowserPanel";
import { createBrowserController } from "./browserController";
import Conversation, { type ConversationActions } from "./Conversation";
import { isChat } from "../selection";
import Board from "./Board";
import { createEffect, createMemo, createSignal, For, Match, onSettled, Show, Switch } from "solid-js";
import { api } from "../api";
import { errorMessage } from "../errors";
import type { Selection } from "../selection";
import { ProjectContext } from "./context";
import { createApplication, createProjectStore } from "./stores";
import { subscribe } from "./resources";
import { createUpdates, updateIsVisible } from "./updates";
import i18n, { t } from "./i18n";
import { Button, Icon } from "./ui";
import UpdatePrompt from "./UpdatePrompt";
import AboutView from "./AboutView";
import ProjectsView from "./ProjectsView";
import Rail from "./Rail";

type Page =
  | Selection
  | { kind: "overview" | "board" | "bots" | "tasks" | "archive" | "about" | "onboarding" }
  | { kind: "settings"; tab?: SettingsTab }
  | { kind: "workflows"; definitions?: boolean }
  | { kind: "projects"; adding: boolean }
  | { kind: "delivery" | "editSkill" | "editBot" | "editTask" | "editWorkflow"; id: string };

export default function App() {
  const [error, setError] = createSignal<string | null>(null);
  const fail = (reason: unknown) => setError(errorMessage(t, reason));
  const app = createApplication(fail);
  const [page, navigate] = createSignal<Page>({ kind: "overview" });
  const selection = createMemo(() => {
    const route = page();
    return isChat(route) ? route : null;
  });
  const updates = createUpdates(() => !!app.settings());
  const [archiving, setArchiving] = createSignal<string | null>(null);
  const [followed, setFollowed] = createSignal<string | undefined>(undefined);
  const panel = createBrowserController(app.selected, selection, () => updateIsVisible(updates()), fail, archiving);
  const [opening, setOpening] = createSignal<{ itemId?: string; sessionId?: string } | null>(null);
  let sequence = 0;
  const [creation, setCreation] = createSignal<TaskCreation | null>(null);
  function createTask(input: Omit<TaskCreation, "id">) {
    navigate({ kind: "board" });
    setCreation({ ...input, id: ++sequence });
  }
  createEffect(
    () => [app.selected()?.id, page().kind] as const,
    ([, kind]) => {
      if (kind !== "board") {
        setCreation(null);
        setOpening(null);
      }
    },
  );
  const conversation: ConversationActions = {
    onError: fail,
    onOpen: navigate,
    onArchiving: setArchiving,
    get focusSession() {
      return followed();
    },
    onProposal: (proposal) => {
      const flow = app
        .selected()
        ?.workflows.list()
        .find((w) => w.name === proposal.workflow);
      createTask({
        executor: flow && { kind: "workflow", id: flow.id },
        title: proposal.title,
        instructions: proposal.request,
        files: proposal.files,
        drafted: { bot: proposal.bot, workflow: proposal.workflow, review: proposal.review },
      });
    },
    onBack: (kind) => navigate({ kind }),
    onEdit: (id) => navigate({ kind: "editBot", id }),
    onBrowser: (route, url) => {
      navigate(route);
      panel.open(url);
    },
    get browserOpen() {
      return panel.state().open;
    },
  };
  const active = createMemo(() => app.projects.list().filter((p) => !p.archived_at));
  const firstRun = () => !app.settings()?.setup_done || !!app.settings()?.onboarding_pending;
  createEffect(
    () => app.settings()?.language_resolved,
    (language) => {
      if (language) void i18n.changeLanguage(language).catch(fail);
    },
  );
  onSettled(() => {
    const stopSettings = subscribe<void>(api.onOpenSettings, () => navigate({ kind: "settings" }), fail);
    const stopAbout = subscribe<void>(api.onOpenAbout, () => navigate({ kind: "about" }), fail);
    return () => {
      stopSettings();
      stopAbout();
    };
  });
  function select(id: string) {
    setFollowed(undefined);
    app.select(id);
    navigate({ kind: "overview" });
  }
  function changed(id?: string) {
    const previous = app.selected();
    void app.refreshProjects().then(() => {
      if (id && (previous === app.selected() || (!previous && app.selected()?.id === id)) && app.storeFor(id))
        select(id);
    });
  }
  const skills = () => navigate({ kind: "settings", tab: "skills" });
  const onboarding = (initial: boolean) => (
    <OnboardingView
      firstRun={initial}
      providers={app.providers()}
      onCheckProviders={app.checkProviders}
      onDone={async (show) => {
        const current = app.selected();
        await Promise.all([app.refreshProjects(), app.refreshSkills(), app.refreshSettings()]);
        if (initial && app.storeFor("default")) app.select("default");
        if (!initial && (current !== app.selected() || page().kind !== "onboarding")) return;
        void app.selected()?.refresh();
        navigate({ kind: show ? "workflows" : initial ? "overview" : "settings" });
      }}
    />
  );
  function Setup() {
    const initial = app.storeFor("default") ?? createProjectStore("default", fail);
    return (
      <ProjectContext value={initial}>
        <main class="main setup-page">
          {banner()}
          {onboarding(true)}
        </main>
      </ProjectContext>
    );
  }
  const projects = (adding: boolean) => (
    <ProjectsView
      projects={app.projects.list()}
      adding={adding}
      onChanged={changed}
      onClose={() => navigate({ kind: "overview" })}
      onError={fail}
      onDeliverySetup={(project) => navigate({ kind: "delivery", id: project.id })}
    />
  );
  const banner = () =>
    error() && (
      <div class="error" role="alert" onClick={() => setError(null)}>
        {error()}
      </div>
    );
  return (
    <Show when={app.settings() && app.ready()} fallback={<main class="main">{banner()}</main>}>
      <Show when={!firstRun()} fallback={<Setup />}>
        <Show when={page().kind !== "onboarding" && updateIsVisible(updates()) && updates()}>
          {(state) => <UpdatePrompt state={state()} onError={fail} />}
        </Show>
        <div
          class="app"
          style={panel.shown() ? { "grid-template-columns": gridColumns(panel.state().width) } : undefined}
        >
          <Rail
            boardOpen={page().kind === "board"}
            botsOpen={["bots", "editBot"].includes(page().kind)}
            overviewOpen={page().kind === "overview"}
            workflowsOpen={["workflows", "editWorkflow"].includes(page().kind)}
            tasksOpen={["tasks", "editTask"].includes(page().kind)}
            archiveOpen={page().kind === "archive"}
            settingsOpen={["settings", "editSkill"].includes(page().kind)}
            onOverview={() => navigate({ kind: "overview" })}
            onBoard={() => navigate({ kind: "board" })}
            onBots={() => navigate({ kind: "bots" })}
            onWorkflows={() => navigate({ kind: "workflows" })}
            onTasks={() => navigate({ kind: "tasks" })}
            onArchive={() => navigate({ kind: "archive" })}
            onSettings={() => navigate({ kind: "settings" })}
          />
          <main class="main">
            <header class="project-header">
              <div class="project-switcher">
                <Show when={active().length > 1} fallback={<strong>{active()[0]?.name ?? t("projects.none")}</strong>}>
                  <label>
                    <span class="sr-only">{t("projects.select")}</span>
                    <select
                      aria-label={t("projects.select")}
                      value={app.selected()?.id ?? ""}
                      onChange={(event) => select(event.currentTarget.value)}
                    >
                      <For each={active()}>
                        {(project) => (
                          <option value={project.id}>
                            {project.name}
                            {app.needsAttention(project.id) ? ` · ${t("sidebar.waitingForYou")}` : ""}
                          </option>
                        )}
                      </For>
                    </select>
                  </label>
                </Show>
              </div>
              <div class="header-actions">
                <Button variant="ghost" onClick={() => navigate({ kind: "projects", adding: true })}>
                  <Icon name="plus" />
                  {t("projects.add")}
                </Button>
                <Button variant="ghost" onClick={() => navigate({ kind: "projects", adding: false })}>
                  <Icon name="folder" />
                  {t("projects.manage")}
                </Button>
              </div>
            </header>
            {banner()}
            <Show when={app.selected()} keyed fallback={projects(false)}>
              {(project) => (
                <ProjectContext value={project}>
                  <Loading>
                  <Switch>
                    <Match when={page().kind === "board"}>
                      <Board
                        {...conversation}
                        paused={app.paused()}
                        limits={app.limits()}
                        onError={fail}
                        opening={opening()}
                        onOpened={() => setOpening(null)}
                        creation={creation()}
                        onCloseCreation={() => setCreation(null)}
                        onCreate={(parent) => createTask({ parent })}
                      />
                    </Match>
                    <Match when={selection()} keyed>
                      {(route) => <Conversation {...conversation} selection={route} />}
                    </Match>
                    <Match when={page().kind === "delivery" && page()} keyed>
                      {(route) => {
                        if (route.kind !== "delivery") return null;
                        const target = app.storeFor(route.id);
                        if (!target) return projects(false);
                        return (
                          <ProjectContext value={target}>
                            <DeliverySetup
                              project={app.projects.byId[target.id]}
                              bots={target.bots.list()}
                              workflows={target.workflows.list()}
                              providers={app.providers()}
                              chatting={target.sessions
                                .list()
                                .filter((s) => !s.archived_at)
                                .map((s) => s.bot_id)}
                              onBotSaved={(bot) => target.dispatch({ type: "bot_updated", bot })}
                              onBack={() => navigate({ kind: "projects", adding: false })}
                              onOpenTask={(itemId) => {
                                app.select(target.id);
                                setOpening({ itemId });
                                navigate({ kind: "board" });
                              }}
                            />
                          </ProjectContext>
                        );
                      }}
                    </Match>
                    <Match when={["overview", "workflows"].includes(page().kind)}>
                      <WorkflowHub
                        entry={page() as { kind: "overview" } | { kind: "workflows"; definitions?: boolean }}
                        projectName={app.projects.byId[project.id]?.name}
                        sessions={project.sessions.list()}
                        onError={fail}
                        onBoard={() => navigate({ kind: "board" })}
                        onOpenTask={(item) => {
                          setOpening({ itemId: item.id });
                          navigate({ kind: "board" });
                        }}
                        workflows={project.workflows.list()}
                        bots={project.bots.list()}
                        onNew={() => navigate({ kind: "editWorkflow", id: "" })}
                        onEdit={(id) => navigate({ kind: "editWorkflow", id })}
                        onDeliverySetup={() => navigate({ kind: "delivery", id: project.id })}
                        onImported={() => {
                          void project.refresh();
                          void app.refreshSkills();
                        }}
                        onRequested={(sent) => {
                          project.receive({ type: "session_added", session: sent.session });
                          project.receive({ type: "message_added", message: sent.message });
                          if (app.selected() !== project) return;
                          setFollowed(sent.session.id);
                          setOpening({ sessionId: sent.session.id });
                          navigate({ kind: "board" });
                        }}
                      />
                    </Match>
                    <Match when={page().kind === "editWorkflow" && page()} keyed>
                      {(route) => {
                        if (route.kind !== "editWorkflow") return null;
                        const close = () => navigate({ kind: "workflows", definitions: true });
                        return (
                          <Loading>
                            <WorkflowEditor
                              workflow={project.workflows.byId[route.id] ?? null}
                              bots={project.bots.list()}
                              otherNames={project.workflows
                                .list()
                                .filter((w) => w.id !== route.id)
                                .map((w) => w.name)}
                              onCancel={close}
                              onSaved={() => {
                                void project.reloadWorkflows();
                                close();
                              }}
                            />
                          </Loading>
                        );
                      }}
                    </Match>
                    <Match when={page().kind === "about"}>
                      <AboutView onError={fail} />
                    </Match>
                    <Match when={page().kind === "projects" && page()} keyed>
                      {(route) => projects(route.kind === "projects" && route.adding)}
                    </Match>
                    <Match when={page().kind === "onboarding"}>{onboarding(false)}</Match>
                    <Match when={page().kind === "settings" && page()} keyed>
                      {(route) => {
                        if (route.kind !== "settings") return null;
                        return (
                          <SettingsPage
                            tab={route.tab ?? "settings"}
                            onTab={(tab) => navigate({ kind: "settings", tab })}
                          >
                            {route.tab === "skills" ? (
                              <SkillsView
                                skills={app.skills.list()}
                                onNew={() => navigate({ kind: "editSkill", id: "" })}
                                onOpen={(id) => navigate({ kind: "editSkill", id })}
                                onImported={async (skill) => {
                                  await app.refreshSkills();
                                  if (project === app.selected() && page() === route && app.skills.byId[skill.id])
                                    navigate({ kind: "editSkill", id: skill.id });
                                }}
                                onError={fail}
                              />
                            ) : (
                              <SettingsView
                                onPersonalize={() => navigate({ kind: "onboarding" })}
                                providers={app.providers()}
                                onCheckProviders={app.checkProviders}
                                onBotsChanged={() => {
                                  void project.refresh();
                                  void app.refreshSkills();
                                }}
                                onError={fail}
                              />
                            )}
                          </SettingsPage>
                        );
                      }}
                    </Match>
                    <Match when={page().kind === "editSkill" && page()} keyed>
                      {(route) => {
                        if (route.kind !== "editSkill") return null;
                        const done = () => {
                          void app.refreshSkills();
                          if (page() === route && project === app.selected()) skills();
                        };
                        return (
                          <SkillForm
                            skill={app.skills.byId[route.id]}
                            onCancel={skills}
                            onSaved={done}
                            onDeleted={done}
                            onError={fail}
                          />
                        );
                      }}
                    </Match>
                    <Match when={page().kind === "editBot" && page()} keyed>
                      {(route) => {
                        if (route.kind !== "editBot") return null;
                        const close = () => {
                          if (page() === route && project === app.selected()) navigate({ kind: "bots" });
                        };
                        return (
                          <BotForm
                            defaultProvider={app.projects.byId[project.id]?.default_provider ?? undefined}
                            bot={project.bots.byId[route.id]}
                            bots={project.bots.list()}
                            providers={app.providers()}
                            skills={app.skills.list()}
                            taskCount={project.tasks.list().filter((t) => t.bot_id === route.id).length}
                            onError={fail}
                            onCancel={close}
                            onSaved={(bot) => {
                              project.dispatch({ type: route.id ? "bot_updated" : "bot_created", bot });
                              void app.refreshSkills();
                              close();
                            }}
                            onDeleted={(botId) => {
                              project.dispatch({ type: "bot_deleted", botId });
                              void app.refreshSkills();
                              void project.reloadTasks();
                              close();
                            }}
                          />
                        );
                      }}
                    </Match>
                    <Match when={page().kind === "bots"}>
                      <BotsView
                        bots={project.bots.list()}
                        sessions={project.sessions.list()}
                        onOpen={(id) => navigate({ kind: "editBot", id })}
                        onNew={() => navigate({ kind: "editBot", id: "" })}
                      />
                    </Match>
                    <Match when={["tasks", "editTask"].includes(page().kind)}>
                      <TasksView
                        tasks={project.tasks.list()}
                        bots={project.bots.list()}
                        sessions={project.sessions.list()}
                        onOpenSession={(id) => navigate({ kind: "session", id })}
                        onError={fail}
                        onEdit={(id) => navigate({ kind: "editTask", id })}
                        onNew={() => navigate({ kind: "editTask", id: "" })}
                      />
                    </Match>
                    <Match when={page().kind === "archive"}>
                      <ArchiveView
                        bots={project.bots.list()}
                        sessions={project.sessions.list()}
                        threads={project.threads.list()}
                        onOpen={navigate}
                      />
                    </Match>
                  </Switch>
                  </Loading>
                  <Show when={page()} keyed>
                    {(route) =>
                      route.kind === "editTask" && (
                        <TaskForm
                          task={project.tasks.byId[route.id]}
                          bots={project.bots.list()}
                          onSaved={() => {
                            void project.reloadTasks();
                            navigate({ kind: "tasks" });
                          }}
                          onCancel={() => navigate({ kind: "tasks" })}
                        />
                      )
                    }
                  </Show>
                </ProjectContext>
              )}
            </Show>
          </main>
          <Show when={panel.shown() && app.selected()} keyed>
            {(project) => (
              <ProjectContext value={project}>
                <BrowserPanel
                  state={panel.state()}
                  onPage={panel.page}
                  onClose={panel.close}
                  onError={fail}
                  onStalled={panel.stalled}
                  onResize={panel.resize}
                  picking={panel.state().picking}
                  pickAvailable={!!panel.target()}
                  onPick={panel.pick}
                  onShown={panel.ready}
                />
              </ProjectContext>
            )}
          </Show>
        </div>
      </Show>
    </Show>
  );
}
