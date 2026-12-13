mod support;
use sonata_core::{
    config_file::{self, ConfigFile, FileStep},
    engine::{ImportMode, ImportOutcome, ImportProvider, ImportProviders},
    model::*,
};
use std::path::{Path, PathBuf};
use support::*;

const BUNDLE: &str = include_str!("../../../workflow-packs/development/development.sonata.yaml");

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn bundle() -> ConfigFile {
    config_file::from_yaml(BUNDLE).unwrap()
}

#[test]
fn the_bundle_is_built_from_the_pack_sources() {
    let out = tempfile::tempdir().unwrap();
    let built = out.path().join("development.sonata.yaml");
    let generated = std::process::Command::new("python3")
        .arg(root().join("workflow-packs/development/build.py"))
        .arg("--output")
        .arg(&built)
        .output()
        .expect("Python 3 is required to build the portable development pack");
    assert!(generated.status.success(), "{}", String::from_utf8_lossy(&generated.stderr));
    assert_eq!(
        std::fs::read_to_string(&built).unwrap(),
        BUNDLE,
        "regenerate the bundled development pack after changing its source files"
    );
}

/// One step of a route, as §3.1 of docs/development/delivery-routes.md gives it: who does it, its gates and arrows.
#[derive(Debug, PartialEq)]
struct Shape {
    id: &'static str,
    name: &'static str,
    /// The Delivery role, or "you" for the user's approval.
    who: &'static str,
    /// The verdict's evidence ("receipt" or "none"), then "covers approved" when it must cover the approved spec, and
    /// "fails first" or "passes after" when it proves a defect with a test.
    gates: Vec<&'static str>,
    /// The review loop's maker and rounds, and whether its review step may suggest lessons.
    review: Option<(&'static str, u32, bool)>,
    independent_of: Vec<&'static str>,
    automatic_child_review: bool,
    arrows: Vec<(&'static str, &'static str)>,
}

fn shape_of(step: &FileStep) -> Shape {
    let leak = |s: &str| -> &'static str { Box::leak(s.to_string().into_boxed_str()) };
    let who = match (step.kind, step.role) {
        (StepKind::Approval, None) => "you",
        (StepKind::Bot, Some(DeliveryRole::Writer)) => "writer",
        (StepKind::Bot, Some(DeliveryRole::Reviewer)) => "reviewer",
        (StepKind::Bot, Some(DeliveryRole::Qa)) => "qa",
        other => panic!("{}: {other:?}", step.name),
    };
    let mut gates = Vec::new();
    if let Some(rule) = &step.verdict {
        gates.push(match rule.evidence {
            Evidence::Receipt => "receipt",
            Evidence::None => "none",
        });
        if rule.covers_approved {
            gates.push("covers approved");
        }
        match rule.proves {
            Some(Proof::FailsFirst) => gates.push("fails first"),
            Some(Proof::PassesAfter) => gates.push("passes after"),
            None => {}
        }
    }
    Shape {
        id: leak(&step.id),
        name: leak(&step.name),
        who,
        gates,
        review: step.review.as_ref().map(|r| (leak(&r.maker), r.max_rounds, r.lessons)),
        independent_of: step.independent_of.iter().map(|s| leak(s)).collect(),
        automatic_child_review: step.automatic_child_review,
        arrows: step.arrows.iter().map(|a| (leak(a.outcome.as_deref().unwrap_or("")), leak(&a.to))).collect(),
    }
}

fn writes(id: &'static str, name: &'static str, to: &'static str) -> Shape {
    Shape {
        id,
        name,
        who: "writer",
        gates: vec![],
        review: None,
        independent_of: vec![],
        automatic_child_review: false,
        arrows: vec![("", to)],
    }
}

fn reviews(
    id: &'static str,
    name: &'static str,
    who: &'static str,
    maker: &'static str,
    rounds: u32,
    passed: &'static str,
) -> Shape {
    Shape {
        id,
        name,
        who,
        gates: vec!["receipt"],
        review: Some((maker, rounds, false)),
        independent_of: vec![maker],
        automatic_child_review: false,
        arrows: vec![("passed", passed), ("changes_needed", maker)],
    }
}

fn checks(maker: &'static str) -> Shape {
    Shape {
        gates: vec!["receipt", "covers approved"],
        ..reviews("check", "Check the requirements", "qa", maker, 2, "done")
    }
}

fn approves(approved: &'static str) -> Shape {
    Shape {
        id: "approve",
        name: "Approve the spec",
        who: "you",
        gates: vec![],
        review: None,
        independent_of: vec![],
        automatic_child_review: false,
        arrows: vec![("approved", approved), ("changes_requested", "spec")],
    }
}

/// The four routes of §3.1.
fn routes() -> Vec<(&'static str, Vec<Shape>)> {
    let spec = || writes("spec", "Write the spec", "spec_review");
    let spec_review = || reviews("spec_review", "Review the spec", "reviewer", "spec", 3, "approve");
    let change = || writes("change", "Make the change", "review");
    // Review the change suggests lessons; Quick fix is also what a Large feature's parts run.
    let change_review = |passed| Shape {
        review: Some(("change", 3, true)),
        ..reviews("review", "Review the change", "reviewer", "change", 3, passed)
    };
    let plan = Shape {
        id: "plan",
        name: "Plan the parts",
        who: "writer",
        gates: vec!["none"],
        review: None,
        independent_of: vec![],
        automatic_child_review: true,
        arrows: vec![("passed", "check")],
    };
    // Fix a defect proves it with a test that fails first, which another company's bot confirms, and passes after the
    // fix (compounding.md §2.4).
    let reproduce =
        Shape { gates: vec!["receipt", "fails first"], ..writes("reproduce", "Reproduce the defect", "confirm") };
    let confirm = Shape {
        gates: vec!["receipt", "fails first"],
        ..reviews("confirm", "Check the reproduction", "reviewer", "reproduce", 2, "fix")
    };
    let fix_review = Shape {
        gates: vec!["receipt", "passes after"],
        review: Some(("fix", 3, true)),
        ..reviews("review", "Review the fix", "reviewer", "fix", 3, "done")
    };
    vec![
        ("Dev: Quick fix", vec![change(), change_review("done")]),
        ("Dev: Fix a defect", vec![reproduce, confirm, writes("fix", "Fix the defect", "review"), fix_review]),
        (
            "Dev: Feature",
            vec![spec(), spec_review(), approves("change"), change(), change_review("check"), checks("change")],
        ),
        ("Dev: Large feature", vec![spec(), spec_review(), approves("plan"), plan, checks("plan")]),
    ]
}

#[test]
fn the_bundle_holds_the_four_routes_whose_bot_steps_take_their_bots_from_delivery_roles() {
    let file = bundle();
    assert_eq!(file.version, 4, "quality requires config version 4");
    let handles: Vec<&str> = file.bots.iter().map(|b| b.handle.as_str()).collect();
    assert_eq!(handles, ["dev-writer", "dev-reviewer", "dev-qa"]);
    for bot in &file.bots {
        assert!(!bot.master && bot.provider.is_none() && bot.model.is_none(), "{}", bot.handle);
        assert_eq!(bot.skills, ["dev-delivery"]);
        assert!(!bot.instructions.contains("SKILL.md"), "{}: the skill reaches the bot without a path", bot.handle);
    }
    for (workflow, (name, steps)) in file.workflows.iter().zip(routes()) {
        assert_eq!(workflow.name, name);
        assert!(!workflow.when_to_use.trim().is_empty(), "{name}");
        assert_eq!(workflow.definition.version, WORKFLOW_FORMAT, "{name}");
        assert_eq!(workflow.definition.start.as_deref(), Some(steps[0].id), "{name}");
        let shapes: Vec<Shape> = workflow.definition.steps.iter().map(shape_of).collect();
        assert_eq!(shapes, steps, "{name}");
        for step in &workflow.definition.steps {
            assert_eq!(step.bot, None, "{name}: {} names no bot", step.name);
            assert!(!step.instructions.trim().is_empty(), "{name}: {}", step.name);
        }
    }
    assert_eq!(file.workflows.len(), 4);
}

#[test]
fn nothing_in_the_bundle_mentions_the_retired_coordinator() {
    let file = bundle();
    let [skill] = &file.skills[..] else { panic!("one skill") };
    assert_eq!(skill.slug, "dev-delivery");
    let decoded = config_file::decode_skill(skill).unwrap();
    let paths: Vec<&str> = decoded.blobs.iter().map(|b| b.path.as_str()).collect();
    assert_eq!(paths, ["FLOW-NEXT-LICENSE", "NOTICE", "SKILL.md", "assets/spec.md", "references/receipts.md"]);
    let mut texts: Vec<(String, String)> =
        decoded.blobs.iter().map(|b| (b.path.clone(), String::from_utf8(b.bytes.clone()).unwrap())).collect();
    texts.extend(file.bots.iter().map(|b| (b.handle.clone(), b.instructions.clone())));
    for workflow in &file.workflows {
        texts.push((workflow.name.clone(), workflow.when_to_use.clone()));
        texts.extend(workflow.definition.steps.iter().map(|s| (s.name.clone(), s.instructions.clone())));
    }
    for (place, text) in texts {
        for retired in ["coordinator.py", "stages/", "state.json", "orchestration track", "publication.py"] {
            assert!(!text.contains(retired), "{place} mentions {retired}");
        }
    }
    // Sonata makes the copy of the code, runs the rounds and leaves publication for later: no step asks for them.
    for step in file.workflows.iter().flat_map(|w| &w.definition.steps) {
        let text = step.instructions.to_lowercase();
        for word in ["coordinator", "batch", "worktree", "publish", "track"] {
            assert!(!text.contains(word), "{} mentions {word}", step.name);
        }
    }
}

/// In the second live trial a spec the PM approved held "R1: … @dev-qa verifies its visible placement in the
/// permitted browser". The step that writes a spec and the skill's spec guidance keep Sonata's process out of it.
#[test]
fn the_spec_guidance_keeps_who_checks_it_out_of_the_requirements() {
    let rule = "Requirements describe what the product does for its users, never who checks it, which bot runs or how \
                Sonata works.";
    let file = bundle();
    let spec_steps: Vec<_> = file
        .workflows
        .iter()
        .flat_map(|w| &w.definition.steps)
        .filter(|s| s.instructions.starts_with("Write a spec for the request"))
        .collect();
    assert_eq!(spec_steps.len(), 2, "Dev: Feature and Dev: Large feature write a spec");
    for step in spec_steps {
        assert!(step.instructions.contains(rule), "{}: {}", step.name, step.instructions);
    }
    let decoded = config_file::decode_skill(&file.skills[0]).unwrap();
    let skill = decoded.blobs.iter().find(|b| b.path == "SKILL.md").expect("SKILL.md");
    assert!(String::from_utf8(skill.bytes.clone()).unwrap().contains(rule), "the skill's spec guidance");
}

/// In the first live Large feature trial the planner told of the parts' progress in its plan result, handed it in
/// again as parts ended and wrote to the user about them. The step hands in its plan once, right after starting the
/// parts, and leaves them to Sonata.
#[test]
fn the_plan_step_hands_in_its_plan_once_and_leaves_the_parts_to_sonata() {
    let file = bundle();
    let mut steps = file.workflows.iter().flat_map(|w| &w.definition.steps);
    let plan = steps.find(|s| s.automatic_child_review).expect("the step that plans the parts");
    for rule in [
        "Right after submitting the plan, hand in once with `sbot result --verdict passed`",
        "A failure, blocker or unresolved question stops advancement for the whole plan",
        "user must approve it again",
        "Don't write to the user about the parts",
        "The result describes the plan, never its progress",
    ] {
        assert!(plan.instructions.contains(rule), "{rule}: {}", plan.instructions);
    }
}

/// In the same trial a part's reviewer read the whole delivery's change and held the part to requirements other parts
/// build. A part's steps keep its writer and reviewer to the part, from the commit the Code section says it started
/// from.
#[test]
fn a_parts_writer_and_reviewer_keep_to_the_part() {
    let file = bundle();
    let steps = || file.workflows.iter().flat_map(|w| &w.definition.steps);
    let named = |name: &str| steps().filter(|s| s.name == name).collect::<Vec<_>>();
    let (makers, reviewers) = (named("Make the change"), named("Review the change"));
    assert_eq!((makers.len(), reviewers.len()), (2, 2), "Dev: Quick fix and Dev: Feature make and review a change");
    for step in makers {
        let rule = "When the Code section says this is one part of a larger change, build only the acceptance \
                    criteria the request names.";
        assert!(step.instructions.contains(rule), "{}", step.instructions);
    }
    for step in reviewers {
        for rule in [
            "where `<base>` is the branch or commit the Code section says the work started from",
            "When the Code section says this is one part of a larger change, review only this part's change, against \
             the acceptance criteria its request names.",
        ] {
            assert!(step.instructions.contains(rule), "{rule}: {}", step.instructions);
        }
    }
}

/// Fix a defect proves the defect from the commits: the test is committed alone, before any fix, run on its own, and
/// another bot judges that it fails for the reason the user reported. The engine names the command and the commit to
/// rerun; the steps carry the judgment. The review of the fix reviews as Review the change does.
#[test]
fn the_defect_steps_keep_the_failing_test_apart_from_the_fix() {
    let file = bundle();
    let route = file.workflows.iter().find(|w| w.name == "Dev: Fix a defect").expect("the route");
    let step = |id: &str| route.definition.steps.iter().find(|s| s.id == id).expect(id).instructions.clone();
    let cases: [(&str, &[&str]); 3] = [
        ("reproduce", &["Fix nothing here", "Run only the new test", "Commit the test alone", "failed_as_expected"]),
        ("confirm", &["Change no files in the code", "fails for the reason the request reports", "failed_as_expected"]),
        ("fix", &["Fix the cause", "Change the test only when it is wrong", "Never push"]),
    ];
    for (id, rules) in cases {
        for rule in rules {
            assert!(step(id).contains(rule), "{id}: {rule}: {}", step(id));
        }
    }
    let feature = file.workflows.iter().find(|w| w.name == "Dev: Feature").unwrap();
    let review_change = feature.definition.steps.iter().find(|s| s.id == "review").unwrap();
    assert_eq!(step("review"), review_change.instructions);
    let decoded = config_file::decode_skill(&file.skills[0]).unwrap();
    let skill = decoded.blobs.iter().find(|b| b.path == "SKILL.md").expect("SKILL.md");
    let skill = String::from_utf8(skill.bytes.clone()).unwrap();
    assert!(skill.contains("## A defect, test first"), "the skill's judgment for the defect steps");
}

/// The JSON examples in a step's instructions: the lines that start with `{`.
fn examples(instructions: &str) -> Vec<serde_json::Value> {
    let lines = instructions.lines().filter(|line| line.starts_with('{'));
    lines.map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"))).collect()
}

#[test]
fn the_examples_in_the_step_instructions_are_what_sonata_accepts() {
    let file = bundle();
    let steps = || file.workflows.iter().flat_map(|w| &w.definition.steps);
    let mut stages = Vec::new();
    for step in steps().filter(|s| s.verdict.as_ref().is_some_and(|v| v.evidence == Evidence::Receipt)) {
        let [example] = &examples(&step.instructions)[..] else { panic!("{}: one example receipt", step.name) };
        let receipt: bridge_proto::receipt::Receipt = serde_json::from_value(example.clone()).unwrap();
        assert_eq!(receipt.validate(), Ok(()), "{}", step.name);
        assert_eq!((receipt.version, &receipt.candidate, &receipt.scope_key), (3, &None, &None), "{}", step.name);
        stages.push((step.name.as_str(), serde_json::to_value(receipt.stage).unwrap()));
    }
    let stage = |name: &str| serde_json::json!(name);
    assert_eq!(
        stages,
        [
            ("Review the change", stage("review_change")),
            ("Reproduce the defect", stage("implement_change")),
            ("Check the reproduction", stage("review_change")),
            ("Review the fix", stage("review_change")),
            ("Review the spec", stage("review_spec")),
            ("Review the change", stage("review_change")),
            ("Check the requirements", stage("verify_completion")),
            ("Review the spec", stage("review_spec")),
            ("Check the requirements", stage("verify_completion")),
        ]
    );
    let plan = steps().find(|s| s.automatic_child_review).expect("the step that plans the parts");
    let [example] = &examples(&plan.instructions)[..] else { panic!("one example plan") };
    let parts: sonata_core::orchestration::Plan = serde_json::from_value(example.clone()).unwrap();
    assert_eq!(parts.tasks.len(), 2);
    assert_eq!(parts.tasks[0].key, "export");
    assert_eq!(parts.tasks[1].depends_on, ["export"]);
    assert!(parts.tasks[0].acceptance_criteria[0].contains("Download"));
    for part in &parts.tasks {
        assert_eq!(part.executor, sonata_core::orchestration::Executor::Workflow { name: "Dev: Quick fix".into() });
        assert!(!part.files.is_empty(), "{}: the spec goes with each part", part.key);
    }
    assert!(parts.tasks.iter().any(|t| !t.depends_on.is_empty()), "the example orders its parts");
}

/// The text cut before each `## ` heading: what comes before the first heading, then one section per heading.
fn sections(text: &str) -> Vec<&str> {
    let mut cuts = vec![0];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if at > 0 && line.starts_with("## ") {
            cuts.push(at);
        }
        at += line.len();
    }
    cuts.push(text.len());
    cuts.windows(2).map(|cut| &text[cut[0]..cut[1]]).collect()
}

/// Bots read the receipt contract of the docs as the skill's format, without the section for the engine's implementer
/// and the one for batches of the retired coordinator. Every section the reference keeps is the doc's, byte for byte.
#[test]
fn the_skill_carries_the_receipt_contract_of_the_docs() {
    let docs = std::fs::read_to_string(root().join("docs/development/receipt-contract.md")).unwrap();
    let pack = root().join("workflow-packs/development/skills/dev-delivery/references/receipts.md");
    let pack = std::fs::read_to_string(pack).unwrap();
    let file = bundle();
    let bundled = file.skills[0].files.iter().find(|f| f.path == "references/receipts.md").unwrap();
    for (place, reference) in [("skill folder", pack.as_str()), ("bundle", bundled.text.as_deref().unwrap())] {
        let mut kept = sections(reference).into_iter().peekable();
        let mut left_out = vec![];
        for section in sections(&docs) {
            if kept.next_if_eq(&section).is_none() {
                left_out.push(section.lines().next().unwrap_or_default());
            }
        }
        assert_eq!(kept.next(), None, "{place}: a section that is not the doc's, or not in the doc's order");
        assert_eq!(left_out, ["## Snapshot and storage", "## Earlier Deliver batches"], "{place}");
        // Nothing the reference keeps points at a section it leaves out.
        let words = reference.split_whitespace().collect::<Vec<_>>().join(" ");
        for rest in words.split("see \"").skip(1) {
            let name = rest.split('"').next().unwrap();
            assert!(reference.lines().any(|l| l.strip_prefix("## ") == Some(name)), "{place} points at \"{name}\"");
        }
    }
}

#[test]
fn the_receipt_contract_recommends_another_ai_company_without_enforcing_it() {
    let docs = std::fs::read_to_string(root().join("docs/development/receipt-contract.md")).unwrap();
    let words = docs.split_whitespace().collect::<Vec<_>>().join(" ");
    let (_, rules) = words.split_once("Sonata enforces their rules:").expect("the routes' rules");
    let (enforced, _) = rules.split_once(". ").unwrap();
    assert!(!enforced.contains("AI company"), "Sonata enforces:{enforced}");
    assert!(words.contains(
        "Sonata recommends, but doesn't require, a reviewer and a tester from another AI company than the writer; \
         with bots of one company the routes run the same."
    ));
}

#[tokio::test]
async fn the_pack_imports_into_a_project_before_its_delivery_setup_exists() {
    let h = harness_after(|_| {});
    h.engine.finish_setup(None).unwrap();
    assert!(h.engine.delivery_settings().unwrap().settings.is_none(), "no Delivery setup yet");
    let bundle = h.paths.data_dir.join("development.sonata.yaml");
    std::fs::write(&bundle, BUNDLE).unwrap();
    let providers: ImportProviders =
        [("dev-writer", Provider::Codex), ("dev-reviewer", Provider::Claude), ("dev-qa", Provider::Claude)]
            .into_iter()
            .map(|(handle, provider)| (handle.to_string(), ImportProvider { provider, model: None }))
            .collect();
    let preview = h.engine.preview_config_import_with_providers(&bundle, &providers).unwrap();
    assert!(preview.can_add_new, "{preview:?}");
    let ImportOutcome::Done { report } =
        h.engine.import_config_with_providers(&bundle, ImportMode::AddNew, &preview.token, &providers).unwrap()
    else {
        panic!("changed")
    };
    assert!(report.error.is_none(), "{report:?}");

    let flows = h.engine.list_workflows().unwrap();
    let names: Vec<&str> = flows.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        sorted(names.iter().map(|n| n.to_string()).collect()),
        ["Dev: Feature", "Dev: Fix a defect", "Dev: Large feature", "Dev: Quick fix"]
    );
    for flow in &flows {
        for step in &flow.def.steps {
            assert!(step.bot_id.is_empty(), "{}: {} takes its bot from Delivery setup", flow.name, step.name);
            assert_eq!(step.role.is_some(), step.kind.is_bot(), "{}: {}", flow.name, step.name);
            assert_eq!(step.plan_review.is_some(), flow.name == "Dev: Large feature" && step.id == "plan");
            if let Some(review) = &step.plan_review {
                assert_eq!((review.role, review.max_rounds), (DeliveryRole::Reviewer, 3));
                assert!(review.instructions.contains("missing dependencies"));
                assert!(review.instructions.contains("review_plan"));
            }
        }
    }
    let skill = h.paths.skills_dir().join("dev-delivery");
    for name in ["SKILL.md", "assets/spec.md", "references/receipts.md", "NOTICE", "FLOW-NEXT-LICENSE"] {
        assert!(skill.join(name).is_file(), "missing skill resource: {name}");
    }
    for gone in ["scripts", "references/coordinator.md", "references/context.md", "references/stages.md"] {
        assert!(!skill.join(gone).exists(), "retired skill resource: {gone}");
    }
}
