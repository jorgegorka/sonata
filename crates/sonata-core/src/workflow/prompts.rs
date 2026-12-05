use bridge_proto::receipt::Verdict;

use super::gates::{verdict_word, VERDICTS};
use crate::model::Evidence;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen<'a> {
    pub step: &'a str,
    pub handle: &'a str,
    pub visit: u32,
    pub outcome: Option<&'a str>,
    pub body: &'a str,
}

const ON_YOUR_OWN: &str =
    "Work on your own. Ask the user with `sbot ask` only what you cannot settle yourself; they answer in this chat.";

/// How a step is finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finish {
    /// With an outcome when the step has several arrows, else with a plain result.
    Outcomes(Vec<String>),
    /// With a verdict. `arrows` names the step each verdict leads to, None for Done; a verdict
    /// left out stops the run for the user. A review step is in `round`.
    Verdict { arrows: Vec<(Verdict, Option<String>)>, evidence: Evidence, round: Option<Round> },
}

/// A review step's round, of the `max` it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Round {
    pub round: u32,
    pub max: u32,
}

impl From<&[String]> for Finish {
    fn from(outcomes: &[String]) -> Self {
        Finish::Outcomes(outcomes.to_vec())
    }
}

impl From<&Vec<String>> for Finish {
    fn from(outcomes: &Vec<String>) -> Self {
        Finish::Outcomes(outcomes.clone())
    }
}

impl<const N: usize> From<&[String; N]> for Finish {
    fn from(outcomes: &[String; N]) -> Self {
        Finish::Outcomes(outcomes.to_vec())
    }
}

pub fn finish_line(finish: impl Into<Finish>) -> String {
    let outcomes = match finish.into() {
        Finish::Outcomes(outcomes) => outcomes,
        Finish::Verdict { arrows, evidence, round } => return verdict_line(&arrows, evidence, round),
    };
    if outcomes.is_empty() {
        return "When the step is done, send its result with `sbot result`.".to_string();
    }
    let list = outcomes.iter().map(|o| format!("\"{o}\"")).collect::<Vec<_>>().join(", ");
    format!(
        "When the step is done, send its result with `sbot result --outcome \"<outcome>\"`, where <outcome> is one \
         of: {list}. The next step depends on it."
    )
}

fn verdict_line(arrows: &[(Verdict, Option<String>)], evidence: Evidence, round: Option<Round>) -> String {
    let mut effects: Vec<String> = arrows.iter().map(|(verdict, to)| effect(*verdict, to.as_deref(), round)).collect();
    let stops: Vec<&str> =
        VERDICTS.iter().filter(|v| !arrows.iter().any(|(a, _)| a == *v)).map(|v| verdict_word(*v)).collect();
    if !stops.is_empty() {
        effects.push(format!("{} stops the run for the user", or_list(&stops)));
    }
    let effects = format!("The verdict decides what happens next: {}.", effects.join("; "));
    match evidence {
        Evidence::None => format!(
            "When the step is done, send its result with `sbot result --verdict <verdict>`, where <verdict> is one of: \
             passed, changes_needed, blocked, failed. {effects}"
        ),
        Evidence::Receipt => {
            let alone =
                if stops.is_empty() { "" } else { " A verdict that stops the run may come with `--verdict` alone." };
            format!(
                "When the step is done, send its result with its evidence receipt: `sbot result --receipt <file> --file \
                 <evidence>`; the receipt's verdict is the step's verdict. {effects}{alone}"
            )
        }
    }
}

fn effect(verdict: Verdict, to: Option<&str>, round: Option<Round>) -> String {
    let word = verdict_word(verdict);
    match (verdict, to, round) {
        (_, None, _) => format!("{word} finishes the workflow"),
        (Verdict::Passed, Some(to), _) => format!("{word} moves on to {to}"),
        (Verdict::ChangesNeeded, Some(_), Some(Round { round, max })) if round >= max => {
            format!("{word} stops the run for the user in this last round ({round} of {max})")
        }
        (Verdict::ChangesNeeded, Some(to), Some(Round { round, max })) => {
            format!("{word} sends the work back to {to} (round {round} of {max})")
        }
        (Verdict::ChangesNeeded, Some(to), None) => format!("{word} sends the work back to {to}"),
        (_, Some(to), _) => format!("{word} goes to {to}"),
    }
}

fn or_list(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [only] => only.to_string(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

pub fn reminder_body(step: &str, finish: impl Into<Finish>) -> String {
    format!("Step \"{step}\" is still open: your turn ended without its result. {}", finish_line(finish))
}

pub fn open_step_line(workflow: &str, step: &str, finish: impl Into<Finish>) -> String {
    format!("You are still working on step \"{step}\" of the workflow \"{workflow}\". {}", finish_line(finish))
}

pub fn visit_body(request: Option<&str>, results: &[Seen], instructions: &str, finish: impl Into<Finish>) -> String {
    let finish = finish.into();
    let mut sections: Vec<String> = Vec::new();
    if let Some(request) = request.map(str::trim).filter(|r| !r.is_empty()) {
        sections.push(format!("Request:\n{request}"));
    }
    if !results.is_empty() {
        sections.push(format!("Results so far:\n{}", entries(results)));
    }
    let round = match &finish {
        Finish::Verdict { round: Some(Round { round, max }), .. } => format!("This is review round {round} of {max}."),
        _ => String::new(),
    };
    let step: Vec<&str> = [instructions.trim(), &round].into_iter().filter(|line| !line.is_empty()).collect();
    if !step.is_empty() {
        sections.push(format!("Your step:\n{}", step.join("\n")));
    }
    sections.push(format!("{ON_YOUR_OWN}\n{}", finish_line(finish)));
    sections.join("\n\n")
}

pub fn finished_body(path: &[Seen], latest: &[Seen]) -> String {
    let path: Vec<String> = path.iter().map(|v| format!("- {}", label(v))).collect();
    format!("Path:\n{}\n\nLatest results:\n{}", path.join("\n"), entries(latest))
}

pub fn latest_results<'a>(path: &[Seen<'a>]) -> Vec<Seen<'a>> {
    let last = |i: usize, v: &Seen| !path[i + 1..].iter().any(|later| later.step == v.step);
    path.iter().enumerate().filter(|(i, v)| last(*i, v)).map(|(_, v)| *v).collect()
}

fn label(r: &Seen) -> String {
    let outcome = r.outcome.map(|o| format!(", outcome \"{o}\"")).unwrap_or_default();
    format!("Step \"{}\" (@{}), visit {}{outcome}", r.step, r.handle, r.visit)
}

fn entries(results: &[Seen]) -> String {
    results.iter().map(|r| format!("--- {}:\n{}", label(r), r.body)).collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcomes() -> Vec<String> {
        vec!["approved".into(), "changes requested".into()]
    }

    #[test]
    fn the_finish_line_names_the_outcomes_when_there_are_some() {
        assert_eq!(finish_line(&[]), "When the step is done, send its result with `sbot result`.");
        assert_eq!(
            finish_line(&outcomes()),
            "When the step is done, send its result with `sbot result --outcome \"<outcome>\"`, where <outcome> is \
             one of: \"approved\", \"changes requested\". The next step depends on it."
        );
    }

    #[test]
    fn a_reminder_names_the_step_and_how_to_finish() {
        assert_eq!(
            reminder_body("Review", &outcomes()),
            format!("Step \"Review\" is still open: your turn ended without its result. {}", finish_line(&outcomes()))
        );
        assert_eq!(
            reminder_body("Plan", &[]),
            "Step \"Plan\" is still open: your turn ended without its result. When the step is done, send its \
             result with `sbot result`."
        );
    }

    #[test]
    fn the_open_step_line_names_the_step_the_workflow_and_how_to_finish() {
        assert_eq!(
            open_step_line("Ticket to merge request", "Review", &outcomes()),
            format!(
                "You are still working on step \"Review\" of the workflow \"Ticket to merge request\". {}",
                finish_line(&outcomes())
            )
        );
        assert_eq!(
            open_step_line("Flow", "Step 1", &[]),
            "You are still working on step \"Step 1\" of the workflow \"Flow\". When the step is done, send its \
             result with `sbot result`."
        );
    }

    #[test]
    fn a_first_visit_has_the_request_the_results_and_the_step() {
        let results = [
            Seen { step: "Plan", handle: "plan", visit: 1, outcome: None, body: "The plan." },
            Seen { step: "Review", handle: "review", visit: 2, outcome: Some("changes requested"), body: "Fix x." },
        ];
        assert_eq!(
            visit_body(Some("TASK-1 build the export"), &results, "Implement it.", &outcomes()),
            format!(
                "Request:\nTASK-1 build the export\n\n\
                 Results so far:\n\
                 --- Step \"Plan\" (@plan), visit 1:\nThe plan.\n\n\
                 --- Step \"Review\" (@review), visit 2, outcome \"changes requested\":\nFix x.\n\n\
                 Your step:\nImplement it.\n\n\
                 Work on your own. Ask the user with `sbot ask` only what you cannot settle yourself; they answer in \
                 this chat.\n{}",
                finish_line(&outcomes())
            )
        );
    }

    #[test]
    fn the_finished_message_lists_the_path_then_each_steps_latest_result() {
        let path = [
            Seen { step: "Plan", handle: "plan", visit: 1, outcome: Some("check"), body: "A first plan." },
            Seen { step: "Check", handle: "review", visit: 1, outcome: None, body: "Fine." },
            Seen { step: "Plan", handle: "plan", visit: 2, outcome: Some("done"), body: "The plan." },
        ];
        let latest = latest_results(&path);
        assert_eq!(latest, vec![path[1], path[2]], "in the order the steps were last visited");
        assert_eq!(
            finished_body(&path, &latest),
            "Path:\n\
             - Step \"Plan\" (@plan), visit 1, outcome \"check\"\n\
             - Step \"Check\" (@review), visit 1\n\
             - Step \"Plan\" (@plan), visit 2, outcome \"done\"\n\n\
             Latest results:\n\
             --- Step \"Check\" (@review), visit 1:\nFine.\n\n\
             --- Step \"Plan\" (@plan), visit 2, outcome \"done\":\nThe plan."
        );
        let one = [Seen { step: "Step 1", handle: "solo", visit: 1, outcome: None, body: "Done." }];
        assert_eq!(
            finished_body(&one, &latest_results(&one)),
            "Path:\n- Step \"Step 1\" (@solo), visit 1\n\nLatest results:\n--- Step \"Step 1\" (@solo), visit 1:\nDone."
        );
    }

    fn review(evidence: Evidence) -> Finish {
        let arrows =
            vec![(Verdict::Passed, Some("Approve spec".into())), (Verdict::ChangesNeeded, Some("Write spec".into()))];
        Finish::Verdict { arrows, evidence, round: None }
    }

    const REVIEW_EFFECTS: &str = "The verdict decides what happens next: passed moves on to Approve spec; \
                                  changes_needed sends the work back to Write spec; blocked or failed stops the run \
                                  for the user.";

    #[test]
    fn a_verdict_step_learns_what_each_verdict_does_and_how_to_send_it() {
        assert_eq!(
            finish_line(review(Evidence::None)),
            format!(
                "When the step is done, send its result with `sbot result --verdict <verdict>`, where <verdict> is \
                 one of: passed, changes_needed, blocked, failed. {REVIEW_EFFECTS}"
            )
        );
        let last = Finish::Verdict {
            arrows: vec![(Verdict::Passed, None), (Verdict::Blocked, Some("Plan".into()))],
            evidence: Evidence::None,
            round: None,
        };
        let line = finish_line(last);
        assert!(
            line.ends_with(
                "passed finishes the workflow; blocked goes to Plan; changes_needed or failed stops the run for the user."
            ),
            "{line}"
        );
        let all = Finish::Verdict {
            arrows: vec![
                (Verdict::Passed, None),
                (Verdict::ChangesNeeded, Some("Write".into())),
                (Verdict::Blocked, Some("Ask".into())),
                (Verdict::Failed, None),
            ],
            evidence: Evidence::None,
            round: None,
        };
        assert!(
            finish_line(all).ends_with(
                "passed finishes the workflow; changes_needed sends the work back to Write; blocked goes to Ask; \
                 failed finishes the workflow."
            ),
            "nothing stops the run"
        );
    }

    #[test]
    fn an_evidence_step_learns_to_send_its_receipt() {
        assert_eq!(
            finish_line(review(Evidence::Receipt)),
            format!(
                "When the step is done, send its result with its evidence receipt: `sbot result --receipt <file> \
                 --file <evidence>`; the receipt's verdict is the step's verdict. {REVIEW_EFFECTS} A verdict that \
                 stops the run may come with `--verdict` alone."
            )
        );
    }

    #[test]
    fn reminders_open_steps_and_visits_say_how_to_send_the_verdict() {
        let line = finish_line(review(Evidence::None));
        assert_eq!(
            reminder_body("Review", review(Evidence::None)),
            format!("Step \"Review\" is still open: your turn ended without its result. {line}")
        );
        assert_eq!(
            open_step_line("Spec", "Review", review(Evidence::None)),
            format!("You are still working on step \"Review\" of the workflow \"Spec\". {line}")
        );
        assert!(visit_body(None, &[], "Review it.", review(Evidence::None)).ends_with(&line));
    }

    fn reviewing(round: u32, max: u32) -> Finish {
        match review(Evidence::None) {
            Finish::Verdict { arrows, evidence, .. } => {
                Finish::Verdict { arrows, evidence, round: Some(Round { round, max }) }
            }
            Finish::Outcomes(_) => unreachable!(),
        }
    }

    #[test]
    fn a_review_round_says_where_changes_needed_sends_the_work_until_the_last_round() {
        let line = finish_line(reviewing(2, 3));
        assert!(
            line.ends_with(
                "The verdict decides what happens next: passed moves on to Approve spec; changes_needed sends the \
                 work back to Write spec (round 2 of 3); blocked or failed stops the run for the user."
            ),
            "{line}"
        );
        let last = finish_line(reviewing(3, 3));
        assert!(
            last.ends_with(
                "passed moves on to Approve spec; changes_needed stops the run for the user in this last round (3 \
                 of 3); blocked or failed stops the run for the user."
            ),
            "{last}"
        );
    }

    #[test]
    fn a_review_steps_visit_says_which_round_it_is() {
        let body = visit_body(None, &[], "Review the spec.", reviewing(2, 3));
        assert!(body.starts_with("Your step:\nReview the spec.\nThis is review round 2 of 3.\n\n"), "{body}");
        assert!(body.ends_with(&finish_line(reviewing(2, 3))), "{body}");
        assert!(!visit_body(None, &[], "Review it.", review(Evidence::None)).contains("round"));
    }

    #[test]
    fn a_section_with_nothing_in_it_is_left_out() {
        assert_eq!(
            visit_body(None, &[], "Do step 1.", &[]),
            "Your step:\nDo step 1.\n\n\
             Work on your own. Ask the user with `sbot ask` only what you cannot settle yourself; they answer in this \
             chat.\nWhen the step is done, send its result with `sbot result`."
        );
        assert_eq!(visit_body(Some("  \n"), &[], "Do step 1.", &[]), visit_body(None, &[], "Do step 1.", &[]));
    }
}
