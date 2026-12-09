use super::workflow::{fields, fingerprint};
use super::*;
use std::collections::BTreeSet;

// Compile the portable bundle into every platform's application. Runtime installation
// never opens a repository path, downloads a file, or runs the Python pack generator.
const DEVELOPMENT: &str = include_str!("../../../../../workflow-packs/development/development.sonata.yaml");
/// The route **Start a development task** opens.
const START: &str = "Dev: Feature";
/// The workflows of the pack up to 1.0.17. The pack no longer has them, and its update removes them from the
/// project it updates: these exact names, and only these.
const RETIRED_WORKFLOWS: [&str; 8] = [
    "Dev: Define spec",
    "Dev: Review spec",
    "Dev: Break down spec",
    "Dev: Implement change",
    "Dev: Review change",
    "Dev: Verify completion",
    "Dev: Prepare PR",
    "Dev: Deliver batch",
];
/// The step of each retired workflow, and the helper the 1.0.17 installer gave it. A helper it installed under
/// another handle, around Master's, is found through them: that installer recorded no helper.
const RETIRED_STEPS: [(&str, &str, &str); 8] = [
    ("Dev: Define spec", "define_spec", "dev-writer"),
    ("Dev: Review spec", "review_spec", "dev-reviewer"),
    ("Dev: Break down spec", "break_down_spec", "dev-coordinator"),
    ("Dev: Implement change", "implement_change", "dev-writer"),
    ("Dev: Review change", "review_change", "dev-reviewer"),
    ("Dev: Verify completion", "verify_completion", "dev-qa"),
    ("Dev: Prepare PR", "prepare_pr", "dev-coordinator"),
    ("Dev: Deliver batch", "deliver_batch", "dev-coordinator"),
];
/// Helpers of earlier versions that the pack no longer uses. The update keeps them: deleting a bot deletes its
/// chats, and theirs hold the history of earlier deliveries.
const RETIRED_HELPERS: [&str; 1] = ["dev-coordinator"];
/// `<HELPER_SETTING>:<project>:<handle in the pack>` records the id of the bot that is that helper in the project.
const HELPER_SETTING: &str = "development_pack_helper";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BuiltinPack {
    DevelopmentDelivery,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BuiltinPackChange {
    pub kind: ItemKind,
    pub name: String,
    pub changed_fields: Vec<String>,
    pub changed_files: Vec<String>,
    pub affected_projects: Vec<String>,
}

/// An unfinished task that runs a workflow of an earlier version of the pack: the update ends it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OldPackTask {
    pub id: String,
    pub title: String,
    /// The name of the task's project, when it is another project that shares the pack's skill.
    pub project: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BuiltinPackPreview {
    pub preview: ImportPreview,
    pub changes: Vec<BuiltinPackChange>,
    /// Workflows of an earlier version of the pack in this project, which installing removes.
    pub retired: Vec<String>,
    /// Handles of helpers of an earlier version in this project, which the pack no longer uses and keeps.
    pub unused: Vec<String>,
    /// Unfinished tasks that run the retired workflows, here and in the projects that share the pack's skill. They
    /// warn; they don't stop the update.
    pub old_tasks: Vec<OldPackTask>,
    // Present only when the entire pack matches, including dependencies and files, and no retired workflow is left.
    pub workflow_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum BuiltinPackOutcome {
    Changed { preview: BuiltinPackPreview },
    Done { report: ImportReport, preview: BuiltinPackPreview },
}

/// `handle` is a handle the installer gives `helper` when its own is taken: `<helper>-<n>`.
fn renamed(helper: &str, handle: &str) -> bool {
    handle
        .strip_prefix(helper)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl Engine {
    /// The pack's file as this project installs it, and the handle each of its helpers has in the pack.
    fn builtin_file(&self, pack: BuiltinPack, providers: &ImportProviders) -> Result<(ConfigFile, Vec<String>)> {
        let mut file = config_file::from_yaml(match pack {
            BuiltinPack::DevelopmentDelivery => DEVELOPMENT,
        })?;
        let master = self.master_id()?;
        // A helper can have a different handle when the project's Master already owns its preferred handle.
        let mut remapped = HashMap::new();
        let mut sources = Vec::new();
        for bot in &mut file.bots {
            let source = bot.handle.clone();
            let existing = self.installed_helper(&source, master.as_deref())?;
            if let Some(here) = existing.as_ref().filter(|here| here.handle != source) {
                bot.handle = here.handle.clone();
                remapped.insert(source.clone(), bot.handle.clone());
            }
            let provider = existing.as_ref().map(|b| b.provider).unwrap_or(match source.as_str() {
                "dev-writer" => Provider::Codex,
                _ => Provider::Claude,
            });
            bot.provider = Some(provider.as_str().into());
            bot.model = existing.as_ref().and_then(|b| b.model.clone());
            bot.effort = existing.and_then(|b| b.effort);
            sources.push(source);
        }
        for flow in &mut file.workflows {
            for step in &mut flow.definition.steps {
                if let Some(target) = step.bot.as_ref().and_then(|b| remapped.get(b)) {
                    step.bot = Some(target.clone());
                }
            }
        }
        let providers = providers
            .iter()
            .map(|(handle, value)| (remapped.get(handle).unwrap_or(handle).clone(), value.clone()))
            .collect();
        Ok((with_providers(file, &providers)?, sources))
    }

    fn helper_setting(&self, handle: &str) -> String {
        format!("{HELPER_SETTING}:{}:{handle}", self.store.project_key())
    }

    /// The bot of this project that is the pack's helper `handle`: the bot with that handle, unless it is Master;
    /// else the bot an install recorded as the helper, which it gave another handle; else, for an install by
    /// 1.0.17, the bot a retired workflow's step names under a handle the installer derives from `handle`.
    fn installed_helper(&self, handle: &str, master: Option<&str>) -> Result<Option<Bot>> {
        let project = self.store.project_key();
        let ours = |bot: &Bot| bot.project_id == project && Some(bot.id.as_str()) != master;
        if let Some(bot) = self.store.get_bot_by_handle(handle)?.filter(ours) {
            return Ok(Some(bot));
        }
        if let Some(id) = self.store.get_setting(&self.helper_setting(handle))? {
            if let Some(bot) = self.store.get_bot(&id)?.filter(ours) {
                return Ok(Some(bot));
            }
        }
        for (name, step_id, _) in RETIRED_STEPS.iter().filter(|(_, _, helper)| *helper == handle) {
            let Some(workflow) = self.store.get_workflow_by_name(name)?.filter(|w| w.name == *name) else { continue };
            for step in workflow.def.steps.iter().filter(|s| s.id == *step_id && !s.bot_id.is_empty()) {
                if let Some(bot) = self.store.get_bot(&step.bot_id)?.filter(|b| ours(b) && renamed(handle, &b.handle)) {
                    return Ok(Some(bot));
                }
            }
        }
        Ok(None)
    }

    /// The retired workflows this project has, by their exact names.
    fn retired_workflows(&self) -> Result<Vec<Workflow>> {
        let mut found = Vec::new();
        for name in RETIRED_WORKFLOWS {
            found.extend(self.store.get_workflow_by_name(name)?.filter(|w| w.name == name));
        }
        Ok(found)
    }

    /// The unfinished tasks that run a retired workflow, in this project and in every project whose bots use one of
    /// `skills`, this project's first.
    fn old_pack_tasks(&self, skills: &HashSet<String>, bots: &[Bot], projects: &[Project]) -> Result<Vec<OldPackTask>> {
        let here = self.store.project_key();
        let sharing: HashSet<&str> = bots
            .iter()
            .filter(|b| b.skill_ids.iter().any(|id| skills.contains(id)))
            .map(|b| b.project_id.as_str())
            .collect();
        let mut tasks: Vec<OldPackTask> = self
            .store
            .unscoped()
            .unfinished_tasks_running(&RETIRED_WORKFLOWS)?
            .into_iter()
            .filter(|(_, project, _)| project == here || sharing.contains(project.as_str()))
            .map(|(id, project, title)| OldPackTask {
                id,
                title,
                project: (project != here)
                    .then(|| projects.iter().find(|p| p.id == project).map_or(project, |p| p.name.clone())),
            })
            .collect();
        tasks.sort_by_key(|task| task.project.is_some());
        Ok(tasks)
    }

    /// Removes `retired`, each only if it still has its retired name. Runs and tasks that used one keep their copy
    /// of it, and the install's backup holds each definition.
    fn remove_retired(&self, retired: &[Workflow]) -> Result<()> {
        for workflow in retired {
            let current = self.store.get_workflow(&workflow.id)?;
            if current.is_some_and(|w| w.name == workflow.name && RETIRED_WORKFLOWS.contains(&w.name.as_str())) {
                self.delete_workflow(&workflow.id)?;
                tracing::info!(workflow = %workflow.name, "removed a workflow the Development pack no longer has");
            }
        }
        Ok(())
    }

    /// The plan of installing `pack` here, the retired workflows installing removes, and the preview of both.
    fn builtin_plan(
        &self,
        pack: BuiltinPack,
        providers: &ImportProviders,
    ) -> Result<(Plan, Vec<Workflow>, BuiltinPackPreview)> {
        let (file, sources) = self.builtin_file(pack, providers)?;
        let digest = Sha256::digest(DEVELOPMENT.as_bytes()).into();
        let mut plan = self.plan(&file, &digest)?;
        // Each helper the install writes is recorded as the pack's, so a later install knows it by any handle.
        let source_of: HashMap<&str, &str> =
            file.bots.iter().map(|b| b.handle.as_str()).zip(sources.iter().map(String::as_str)).collect();
        for step in &mut plan.bots {
            step.record = source_of.get(step.file_handle.as_str()).map(|source| self.helper_setting(source));
        }
        let mut hasher = Sha256::new();
        fingerprint(&mut hasher, &pack);
        fingerprint(&mut hasher, &plan.preview.token);
        let master = self.master_id()?;
        fingerprint(&mut hasher, &master);
        let mut changes = Vec::new();
        let all_bots = self.store.unscoped().list_bots()?;
        let projects = self.store.list_projects()?;
        let handles = self.store.list_bots()?.into_iter().map(|b| (b.id, b.handle)).collect();

        for item in &plan.preview.bots {
            let local = self.store.get_bot_by_handle(&item.target)?;
            fingerprint(&mut hasher, &local);
            if let Some(local) = local {
                let slugs: Vec<_> = self.store.skills_of(&local.id)?.into_iter().map(|s| s.slug).collect();
                fingerprint(&mut hasher, &slugs);
                if let Some(step) = plan.bots.iter().find(|s| s.target == item.target) {
                    let before = json!({"name":local.display_name,"color":local.color,"provider":local.provider,
                        "model":trimmed_model(local.model.as_deref()),"effort":local.effort,
                        "instructions":local.instructions,"skills":slugs});
                    let after = json!({"name":step.new.display_name,"color":step.new.color,"provider":step.new.provider,
                        "model":step.new.model,"effort":step.new.effort,"instructions":step.new.instructions,
                        "skills":step.skills});
                    changes.push(BuiltinPackChange {
                        kind: ItemKind::Bot,
                        name: item.name.clone(),
                        changed_fields: fields(
                            &before,
                            &after,
                            &["name", "color", "provider", "model", "effort", "instructions", "skills"],
                        ),
                        changed_files: vec![],
                        affected_projects: vec![],
                    });
                }
            }
        }
        for item in &plan.preview.workflows {
            let local = self.store.get_workflow_by_name(&item.name)?;
            fingerprint(&mut hasher, &local);
            if let (Some(local), Some(step)) = (local, plan.workflows.iter().find(|s| s.new.name == item.name)) {
                let before = NewWorkflow {
                    name: local.name,
                    when_to_use: local.when_to_use,
                    def: def_by_handle(&local.def, &handles),
                };
                changes.push(BuiltinPackChange {
                    kind: ItemKind::Workflow,
                    name: item.name.clone(),
                    changed_fields: fields(&before, &step.new, &["name", "when_to_use", "def"]),
                    changed_files: vec![],
                    affected_projects: vec![],
                });
            }
        }
        for item in &plan.preview.skills {
            let local = self.store.get_skill_by_slug(&item.name)?;
            fingerprint(&mut hasher, &local);
            if let Some(local) = local {
                let local_file = self.file_skill(&local);
                fingerprint(&mut hasher, &local_file.as_ref().map_err(|e| error_value(e)));
                let users: Vec<_> = all_bots
                    .iter()
                    .filter(|b| b.skill_ids.contains(&local.id))
                    .map(|b| (&b.id, &b.project_id, &b.handle))
                    .collect();
                let affected_projects: Vec<_> = projects
                    .iter()
                    .filter(|p| users.iter().any(|(_, id, _)| **id == p.id))
                    .map(|p| p.name.clone())
                    .collect();
                fingerprint(&mut hasher, &users);
                fingerprint(&mut hasher, &affected_projects);
                if let Some(step) = plan.skills.iter().find(|s| s.slug == item.name) {
                    let after = FileSkill {
                        slug: step.slug.clone(),
                        name: step.name.clone(),
                        description: step.description.clone(),
                        files: step.blobs.iter().map(config_file::to_entry).collect(),
                    };
                    let (changed_fields, changed_files) = match local_file {
                        Ok(before) => {
                            let paths: BTreeSet<_> =
                                before.files.iter().chain(&after.files).map(|f| f.path.as_str()).collect();
                            let changed = paths
                                .into_iter()
                                .filter(|p| {
                                    before.files.iter().find(|f| f.path == *p)
                                        != after.files.iter().find(|f| f.path == *p)
                                })
                                .map(str::to_string)
                                .collect();
                            (fields(&before, &after, &["name", "description"]), changed)
                        }
                        Err(_) => (vec![], after.files.iter().map(|f| f.path.clone()).collect()),
                    };
                    changes.push(BuiltinPackChange {
                        kind: ItemKind::Skill,
                        name: item.name.clone(),
                        changed_fields,
                        changed_files,
                        affected_projects,
                    });
                }
            }
        }
        let retired = self.retired_workflows()?;
        fingerprint(&mut hasher, &retired);
        let mut unused = Vec::new();
        for handle in RETIRED_HELPERS {
            unused.extend(self.installed_helper(handle, master.as_deref())?.map(|bot| bot.handle));
        }
        fingerprint(&mut hasher, &unused);
        let mut skills = HashSet::new();
        for item in &plan.preview.skills {
            skills.extend(self.store.get_skill_by_slug(&item.name)?.map(|skill| skill.id));
        }
        let old_tasks = self.old_pack_tasks(&skills, &all_bots, &projects)?;
        fingerprint(&mut hasher, &old_tasks);
        plan.preview.token = format!("{:x}", hasher.finalize());
        let complete = retired.is_empty()
            && plan
                .preview
                .bots
                .iter()
                .chain(&plan.preview.skills)
                .chain(&plan.preview.workflows)
                .all(|i| i.status == ItemStatus::Unchanged);
        let workflow_id = if complete {
            self.store.get_workflow_by_name(START)?.filter(|w| w.name == START).map(|w| w.id)
        } else {
            None
        };
        let preview = BuiltinPackPreview {
            preview: plan.preview.clone(),
            changes,
            retired: retired.iter().map(|w| w.name.clone()).collect(),
            unused,
            old_tasks,
            workflow_id,
        };
        Ok((plan, retired, preview))
    }

    pub fn preview_builtin_pack(&self, pack: BuiltinPack, providers: &ImportProviders) -> Result<BuiltinPackPreview> {
        let _importing = self.inner.importing.lock().unwrap();
        Ok(self.builtin_plan(pack, providers)?.2)
    }

    pub fn install_builtin_pack(
        &self,
        pack: BuiltinPack,
        providers: &ImportProviders,
        mode: ImportMode,
        token: &str,
    ) -> Result<BuiltinPackOutcome> {
        let _importing = self.inner.importing.lock().unwrap();
        let (plan, retired, preview) = self.builtin_plan(pack, providers)?;
        if preview.preview.token != token {
            return Ok(BuiltinPackOutcome::Changed { preview });
        }
        // The backup holds the earlier workflows with what the pack replaces: without it nothing is written or
        // removed.
        let mut report = self.apply_config_plan(plan, mode, &retired)?;
        // The earlier workflows go only once everything the pack has is in place.
        if report.error.is_none() {
            if let Err(e) = self.remove_retired(&retired) {
                tracing::warn!(error = %e, "could not remove a workflow the Development pack no longer has");
                report.error = Some(error_value(&e));
            }
        }
        let preview = self.builtin_plan(pack, providers)?.2;
        Ok(BuiltinPackOutcome::Done { report, preview })
    }
}
