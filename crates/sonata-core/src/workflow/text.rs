use std::collections::HashSet;

use crate::model::{
    Arrow, DeliveryRole, Evidence, NewWorkflow, ReviewLoop, Step, StepKind, VerdictRule, WorkflowDef, DONE,
    WORKFLOW_FORMAT,
};

const APPROVAL_LINE: &str = "Approval: user";
const ROLE: &str = "Role:";
const ROLES: [DeliveryRole; 3] = [DeliveryRole::Writer, DeliveryRole::Reviewer, DeliveryRole::Qa];
const SUBTASKS: &str = "Subtasks:";
const VERDICT: &str = "Verdict:";
const REVIEWS: &str = "Reviews:";
const DIFFERENT: &str = "Different company from:";
/// The keys of the lines that set a step's gates, between its Bot line and its arrows.
const PLAN_REVIEW: &str = "Plan review:";
const GATE_KEYS: [&str; 4] = [VERDICT, REVIEWS, DIFFERENT, PLAN_REVIEW];
const REQUIRED: &str = "required";
const WITH_EVIDENCE: &str = "with evidence";
const COVERING: &str = "with evidence for every approved requirement";
const DEFAULT_ROUNDS: u32 = 3;

pub fn format_text(name: &str, when: &str, def: &WorkflowDef, handle_of: impl Fn(&str) -> String) -> String {
    let mut out = format!("Workflow: {}\n", name.trim());
    if !when.trim().is_empty() {
        out.push_str(&format!("When: {}\n", when.trim()));
    }
    for s in ordered(def) {
        let doer = match (s.kind, s.role) {
            (StepKind::Bot, Some(role)) => format!("{ROLE} {}", role.as_str()),
            (StepKind::Bot, None) => format!("Bot: @{}", handle_of(&s.bot_id)),
            (StepKind::Approval, _) => APPROVAL_LINE.to_string(),
        };
        out.push_str(&format!("\n## {}\n{doer}\n", s.name.trim()));
        if s.automatic_child_review {
            out.push_str("Subtasks: automatic\n");
        }
        if let Some(review) = &s.plan_review {
            out.push_str(&format!("Plan review: {}\n", serde_json::to_string(review).unwrap()));
        }
        for line in gate_lines(def, s) {
            out.push_str(&format!("{line}\n"));
        }
        for a in &s.arrows {
            out.push_str(&format!("{}\n", arrow_text(def, a)));
        }
        out.push_str(&format!("\n{}\n", s.instructions.trim()));
    }
    out
}

/// A line per step: its name, who does it and its arrows. A step that takes its bot from a Delivery role names the
/// role, and the bot `def` gives it, if any: the engine fills in the bot the project's Delivery setup chose.
pub fn list_entry(name: &str, when: &str, def: &WorkflowDef, handle_of: impl Fn(&str) -> String) -> String {
    let mut out = match when.trim() {
        "" => name.trim().to_string(),
        when => format!("{}: {when}", name.trim()),
    };
    for s in ordered(def) {
        let arrows = if s.arrows.is_empty() {
            format!("-> {DONE_NAME}")
        } else {
            s.arrows.iter().map(|a| arrow_text(def, a)).collect::<Vec<_>>().join("; ")
        };
        let who = match (s.kind, s.role) {
            (StepKind::Bot, Some(role)) if s.bot_id.is_empty() => {
                format!("{}: no bot chosen in Delivery setup yet", role.as_str())
            }
            (StepKind::Bot, Some(role)) => format!("{}: @{}", role.as_str(), handle_of(&s.bot_id)),
            (StepKind::Bot, None) => format!("@{}", handle_of(&s.bot_id)),
            (StepKind::Approval, _) => "approval by the user".to_string(),
        };
        out.push_str(&format!("\n  {} ({who}): {arrows}", s.name.trim()));
    }
    out
}

const DONE_NAME: &str = "Done";

fn gate_lines(def: &WorkflowDef, s: &Step) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(verdict) = &s.verdict {
        let rule = match verdict {
            VerdictRule { covers_approved: true, .. } => COVERING,
            VerdictRule { evidence: Evidence::Receipt, .. } => WITH_EVIDENCE,
            VerdictRule { evidence: Evidence::None, .. } => REQUIRED,
        };
        lines.push(format!("{VERDICT} {rule}"));
    }
    if let Some(review) = &s.review {
        let unit = if review.max_rounds == 1 { "round" } else { "rounds" };
        lines.push(format!("{REVIEWS} {} ({} {unit})", step_name(def, &review.maker), review.max_rounds));
    }
    for id in &s.independent_of {
        lines.push(format!("{DIFFERENT} {}", step_name(def, id)));
    }
    lines
}

fn step_name<'a>(def: &'a WorkflowDef, id: &'a str) -> &'a str {
    def.steps.iter().find(|t| t.id == id).map_or(id, |t| t.name.trim())
}

fn ordered(def: &WorkflowDef) -> impl Iterator<Item = &Step> {
    let start = def.start.as_deref().and_then(|id| def.steps.iter().find(|s| s.id == id));
    start.into_iter().chain(def.steps.iter().filter(|s| Some(s.id.as_str()) != def.start.as_deref()))
}

fn arrow_text(def: &WorkflowDef, a: &Arrow) -> String {
    let target = match def.steps.iter().find(|t| t.id == a.to) {
        Some(t) if a.to != DONE => t.name.trim().to_string(),
        _ => DONE_NAME.to_string(),
    };
    match a.outcome.as_deref().map(str::trim).filter(|o| !o.is_empty()) {
        Some(o) => format!("{o} -> {target}"),
        None => format!("-> {target}"),
    }
}

struct Block {
    name: String,
    doer: Doer,
    header: Header,
    arrows: Vec<(Option<String>, String)>,
    instructions: String,
}

/// Who does a step, as its first line says.
enum Doer {
    /// "Bot: @handle".
    Bot(String),
    /// "Role: writer": the bot the project's Delivery setup chose for the role.
    Role(DeliveryRole),
    /// "Approval: user".
    User,
}

/// The lines between a step's Bot, Role or Approval line and its arrows. Step names are resolved later.
#[derive(Default)]
struct Header {
    automatic_child_review: Option<bool>,
    plan_review: Option<crate::model::PlanReviewConfig>,
    verdict: Option<VerdictRule>,
    reviews: Option<String>,
    different: Vec<String>,
}

impl Header {
    /// Takes one line of the header; false when the line is not one of its keys.
    fn read(&mut self, step: &str, line: &str) -> Result<bool, String> {
        let twice = |key: &str| Err(format!("Step \"{step}\" has two \"{key}\" lines."));
        if let Some(value) = line.strip_prefix(SUBTASKS) {
            if self.automatic_child_review.is_some() {
                return twice(SUBTASKS);
            }
            self.automatic_child_review = Some(match value.trim() {
                "automatic" => true,
                "review" => false,
                _ => return Err("Subtasks must be automatic or review.".into()),
            });
        } else if let Some(value) = line.strip_prefix(PLAN_REVIEW) {
            if self.plan_review.is_some() {
                return twice(PLAN_REVIEW);
            }
            self.plan_review = Some(serde_json::from_str(value).map_err(|e| format!("Invalid plan review: {e}"))?);
        } else if let Some(value) = line.strip_prefix(VERDICT) {
            if self.verdict.is_some() {
                return twice(VERDICT);
            }
            let rules = || {
                format!(
                    "Step \"{step}\": write \"{VERDICT} {REQUIRED}\", \"{VERDICT} {WITH_EVIDENCE}\" or \"{VERDICT} \
                     {COVERING}\"."
                )
            };
            let (evidence, covers_approved) = match value.trim() {
                REQUIRED => (Evidence::None, false),
                WITH_EVIDENCE => (Evidence::Receipt, false),
                COVERING => (Evidence::Receipt, true),
                _ => return Err(rules()),
            };
            self.verdict = Some(VerdictRule { evidence, covers_approved, proves: None });
        } else if let Some(value) = line.strip_prefix(REVIEWS) {
            if self.reviews.is_some() {
                return twice(REVIEWS);
            }
            self.reviews = Some(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix(DIFFERENT) {
            self.different.push(value.trim().to_string());
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn has_gates(&self) -> bool {
        self.plan_review.is_some() || self.verdict.is_some() || self.reviews.is_some() || !self.different.is_empty()
    }
}

/// Who a "Bot: @handle", "Role: writer" or "Approval: user" line names; None for any other line.
fn doer(line: &str) -> Option<Doer> {
    let line = line.trim();
    if let Some(who) = line.strip_prefix("Approval:") {
        return (who.trim() == "user").then_some(Doer::User);
    }
    if let Some(word) = line.strip_prefix(ROLE) {
        return ROLES.into_iter().find(|role| role.as_str() == word.trim()).map(Doer::Role);
    }
    let handle = line.strip_prefix("Bot:")?.trim().trim_start_matches('@');
    (!handle.is_empty()).then(|| Doer::Bot(handle.to_string()))
}

/// "Write spec (2 rounds)", or "Write spec" for 3 rounds. A step's own name may end in parentheses.
fn review_of(step: &str, value: &str, id_of: impl Fn(&str) -> Result<String, String>) -> Result<ReviewLoop, String> {
    let (maker, max_rounds) = match (id_of(value), value.strip_suffix(')').and_then(|v| v.rsplit_once('('))) {
        (Ok(maker), _) => (maker, DEFAULT_ROUNDS),
        (Err(why), None) => return Err(why),
        (Err(_), Some((name, rounds))) => {
            let name = name.trim();
            let rounds = rounds_in(rounds).ok_or_else(|| {
                format!(
                    "Step \"{step}\": write \"{REVIEWS} <step name> (N rounds)\", for example \"{REVIEWS} {name} \
                     ({DEFAULT_ROUNDS} rounds)\"."
                )
            })?;
            (id_of(name)?, rounds)
        }
    };
    Ok(ReviewLoop { maker, max_rounds, lessons: false, scaled: false })
}

fn rounds_in(text: &str) -> Option<u32> {
    let text = text.trim();
    text.strip_suffix("rounds").or_else(|| text.strip_suffix("round"))?.trim().parse().ok()
}

pub fn parse_text(
    text: &str,
    bot_id_of: impl Fn(&str) -> Option<String>,
    keep: Option<&WorkflowDef>,
) -> Result<NewWorkflow, String> {
    let bad_start = || "The definition must start with \"Workflow: <name>\".".to_string();
    let mut sections: Vec<Vec<&str>> = Vec::new();
    let mut head: Vec<&str> = Vec::new();
    for line in text.lines() {
        if line.starts_with("## ") {
            sections.push(vec![line]);
        } else {
            match sections.last_mut() {
                Some(s) => s.push(line),
                None => head.push(line),
            }
        }
    }
    let mut name = None;
    let mut when = String::new();
    for line in head.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        if let Some(n) = line.strip_prefix("Workflow:") {
            name.get_or_insert_with(|| n.trim().to_string());
        } else if let Some(w) = line.strip_prefix("When:") {
            when = w.trim().to_string();
        }
    }
    let name = name.filter(|n| !n.is_empty()).ok_or_else(bad_start)?;

    let mut blocks = Vec::new();
    for lines in &sections {
        let step_name = lines[0][3..].trim().to_string();
        let no_bot = || {
            format!(
                "Step \"{step_name}\" needs a \"Bot: @handle\", \"{ROLE} writer|reviewer|qa\" or \"{APPROVAL_LINE}\" \
                 line right after its heading."
            )
        };
        let doer = lines.get(1).and_then(|l| doer(l)).ok_or_else(no_bot)?;
        let mut header = Header::default();
        let mut i = 2;
        while let Some(line) = lines.get(i) {
            if !header.read(&step_name, line.trim())? {
                break;
            }
            i += 1;
        }
        if matches!(doer, Doer::User) && header.has_gates() {
            return Err(format!(
                "Step \"{step_name}\" is approved by the user, so it takes no Verdict, Reviews or Different company \
                 from line."
            ));
        }
        let mut arrows = Vec::new();
        while let Some(line) = lines.get(i).map(|l| l.trim()).filter(|l| !l.is_empty() && l.contains("->")) {
            let (outcome, target) = line.split_once("->").unwrap_or((line, ""));
            let outcome = Some(outcome.trim().to_string()).filter(|o| !o.is_empty());
            arrows.push((outcome, target.trim().to_string()));
            i += 1;
        }
        if let Some(key) = lines.get(i).and_then(|l| GATE_KEYS.iter().find(|k| l.trim().starts_with(**k))) {
            return Err(format!("Step \"{step_name}\": put its \"{key}\" line before its arrows."));
        }
        let instructions = lines[i..].join("\n").trim().to_string();
        blocks.push(Block { name: step_name, doer, header, arrows, instructions });
    }

    let kept = |n: &str| keep.and_then(|k| k.steps.iter().find(|s| s.name.trim().eq_ignore_ascii_case(n)));
    let mut ids: Vec<Option<String>> = Vec::new();
    let mut used: HashSet<String> = HashSet::new();
    for b in &blocks {
        let id = kept(&b.name).map(|s| s.id.clone()).filter(|id| used.insert(id.clone()));
        ids.push(id);
    }
    if let Some(k) = keep {
        used.extend(k.steps.iter().map(|s| s.id.clone()));
    }
    for id in ids.iter_mut().filter(|id| id.is_none()) {
        let fresh = (1..).map(|k| format!("s{k}")).find(|c| !used.contains(c)).unwrap_or_default();
        used.insert(fresh.clone());
        *id = Some(fresh);
    }
    let ids: Vec<String> = ids.into_iter().flatten().collect();

    let find = |name: &str| blocks.iter().position(|t| t.name.eq_ignore_ascii_case(name));
    let mut steps = Vec::new();
    for (b, id) in blocks.iter().zip(&ids) {
        let (kind, bot_id, role) = match &b.doer {
            Doer::Bot(handle) => {
                let id = bot_id_of(handle)
                    .ok_or_else(|| format!("No bot named @{handle}. Run `sbot bots` to see your teammates."))?;
                (StepKind::Bot, id, None)
            }
            Doer::Role(role) => (StepKind::Bot, String::new(), Some(*role)),
            Doer::User => (StepKind::Approval, String::new(), None),
        };
        let mut arrows = Vec::new();
        for (outcome, target) in &b.arrows {
            let to = if target.eq_ignore_ascii_case(DONE) {
                DONE.to_string()
            } else {
                let at = find(target).ok_or_else(|| {
                    format!("Step \"{}\": \"{target}\" is not a step of this workflow, or Done.", b.name)
                })?;
                ids[at].clone()
            };
            arrows.push(Arrow { to, outcome: outcome.clone() });
        }
        let id_of = |name: &str| {
            find(name)
                .map(|at| ids[at].clone())
                .ok_or_else(|| format!("Step \"{}\": \"{name}\" is not a step of this workflow.", b.name))
        };
        // The text has no line for the proof a step gives of a defect: an edit keeps it from the step of the same
        // name, while the step still reports a verdict.
        let proves = kept(&b.name).and_then(|s| s.verdict.as_ref()).and_then(|rule| rule.proves);
        let verdict = b.header.verdict.clone().map(|rule| VerdictRule { proves, ..rule });
        // Nor for a loop's lessons or its scale: an edit keeps them from the step of the same name.
        let was = kept(&b.name).and_then(|s| s.review.as_ref());
        let (lessons, scaled) = (was.is_some_and(|r| r.lessons), was.is_some_and(|r| r.scaled));
        let review = b.header.reviews.as_deref().map(|value| review_of(&b.name, value, id_of)).transpose()?;
        let review = review.map(|r| ReviewLoop { lessons, scaled, ..r });
        let independent_of = b.header.different.iter().map(|name| id_of(name)).collect::<Result<Vec<_>, _>>()?;
        let pos = kept(&b.name).filter(|s| &s.id == id).and_then(|s| s.pos.clone());
        steps.push(Step {
            quality: kept(&b.name).and_then(|s| s.quality),
            plan_review: b.header.plan_review.clone().or_else(|| kept(&b.name)?.plan_review.clone()),
            automatic_child_review: b
                .header
                .automatic_child_review
                .unwrap_or_else(|| kept(&b.name).is_some_and(|s| s.automatic_child_review)),
            id: id.clone(),
            name: b.name.clone(),
            bot_id,
            instructions: b.instructions.clone(),
            arrows,
            pos,
            kind,
            verdict,
            review,
            independent_of,
            role,
        });
    }
    let def = WorkflowDef {
        version: WORKFLOW_FORMAT,
        start: ids.first().cloned(),
        steps,
        start_pos: keep.and_then(|k| k.start_pos.clone()),
        done_pos: keep.and_then(|k| k.done_pos.clone()),
    };
    Ok(NewWorkflow { name, when_to_use: when, def })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DeliveryRole, Evidence, Pos, Proof, ReviewLoop, VerdictRule, APPROVED, CHANGES_REQUESTED};

    fn arrow(to: &str, outcome: Option<&str>) -> Arrow {
        Arrow { to: to.into(), outcome: outcome.map(Into::into) }
    }

    fn st(id: &str, name: &str, bot: &str, instructions: &str, arrows: Vec<Arrow>, x: f64) -> Step {
        Step { instructions: instructions.into(), arrows, pos: Some(Pos { x, y: 10.0 }), ..Step::bot(id, name, bot) }
    }

    fn ticket() -> NewWorkflow {
        NewWorkflow {
            name: "Ticket to merge request".into(),
            when_to_use: "A request to build, from its plan to an opened merge request.".into(),
            def: WorkflowDef {
                version: WORKFLOW_FORMAT,
                start: Some("plan".into()),
                steps: vec![
                    st("plan", "Plan", "b-plan", "Write the plan.", vec![arrow("implement", None)], 1.0),
                    st(
                        "implement",
                        "Implement",
                        "b-feature",
                        "Build it.\n\nKeep it small.",
                        vec![arrow("review", None)],
                        2.0,
                    ),
                    st(
                        "review",
                        "Review",
                        "b-review",
                        "Review the change.",
                        vec![arrow("test", Some("approved")), arrow("implement", Some("changes requested"))],
                        3.0,
                    ),
                    st(
                        "test",
                        "Test",
                        "b-testing",
                        "Run the tests.",
                        vec![arrow(DONE, Some("passed")), arrow("implement", Some("failed"))],
                        4.0,
                    ),
                ],
                start_pos: Some(Pos { x: 0.0, y: 0.0 }),
                done_pos: Some(Pos { x: 9.0, y: 9.0 }),
            },
        }
    }

    fn handle_of(id: &str) -> String {
        id.trim_start_matches("b-").to_string()
    }

    fn bot_id_of(handle: &str) -> Option<String> {
        ["plan", "feature", "review", "testing"].contains(&handle).then(|| format!("b-{handle}"))
    }

    fn write(w: &NewWorkflow) -> String {
        format_text(&w.name, &w.when_to_use, &w.def, handle_of)
    }

    #[test]
    fn the_ticket_workflow_round_trips() {
        let w = ticket();
        let text = write(&w);
        assert!(text.starts_with("Workflow: Ticket to merge request\nWhen: A request"));
        assert!(text.contains(
            "## Review\nBot: @review\napproved -> Test\nchanges requested -> Implement\n\nReview the change.\n"
        ));
        assert!(text.contains("passed -> Done\n"));
        assert!(text.ends_with("Run the tests.\n") && !text.ends_with("\n\n"));
        let parsed = parse_text(&text, bot_id_of, Some(&w.def)).unwrap();
        assert_eq!(parsed, w);
        assert_eq!(write(&parsed), text);
    }

    #[test]
    fn a_list_entry_names_each_steps_bot_and_arrows() {
        let w = ticket();
        assert_eq!(
            list_entry(&w.name, &w.when_to_use, &w.def, handle_of),
            "Ticket to merge request: A request to build, from its plan to an opened merge request.\n\
             \x20 Plan (@plan): -> Implement\n\
             \x20 Implement (@feature): -> Review\n\
             \x20 Review (@review): approved -> Test; changes requested -> Implement\n\
             \x20 Test (@testing): passed -> Done; failed -> Implement"
        );
        let mut solo = w.def.clone();
        solo.steps.truncate(1);
        solo.steps[0].arrows.clear();
        assert_eq!(list_entry(" Solo ", "  ", &solo, handle_of), "Solo\n  Plan (@plan): -> Done");
    }

    #[test]
    fn instructions_keep_third_level_headings() {
        let text = "Workflow: W\n\n## One\nBot: @plan\n\nDo this.\n### Notes\nMind it.\n";
        let w = parse_text(text, bot_id_of, None).unwrap();
        assert_eq!(w.def.steps[0].instructions, "Do this.\n### Notes\nMind it.");
        assert_eq!(w.when_to_use, "");
    }

    #[test]
    fn an_edit_keeps_ids_and_positions_by_step_name() {
        let w = ticket();
        let text = write(&w).replace("Implement", "Build");
        let parsed = parse_text(&text, bot_id_of, Some(&w.def)).unwrap();
        let ids: Vec<&str> = parsed.def.steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["plan", "s1", "review", "test"]);
        assert_eq!(parsed.def.steps[1].pos, None);
        assert_eq!(parsed.def.steps[2].pos, w.def.steps[2].pos);
        assert_eq!(parsed.def.steps[0].arrows[0].to, "s1");
        assert_eq!(parsed.def.steps[2].arrows[1].to, "s1");
        let lower = text.replace("## Review", "## REVIEW");
        let again = parse_text(&lower, bot_id_of, Some(&w.def)).unwrap();
        assert_eq!(again.def.steps[2].id, "review");
    }

    #[test]
    fn parse_errors_say_what_to_fix() {
        let err = |t: &str| parse_text(t, bot_id_of, None).unwrap_err();
        assert_eq!(err("## One\nBot: @plan\n\nx"), "The definition must start with \"Workflow: <name>\".");
        assert_eq!(
            err("Workflow: W\n\n## One\n\nx"),
            "Step \"One\" needs a \"Bot: @handle\", \"Role: writer|reviewer|qa\" or \"Approval: user\" line right after \
             its heading."
        );
        for line in ["Role: designer", "Role:", "Role: Writer"] {
            assert_eq!(
                err(&format!("Workflow: W\n\n## One\n{line}\n\nx")),
                "Step \"One\" needs a \"Bot: @handle\", \"Role: writer|reviewer|qa\" or \"Approval: user\" line \
                 right after its heading.",
                "{line}"
            );
        }
        assert_eq!(
            err("Workflow: W\n\n## One\nBot: @ghost\n\nx"),
            "No bot named @ghost. Run `sbot bots` to see your teammates."
        );
        assert_eq!(
            err("Workflow: W\n\n## One\nBot: plan\n-> Nowhere\n\nx"),
            "Step \"One\": \"Nowhere\" is not a step of this workflow, or Done."
        );
    }

    const TICKET: &str = "Workflow: Ticket to merge request\n\
        When: A request to build, from its plan to an opened merge request.\n\
        \n## Plan\nBot: @plan\n-> Implement\n\nWrite the plan.\n\
        \n## Implement\nBot: @feature\n-> Review\n\nBuild it.\n\nKeep it small.\n\
        \n## Review\nBot: @review\napproved -> Test\nchanges requested -> Implement\n\nReview the change.\n\
        \n## Test\nBot: @testing\npassed -> Done\nfailed -> Implement\n\nRun the tests.\n";

    #[test]
    fn a_definition_without_gates_prints_as_before() {
        assert_eq!(write(&ticket()), TICKET);
    }

    fn gated() -> NewWorkflow {
        let mut w = ticket();
        w.name = "Spec first".into();
        w.when_to_use = "A feature that needs a spec.".into();
        let [plan, implement, review, test] = &mut w.def.steps[..] else { unreachable!() };
        plan.arrows = vec![arrow("review", None)];
        review.verdict = Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: false, proves: None });
        review.review = Some(ReviewLoop { maker: "plan".into(), max_rounds: 2, lessons: false, scaled: false });
        review.independent_of = vec!["plan".into()];
        review.arrows = vec![arrow("test", Some("passed")), arrow("plan", Some("changes_needed"))];
        *test = Step {
            kind: StepKind::Approval,
            instructions: "Check the scope.".into(),
            arrows: vec![arrow("implement", Some(APPROVED)), arrow("plan", Some(CHANGES_REQUESTED))],
            ..st("test", "Approve spec", "", "", vec![], 4.0)
        };
        implement.automatic_child_review = true;
        implement.verdict = Some(VerdictRule::default());
        implement.review = Some(ReviewLoop { maker: "plan".into(), max_rounds: 1, lessons: false, scaled: false });
        implement.independent_of = vec!["plan".into(), "review".into()];
        implement.arrows = vec![arrow(DONE, Some("passed")), arrow("plan", Some("changes_needed"))];
        w
    }

    const GATED: &str = "Workflow: Spec first\nWhen: A feature that needs a spec.\n\
        \n## Plan\nBot: @plan\n-> Review\n\nWrite the plan.\n\
        \n## Implement\nBot: @feature\nSubtasks: automatic\nVerdict: required\nReviews: Plan (1 round)\n\
        Different company from: Plan\nDifferent company from: Review\n\
        passed -> Done\nchanges_needed -> Plan\n\nBuild it.\n\nKeep it small.\n\
        \n## Review\nBot: @review\nVerdict: with evidence\nReviews: Plan (2 rounds)\nDifferent company from: Plan\n\
        passed -> Approve spec\nchanges_needed -> Plan\n\nReview the change.\n\
        \n## Approve spec\nApproval: user\napproved -> Implement\nchanges_requested -> Plan\n\nCheck the scope.\n";

    #[test]
    fn approval_and_review_steps_round_trip() {
        let w = gated();
        assert_eq!(write(&w), GATED);
        assert_eq!(parse_text(GATED, bot_id_of, Some(&w.def)).unwrap(), w);
        let fresh = parse_text(GATED, bot_id_of, None).unwrap();
        let review = &fresh.def.steps[2];
        assert_eq!(
            review.review,
            Some(ReviewLoop { maker: "s1".into(), max_rounds: 2, lessons: false, scaled: false })
        );
        assert_eq!(review.independent_of, ["s1"]);
        assert_eq!(fresh.def.steps[1].independent_of, ["s1", "s3"]);
        let approval = &fresh.def.steps[3];
        assert_eq!((approval.kind, approval.bot_id.as_str()), (StepKind::Approval, ""));
        assert_eq!(write(&fresh), GATED);
    }

    #[test]
    fn a_verdict_that_must_cover_the_approved_requirements_round_trips() {
        let mut w = gated();
        w.def.steps[2].verdict = Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: true, proves: None });
        let text = write(&w);
        assert_eq!(
            text,
            GATED.replace(
                "## Review\nBot: @review\nVerdict: with evidence\n",
                "## Review\nBot: @review\nVerdict: with evidence for every approved requirement\n"
            )
        );
        assert_eq!(parse_text(&text, bot_id_of, Some(&w.def)).unwrap(), w);
    }

    /// The text has no line for a loop's lessons, so an edit keeps them by the step's name, as it keeps its id; a step
    /// that no longer reviews, or a new one, keeps none.
    #[test]
    fn an_edit_keeps_a_loops_lessons() {
        let mut w = gated();
        w.def.steps[2].review = Some(ReviewLoop { maker: "plan".into(), max_rounds: 2, lessons: true, scaled: false });
        let text = write(&w);
        assert_eq!(text, GATED, "the text does not show them");
        assert_eq!(parse_text(&text, bot_id_of, Some(&w.def)).unwrap(), w);
        let fresh = parse_text(&text, bot_id_of, None).unwrap();
        assert!(!fresh.def.steps[2].review.as_ref().unwrap().lessons, "a new workflow keeps none");
        let unreviewed = text.replace("Reviews: Plan (2 rounds)\n", "");
        assert_eq!(parse_text(&unreviewed, bot_id_of, Some(&w.def)).unwrap().def.steps[2].review, None);
    }

    /// Nor has it a line for a scaled loop: an edit keeps it by the step's name, and a new workflow scales none.
    #[test]
    fn an_edit_keeps_a_scaled_loop() {
        let mut w = gated();
        w.def.steps[2].review = Some(ReviewLoop { maker: "plan".into(), max_rounds: 2, lessons: false, scaled: true });
        let text = write(&w);
        assert_eq!(text, GATED, "the text does not show it");
        assert_eq!(parse_text(&text, bot_id_of, Some(&w.def)).unwrap(), w);
        let fresh = parse_text(&text, bot_id_of, None).unwrap();
        assert!(!fresh.def.steps[2].review.as_ref().unwrap().scaled, "a new workflow scales none");
    }

    /// Nor for the proof a step gives of a defect: an edit keeps it by the step's name while the step reports a verdict,
    /// and a new workflow proves nothing.
    #[test]
    fn an_edit_keeps_the_proof_a_step_gives() {
        let mut w = gated();
        w.def.steps[2].verdict.as_mut().unwrap().proves = Some(Proof::PassesAfter);
        let text = write(&w);
        assert_eq!(text, GATED, "the text does not show it");
        assert_eq!(parse_text(&text, bot_id_of, Some(&w.def)).unwrap(), w);
        let fresh = parse_text(&text, bot_id_of, None).unwrap();
        assert_eq!(fresh.def.steps[2].verdict.as_ref().unwrap().proves, None, "a new workflow proves nothing");
        let required = text.replace("Verdict: with evidence\n", "Verdict: required\n");
        let edited = parse_text(&required, bot_id_of, Some(&w.def)).unwrap();
        assert_eq!(edited.def.steps[2].verdict.as_ref().unwrap().proves, Some(Proof::PassesAfter), "kept by the step");
    }

    /// The gated workflow, where Implement takes the bot that writes the code from the project's Delivery setup.
    fn by_role() -> NewWorkflow {
        let mut w = gated();
        let implement = &mut w.def.steps[1];
        (implement.bot_id, implement.role) = (String::new(), Some(DeliveryRole::Writer));
        w
    }

    #[test]
    fn plan_review_survives_text_edits_and_round_trips() {
        let mut w = by_role();
        let step = &mut w.def.steps[1];
        step.automatic_child_review = true;
        step.plan_review = Some(crate::model::PlanReviewConfig {
            role: DeliveryRole::Reviewer,
            max_rounds: 3,
            instructions: "Inspect code.\nCheck dependencies.".into(),
        });
        let text = write(&w);
        assert_eq!(parse_text(&text, bot_id_of, Some(&w.def)).unwrap(), w);
        let edited = text.lines().filter(|l| !l.starts_with(PLAN_REVIEW)).collect::<Vec<_>>().join("\n");
        assert_eq!(parse_text(&edited, bot_id_of, Some(&w.def)).unwrap(), w);
    }

    #[test]
    fn a_role_step_round_trips() {
        let w = by_role();
        let text = write(&w);
        assert_eq!(text, GATED.replace("## Implement\nBot: @feature\n", "## Implement\nRole: writer\n"));
        assert_eq!(parse_text(&text, bot_id_of, Some(&w.def)).unwrap(), w);
        for (word, role) in
            [("writer", DeliveryRole::Writer), ("reviewer", DeliveryRole::Reviewer), ("qa", DeliveryRole::Qa)]
        {
            let text = format!("Workflow: W\n\n## Check\nRole: {word}\nVerdict: required\n\nCheck it.\n");
            let check = parse_text(&text, bot_id_of, None).unwrap().def.steps.remove(0);
            assert_eq!((check.kind, check.bot_id.as_str(), check.role), (StepKind::Bot, "", Some(role)), "{word}");
            assert_eq!(check.verdict, Some(VerdictRule::default()));
            assert_eq!(write(&parse_text(&text, bot_id_of, None).unwrap()), text);
        }
    }

    #[test]
    fn a_list_entry_names_a_role_steps_role_and_the_bot_chosen_for_it() {
        let mut w = by_role();
        let entry = |def: &WorkflowDef| list_entry(&w.name, &w.when_to_use, def, handle_of);
        let line =
            "\n  Implement (writer: no bot chosen in Delivery setup yet): passed -> Done; changes_needed -> Plan\n";
        assert!(entry(&w.def).contains(line), "{}", entry(&w.def));
        w.def.steps[1].bot_id = "b-feature".into();
        let line = "\n  Implement (writer: @feature): passed -> Done; changes_needed -> Plan\n";
        assert!(entry(&w.def).contains(line), "{}", entry(&w.def));
    }

    #[test]
    fn rounds_default_to_three_and_gate_lines_come_in_any_order() {
        let text = "Workflow: W\n\n## Write\nBot: @plan\n-> Check\n\nWrite.\n\n\
                    ## Check\nBot: @review\nDifferent company from: write\nReviews:  WRITE \nVerdict: required\n\
                    Subtasks: automatic\npassed -> Done\nchanges_needed -> Write\n\nCheck.\n";
        let check = parse_text(text, bot_id_of, None).unwrap().def.steps.remove(1);
        assert_eq!(check.review, Some(ReviewLoop { maker: "s1".into(), max_rounds: 3, lessons: false, scaled: false }));
        assert_eq!(check.verdict, Some(VerdictRule { evidence: Evidence::None, covers_approved: false, proves: None }));
        assert_eq!(check.independent_of, ["s1"]);
        assert!(check.automatic_child_review);
        assert_eq!(check.instructions, "Check.");
    }

    #[test]
    fn a_step_name_with_parentheses_can_be_reviewed() {
        let text = "Workflow: W\n\n## Write (draft)\nBot: @plan\n-> Check\n\nWrite.\n\n\
                    ## Check\nBot: @review\nReviews: Write (draft)\npassed -> Done\nchanges_needed -> Write (draft)\n\n\
                    Check.\n";
        let check = parse_text(text, bot_id_of, None).unwrap().def.steps.remove(1);
        assert_eq!(check.review, Some(ReviewLoop { maker: "s1".into(), max_rounds: 3, lessons: false, scaled: false }));
    }

    #[test]
    fn gate_lines_after_a_blank_line_are_instructions() {
        let text = "Workflow: W\n\n## Write\nBot: @plan\n\nVerdict: required\nReviews: Write\n";
        let write = parse_text(text, bot_id_of, None).unwrap().def.steps.remove(0);
        assert_eq!((write.verdict, write.review), (None, None));
        assert_eq!(write.instructions, "Verdict: required\nReviews: Write");
    }

    #[test]
    fn a_list_entry_marks_approval_steps() {
        let w = gated();
        let entry = list_entry(&w.name, &w.when_to_use, &w.def, handle_of);
        assert!(
            entry
                .ends_with("\n  Approve spec (approval by the user): approved -> Implement; changes_requested -> Plan"),
            "{entry}"
        );
    }

    #[test]
    fn gate_parse_errors_say_what_to_fix() {
        let err = |step: &str| {
            let text =
                format!("Workflow: W\n\n## Write\nBot: @plan\n-> Review\n\nWrite.\n\n## Review\n{step}\n\nReview.\n");
            parse_text(&text, bot_id_of, None).unwrap_err()
        };
        assert_eq!(
            err("Verdict: required"),
            "Step \"Review\" needs a \"Bot: @handle\", \"Role: writer|reviewer|qa\" or \"Approval: user\" line right \
             after its heading."
        );
        assert_eq!(
            err("Approval: someone\napproved -> Write\nchanges_requested -> Write"),
            "Step \"Review\" needs a \"Bot: @handle\", \"Role: writer|reviewer|qa\" or \"Approval: user\" line right \
             after its heading."
        );
        let bot = |lines: &str| err(&format!("Bot: @review\n{lines}"));
        assert_eq!(bot("Reviews: Ghost (3 rounds)"), "Step \"Review\": \"Ghost\" is not a step of this workflow.");
        assert_eq!(bot("Reviews: Ghost"), "Step \"Review\": \"Ghost\" is not a step of this workflow.");
        assert_eq!(bot("Different company from: Ghost"), "Step \"Review\": \"Ghost\" is not a step of this workflow.");
        for rounds in ["(three rounds)", "(3)", "(-1 rounds)", "(rounds)"] {
            assert_eq!(
                bot(&format!("Reviews: Write {rounds}")),
                "Step \"Review\": write \"Reviews: <step name> (N rounds)\", for example \"Reviews: Write (3 rounds)\".",
                "{rounds}"
            );
        }
        assert_eq!(
            bot("Verdict: always"),
            "Step \"Review\": write \"Verdict: required\", \"Verdict: with evidence\" or \"Verdict: with evidence for every \
             approved requirement\"."
        );
        assert_eq!(bot("Verdict: required\nVerdict: required"), "Step \"Review\" has two \"Verdict:\" lines.");
        assert_eq!(bot("Reviews: Write\nReviews: Write"), "Step \"Review\" has two \"Reviews:\" lines.");
        for line in ["Verdict: required", "Reviews: Write", "Different company from: Write"] {
            let key = line.split(':').next().unwrap();
            assert_eq!(
                bot(&format!("passed -> Done\n{line}\nchanges_needed -> Write")),
                format!("Step \"Review\": put its \"{key}:\" line before its arrows."),
            );
        }
        assert_eq!(
            err("Approval: user\nVerdict: required\napproved -> Write\nchanges_requested -> Write"),
            "Step \"Review\" is approved by the user, so it takes no Verdict, Reviews or Different company from line."
        );
    }

    #[test]
    fn the_first_listed_step_is_the_start() {
        let text = "Workflow: W\n\n## B\nBot: plan\n-> done\n\nb\n\n## A\nBot: @review\n-> B\n\na\n";
        let w = parse_text(text, bot_id_of, None).unwrap();
        assert_eq!(w.def.start.as_deref(), Some("s1"));
        assert_eq!(w.def.steps[0].name, "B");
        assert_eq!(w.def.steps[0].arrows[0].to, DONE);
        assert_eq!(w.def.steps[1].arrows[0].to, "s1");
        let mut t = ticket();
        t.def.start = Some("review".into());
        assert_eq!(write(&t).lines().nth(3), Some("## Review"));
    }
}
