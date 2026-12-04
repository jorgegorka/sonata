use super::workflow::{fields, fingerprint};
use super::*;
use std::collections::BTreeSet;

// Compile the portable bundle into every platform's application. Runtime installation
// never opens a repository path, downloads a file, or runs the Python pack generator.
const DEVELOPMENT: &str = include_str!("../../../../../workflow-packs/development/development.sonata.yaml");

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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BuiltinPackPreview {
    pub preview: ImportPreview,
    pub changes: Vec<BuiltinPackChange>,
    // Present only when the entire pack matches, including dependencies and files.
    pub workflow_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum BuiltinPackOutcome {
    Changed { preview: BuiltinPackPreview },
    Done { report: ImportReport, preview: BuiltinPackPreview },
}

impl Engine {
    fn builtin_file(&self, pack: BuiltinPack, providers: &ImportProviders) -> Result<ConfigFile> {
        let mut file = config_file::from_yaml(match pack {
            BuiltinPack::DevelopmentDelivery => DEVELOPMENT,
        })?;
        let master = self.master_id()?;
        // A helper can have a different handle when the project's Master already
        // owns its preferred handle. Recover that mapping from the installed stages.
        let mut remapped = HashMap::new();
        for bot in &mut file.bots {
            let source = bot.handle.clone();
            let mut existing = self.store.get_bot_by_handle(&source)?;
            if existing.as_ref().is_some_and(|b| Some(&b.id) == master.as_ref()) {
                existing = None;
                for stage in
                    file.workflows.iter().filter(|w| w.definition.steps.iter().any(|s| s.bot.as_ref() == Some(&source)))
                {
                    if let Some(local) = self.store.get_workflow_by_name(&stage.name)? {
                        for step in &local.def.steps {
                            if stage.definition.steps.iter().any(|s| s.id == step.id) {
                                let candidate = self.store.get_bot(&step.bot_id)?;
                                if candidate.as_ref().is_some_and(|b| Some(&b.id) != master.as_ref()) {
                                    existing = candidate;
                                    break;
                                }
                            }
                        }
                    }
                    if existing.is_some() {
                        break;
                    }
                }
                if let Some(existing) = &existing {
                    bot.handle = existing.handle.clone();
                    remapped.insert(source.clone(), bot.handle.clone());
                }
            }
            let provider = existing.as_ref().map(|b| b.provider).unwrap_or(match source.as_str() {
                "dev-writer" | "dev-coordinator" => Provider::Codex,
                _ => Provider::Claude,
            });
            bot.provider = Some(provider.as_str().into());
            bot.model = existing.and_then(|b| b.model);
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
        with_providers(file, &providers)
    }

    fn builtin_plan(&self, pack: BuiltinPack, providers: &ImportProviders) -> Result<(Plan, BuiltinPackPreview)> {
        let file = self.builtin_file(pack, providers)?;
        let digest = Sha256::digest(DEVELOPMENT.as_bytes()).into();
        let mut plan = self.plan(&file, &digest)?;
        let mut hasher = Sha256::new();
        fingerprint(&mut hasher, &pack);
        fingerprint(&mut hasher, &plan.preview.token);
        fingerprint(&mut hasher, &self.master_id()?);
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
                        "model":trimmed_model(local.model.as_deref()),"instructions":local.instructions,"skills":slugs});
                    let after = json!({"name":step.new.display_name,"color":step.new.color,"provider":step.new.provider,
                        "model":step.new.model,"instructions":step.new.instructions,"skills":step.skills});
                    changes.push(BuiltinPackChange {
                        kind: ItemKind::Bot,
                        name: item.name.clone(),
                        changed_fields: fields(
                            &before,
                            &after,
                            &["name", "color", "provider", "model", "instructions", "skills"],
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
        plan.preview.token = format!("{:x}", hasher.finalize());
        let complete = plan
            .preview
            .bots
            .iter()
            .chain(&plan.preview.skills)
            .chain(&plan.preview.workflows)
            .all(|i| i.status == ItemStatus::Unchanged);
        let workflow_id =
            if complete { self.store.get_workflow_by_name("Dev: Deliver batch")?.map(|w| w.id) } else { None };
        let preview = BuiltinPackPreview { preview: plan.preview.clone(), changes, workflow_id };
        Ok((plan, preview))
    }

    pub fn preview_builtin_pack(&self, pack: BuiltinPack, providers: &ImportProviders) -> Result<BuiltinPackPreview> {
        let _importing = self.inner.importing.lock().unwrap();
        Ok(self.builtin_plan(pack, providers)?.1)
    }

    pub fn install_builtin_pack(
        &self,
        pack: BuiltinPack,
        providers: &ImportProviders,
        mode: ImportMode,
        token: &str,
    ) -> Result<BuiltinPackOutcome> {
        let _importing = self.inner.importing.lock().unwrap();
        let (plan, preview) = self.builtin_plan(pack, providers)?;
        if preview.preview.token != token {
            return Ok(BuiltinPackOutcome::Changed { preview });
        }
        let report = self.apply_config_plan(plan, mode)?;
        let preview = self.builtin_plan(pack, providers)?.1;
        Ok(BuiltinPackOutcome::Done { report, preview })
    }
}
