import { createMemo,createSignal, onSettled, createEffect } from "solid-js";
import { t } from "./i18n";
import type {
  OnboardingCreated,
  OnboardingPreview,
  OnboardingProgress,
  OnboardingState,
  ProjectInput,
  Provider,
  ProviderStatus,
  SessionView,
} from "../api";
import { useProjectApi } from "./context";
import { errorMessage } from "../errors";
import SetupView from "./SetupView";
import ProviderChecks from "./ProviderChecks";
import AttentionCard from "./AttentionCard";

interface Props {
  firstRun: boolean;
  providers: ProviderStatus[] | null;
  onCheckProviders: () => void;
  onDone: (showWorkflows: boolean) => void;
}
const emptyProgress: OnboardingProgress = {
  profile: { job: "", tasks: "" },
  stage: "profile",
  project: null,
  selected: [],
  skip: false,
};

export default function OnboardingView(props: Props) {
  const api = useProjectApi();

  const [state, setState] = createSignal<OnboardingState | null>(null);
  const [progress, setProgress] = createSignal(emptyProgress);
  let progressRef = emptyProgress;
  const [setupReady, setSetupReady] = createSignal(false);
  const [provider, setProvider] = createSignal<Provider | null>(null);
  const [preview, setPreview] = createSignal<OnboardingPreview | null>(null);
  const [created, setCreated] = createSignal<OnboardingCreated[]>([]);
  const [session, setSession] = createSignal<SessionView | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<unknown>(null);
  const [refresh, setRefresh] = createSignal(0);
  let heading: HTMLHeadingElement | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined = undefined;
  let writes: Promise<unknown> = Promise.resolve();
  let mounted = true;
  onSettled(() => {
    mounted = true;
    return () => {
      mounted = false;
    };
  });

  const updateProgress = (next: OnboardingProgress) => {
    progressRef = next;
    setProgress(next);
  };
  const adopt = (next: OnboardingState) => {
    if (!mounted) return;
    setState(next);
    updateProgress(next.progress);
  };
  const save = (next: OnboardingProgress) => {
    clearTimeout(timer);
    const request = writes.catch(() => {}).then(() => api.saveOnboarding(next));
    writes = request;
    return request;
  };
  const change = (next: OnboardingProgress) => {
    updateProgress(next);
    clearTimeout(timer);
    timer = setTimeout(() => {
      void save(next).catch((e) => {
        if (mounted) setError(e);
      });
    }, 350);
  };
  onSettled(() => () => {
    clearTimeout(timer);
  });

  createEffect(
    () => [api, props.firstRun, adopt],
    () => {
      let disposed = false;
      Promise.all([api.getOnboarding(), api.getSettings(), api.listProjects(), api.listBots()])
        .then(([saved, settings, projects, bots]) => {
          if (disposed) return;
          const project = projects.find((p) => p.master_id && bots.some((b) => b.id === p.master_id)) ?? projects[0];
          setSetupReady(settings.setup_done);
          setProvider(bots.find((b) => b.id === project?.master_id)?.provider ?? project?.default_provider ?? null);
          let next = saved.progress;
          if (!props.firstRun && (saved.status === "complete" || next.stage === "ready"))
            next = {
              ...next,
              stage: saved.proposal && saved.status !== "complete" ? "suggestions" : "profile",
              skip: false,
            };
          if (!settings.setup_done && ["suggestions", "ready"].includes(next.stage))
            next = { ...next, stage: "workspace" };
          adopt({ ...saved, progress: next });
        })
        .catch(setError);
      return () => {
        disposed = true;
      };
    },
  );

  createEffect(
    createMemo(() => progress().stage),
    () => {
      heading?.focus();
    },
  );
  createEffect(
    createMemo(() => state()?.status),
    () => {
      if (state()?.status !== "generating") return;
      let disposed = false;
      let pollTimer: ReturnType<typeof setTimeout>;
      const poll = async () => {
        try {
          const [next, sessions] = await Promise.all([api.getOnboarding(), api.listSessions()]);
          if (disposed) return;
          setSession(sessions.find((s) => s.id === next.session_id) ?? null);
          if (next.status !== "generating") {
            adopt(next);
            return;
          }
        } catch (e) {
          if (!disposed) setError(e);
        }
        if (!disposed) pollTimer = setTimeout(() => void poll(), 1000);
      };
      void poll();
      return () => {
        disposed = true;
        clearTimeout(pollTimer);
      };
    },
  );

  const selectedKey = () => JSON.stringify(progress().selected);
  createEffect(
    createMemo(() => JSON.stringify([state()?.generation, state()?.status, progress().stage, selectedKey(), refresh()])),
    () => {
      setPreview(null);
      if (
        !["suggestions", "ready"].includes(progress().stage) ||
        !state()?.bundle ||
        !["ready", "partial", "complete"].includes(state()!.status) ||
        progress().selected.length === 0
      )
        return;
      let disposed = false;
      api
        .previewOnboarding(progress().selected)
        .then((next) => {
          if (!disposed) {
            setPreview(next);
            setCreated(next.created);
          }
        })
        .catch((e) => {
          if (!disposed) setError(e);
        });
      return () => {
        disposed = true;
      };
    },
  );

  const act = async (work: () => Promise<void>) => {
    if (busy()) return;
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      if (mounted) setError(e);
    } finally {
      if (mounted) setBusy(false);
    }
  };
  const nextFromProfile = () =>
    act(async () => {
      const saved = await save({ ...progressRef, stage: "profile" });
      const next = {
        ...saved.progress,
        skip: false,
        stage: setupReady() ? ("suggestions" as const) : ("workspace" as const),
      };
      adopt(await save(next));
    });
  const changeProject = (project: ProjectInput) => {
    if (JSON.stringify(progressRef.project) !== JSON.stringify(project)) change({ ...progressRef, project });
  };
  const workspaceDone = () =>
    act(async () => {
      setSetupReady(true);
      setProvider(progressRef.project?.default_provider ?? null);
      if (progressRef.skip) {
        await save(progressRef);
        await api.finishOnboarding();
        props.onDone(false);
      } else adopt(await save({ ...progressRef, stage: "suggestions" }));
    });
  const skip = () =>
    act(async () => {
      if (state()?.status === "generating") adopt(await api.cancelOnboarding());
      if (!setupReady()) {
        adopt(await save({ ...progressRef, stage: "workspace", skip: true }));
      } else {
        await save({ ...progressRef, skip: true });
        await api.finishOnboarding();
        props.onDone(false);
      }
    });
  const generate = () =>
    act(async () => {
      await save(progressRef);
      const health = await api.herdrStatus();
      if (health.error) throw { code: "onboardingRuntime", params: { error: health.error } };
      adopt(await api.generateOnboarding());
    });
  const edit = () =>
    act(async () => {
      if (state()?.status === "generating") adopt(await api.cancelOnboarding());
      adopt(await save({ ...progressRef, stage: "profile", skip: false }));
    });
  const create = () =>
    act(async () => {
      if (!preview()) return;
      await save(progressRef);
      const result = await api.applyOnboarding(progress().selected, preview()!.token);
      adopt(result.state);
      setCreated(result.created);
      setRefresh((n) => n + 1);
      if (result.changed) setError({ code: "onboardingChanged" });
    });
  const finish = () =>
    act(async () => {
      await api.finishOnboarding();
      props.onDone(true);
    });
  const selectedProvider = () => props.providers?.find((p) => p.provider === provider());
  const canGenerate = () => !!selectedProvider()?.path && selectedProvider()!.logged_in !== false;
  const generating = () => state()?.status === "generating";
  const stage = () => progress().stage;
  const config = () => state()?.bundle;
  const displayError = () => error() ?? state()?.error;

  return (
    <div class="onboarding">
      <p class="onboarding-eyebrow">{t("setup.title")}</p>
      <ol class="onboarding-steps" aria-label={t("onboarding.steps")}>
        {(["profile", "workspace", "suggestions", "ready"] as const).map((step, i) => (
          <li aria-current={step === stage() ? "step" : undefined}>
            <span>{i + 1}</span>
            {t(`onboarding.step.${step}`)}
          </li>
        ))}
      </ol>
      <h1
        ref={(el) => {
          heading = el;
        }}
        tabindex={-1}
      >
        {t(`onboarding.title.${stage()}`)}
      </h1>
      {displayError() != null && (
        <div class="error" role="alert">
          {errorMessage(t, displayError())}
        </div>
      )}
      {!state() && <p role="status">{t("onboarding.loading")}</p>}
      {state() && stage() === "profile" && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void nextFromProfile();
          }}
        >
          <p>{t("onboarding.intro")}</p>
          <label for="onboarding-job">{t("onboarding.job")}</label>
          <input
            id="onboarding-job"
            required
            disabled={busy()}
            maxlength={200}
            value={progress().profile.job}
            placeholder={t("onboarding.jobExample")}
            onInput={(e) => change({ ...progress(), profile: { ...progress().profile, job: e.currentTarget.value } })}
          />
          <label for="onboarding-tasks">{t("onboarding.tasks")}</label>
          <textarea
            id="onboarding-tasks"
            required
            disabled={busy()}
            maxlength={8000}
            rows={5}
            value={progress().profile.tasks}
            placeholder={t("onboarding.tasksExample")}
            onInput={(e) => change({ ...progress(), profile: { ...progress().profile, tasks: e.currentTarget.value } })}
          />
          <p class="muted">{t("onboarding.privacy")}</p>
          <div class="actions">
            <button type="button" disabled={busy()} onClick={() => void skip()}>
              {t("onboarding.skip")}
            </button>
            <button
              class="primary"
              disabled={busy() || !progress().profile.job.trim() || !progress().profile.tasks.trim()}
            >
              {t("onboarding.next")}
            </button>
          </div>
        </form>
      )}
      {state() && stage() === "workspace" && (
        <>
          <SetupView
            embedded
            initialProject={progress().project}
            onProjectChange={changeProject}
            providers={props.providers}
            onCheckProviders={props.onCheckProviders}
            onError={setError}
            onDone={() => void workspaceDone()}
          />
          <div class="actions">
            <button disabled={busy()} onClick={() => void edit()}>
              {t("onboarding.back")}
            </button>
          </div>
        </>
      )}
      {state() && stage() === "suggestions" && (
        <>
          <p>{t("onboarding.suggestionsIntro")}</p>
          {generating() ? (
            <>
              <p role="status" class="onboarding-progress">
                {t(session()?.status === "limited" ? "status.limited" : "onboarding.generating")}
              </p>
              {session()?.status === "needs_attention" && <AttentionCard session={session()!} onError={setError} />}
              <button disabled={busy()} onClick={() => void act(async () => adopt(await api.cancelOnboarding()))}>
                {t("onboarding.cancel")}
              </button>
            </>
          ) : !state()!.proposal ? (
            <>
              <ProviderChecks providers={props.providers} onCheck={props.onCheckProviders} />
              {provider() && (
                <p class="muted">{t("onboarding.provider", { provider: t(`providers.${provider()}`) })}</p>
              )}
              {!canGenerate() && <p role="status">{t("onboarding.providerNeeded")}</p>}
              <button class="primary" disabled={busy() || !canGenerate()} onClick={() => void generate()}>
                {t(state()!.status === "idle" ? "onboarding.generate" : "onboarding.retry")}
              </button>
            </>
          ) : (
            <>
              <div class="onboarding-cards">
                {state()!.proposal!.workflows.map((workflow) => {
                  const usedBots =
                    config()?.bots.filter((b) => workflow.definition.steps.some((s) => s.bot === b.handle)) ?? [];
                  const usedSkills =
                    config()?.skills.filter((s) => usedBots.some((b) => b.skills.includes(s.slug))) ?? [];
                  return (
                    <article class="onboarding-card">
                      <label class="check">
                        <input
                          type="checkbox"
                          checked={progress().selected.includes(workflow.name)}
                          disabled={busy()}
                          onChange={(e) => {
                            setError(null);
                            change({
                              ...progress(),
                              selected: e.currentTarget.checked
                                ? [...progress().selected, workflow.name]
                                : progress().selected.filter((n) => n !== workflow.name),
                            });
                          }}
                        />
                        <strong>{workflow.name}</strong>
                      </label>
                      <p class="onboarding-overview">{workflow.when_to_use}</p>
                      <p class="onboarding-overview">
                        <strong>{t("onboarding.output")}</strong> {workflow.expected_output}
                      </p>
                      <ol>
                        {workflow.definition.steps.map((step) => (
                          <li>
                            {step.name} <span class="muted">@{step.bot}</span>
                          </li>
                        ))}
                      </ol>
                      <p class="muted">
                        {t("onboarding.resources", { bots: usedBots.length, skills: usedSkills.length })}
                      </p>
                      {workflow.requirements.length > 0 && (
                        <p class="onboarding-requirements">
                          <strong>{t("onboarding.requirements")}</strong> {workflow.requirements.join(" · ")}
                        </p>
                      )}
                      <details>
                        <summary>{t("onboarding.details")}</summary>
                        <section>
                          <p>{workflow.when_to_use}</p>
                          <p>{workflow.expected_output}</p>
                          {workflow.requirements.length > 0 && (
                            <>
                              <strong>{t("onboarding.requirements")}</strong>
                              <ul>
                                {workflow.requirements.map((r) => (
                                  <li>{r}</li>
                                ))}
                              </ul>
                            </>
                          )}
                        </section>
                        {workflow.definition.steps.map((step) => (
                          <section>
                            <h3>{step.name}</h3>
                            <p class="onboarding-instructions">{step.instructions}</p>
                          </section>
                        ))}
                        {usedBots.map((bot) => (
                          <section>
                            <h3>
                              {bot.name} (@{bot.handle})
                            </h3>
                            <p class="onboarding-instructions">{bot.instructions}</p>
                          </section>
                        ))}
                        {usedSkills.map((skill) => (
                          <section>
                            <h3>{skill.name}</h3>
                            {skill.files.map((file) => (
                              <div>
                                <strong>{file.path}</strong>
                                <pre>{file.text ?? t("onboarding.binaryFile")}</pre>
                              </div>
                            ))}
                          </section>
                        ))}
                      </details>
                    </article>
                  );
                })}
              </div>
              {state()!.status === "partial" && (
                <>
                  <p role="status">{t("onboarding.partial", { count: created().length })}</p>
                  <ul>
                    {created().map((item) => (
                      <li>{item.name}</li>
                    ))}
                  </ul>
                </>
              )}
              {preview() && (
                <p class="muted" role="status">
                  {t("onboarding.selection", {
                    workflows: preview()!.config.workflows.length,
                    bots: preview()!.config.bots.length,
                    skills: preview()!.config.skills.length,
                  })}
                </p>
              )}
              <button
                class="primary"
                disabled={busy() || !preview() || progress().selected.length === 0}
                onClick={() => void create()}
              >
                {t(
                  busy()
                    ? "onboarding.creating"
                    : state()!.status === "partial"
                      ? "onboarding.retryCreation"
                      : "onboarding.create",
                )}
              </button>
            </>
          )}
          <div class="actions">
            <button disabled={busy()} onClick={() => void edit()}>
              {t("onboarding.edit")}
            </button>
            <button disabled={busy()} onClick={() => void skip()}>
              {t("onboarding.skip")}
            </button>
          </div>
        </>
      )}
      {state() && stage() === "ready" && (
        <>
          <p>{t("onboarding.ready")}</p>
          <ul>
            {progress().selected.map((name) => (
              <li>{name}</li>
            ))}
          </ul>
          <p class="muted">{t("onboarding.manualRun")}</p>
          {preview() && (
            <p>
              {t("onboarding.resources", {
                bots: preview()!.config.bots.length,
                skills: preview()!.config.skills.length,
              })}
            </p>
          )}
          <button class="primary" disabled={busy()} onClick={() => void finish()}>
            {t("onboarding.openWorkflows")}
          </button>
        </>
      )}
    </div>
  );
}
