//! The requirement IDs of a spec, for the steps that must check every requirement the user approved.

/// Requirement IDs from a spec's `## Acceptance Criteria` section. Bullets that look like
/// requirements but are not written as `- **R1:** ...` are refused rather than skipped, so
/// coverage can never silently pass against a subset. A spec without the section has none.
pub fn requirement_ids(text: &str) -> Result<Vec<String>, String> {
    let mut lines = text.lines().skip_while(|line| line.trim_end() != "## Acceptance Criteria");
    if lines.next().is_none() {
        if text.lines().any(acceptance_heading) {
            return Err("Use the exact heading `## Acceptance Criteria`.".into());
        }
        return Ok(vec![]);
    }
    let mut ids = Vec::new();
    for line in lines.take_while(|line| !line.starts_with("## ")) {
        match canonical_requirement(line) {
            Some(id) if ids.contains(&id) => return Err(format!("Duplicate requirement ID {id}.")),
            Some(id) => ids.push(id),
            None if requirement_like(line) => {
                return Err(format!("Write each requirement as `- **R1:** ...`; found `{}`.", line.trim()))
            }
            None => {}
        }
    }
    Ok(ids)
}

fn acceptance_heading(line: &str) -> bool {
    line.strip_prefix("##")
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .is_some_and(|rest| rest.trim().eq_ignore_ascii_case("acceptance criteria"))
}

/// `- **R1:**`: a dash bullet without indentation, a bold ID and the colon inside the bold.
fn canonical_requirement(line: &str) -> Option<String> {
    let rest = line.strip_prefix("- **")?;
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    let (id, after) = rest.split_at(end);
    let mut chars = id.chars();
    (chars.next() == Some('R') && chars.next().is_some_and(|c| c.is_ascii_digit()) && after.starts_with(":**"))
        .then(|| id.to_string())
}

/// Any list item (`-`, `*`, `+` or numbered) whose text starts with an optionally bold R-number.
fn requirement_like(line: &str) -> bool {
    let item = line.trim_start();
    let rest = match item.strip_prefix(['-', '*', '+']) {
        Some(rest) => rest,
        None => {
            let digits = item.find(|c: char| !c.is_ascii_digit()).unwrap_or(item.len());
            match item[digits..].strip_prefix(['.', ')']) {
                Some(rest) if digits > 0 => rest,
                _ => return false,
            }
        }
    };
    if !rest.starts_with(char::is_whitespace) {
        return false;
    }
    let rest = rest.trim_start();
    let mut chars = rest.strip_prefix("**").unwrap_or(rest).trim_start().chars();
    matches!(chars.next(), Some('R' | 'r')) && chars.next().is_some_and(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requirements_are_the_canonical_bullets_of_the_acceptance_criteria() {
        let spec = "# Notes\n\n- **R9:** not a criterion\n\n## Acceptance Criteria\n\n- **R1:** Notes save.\n\
                    Some prose.\n- **R2a:** Notes sync.\n\n## Out of scope\n\n- **R3:** Sharing.\n";
        assert_eq!(requirement_ids(spec), Ok(vec!["R1".to_string(), "R2a".to_string()]));
    }

    #[test]
    fn a_spec_without_the_section_has_none() {
        assert_eq!(requirement_ids("# Notes\n\n- **R1:** Notes save.\n"), Ok(vec![]));
        assert_eq!(requirement_ids(""), Ok(vec![]));
    }

    #[test]
    fn what_could_hide_a_requirement_is_refused() {
        assert_eq!(
            requirement_ids("## acceptance criteria\n- **R1:** Notes save.\n"),
            Err("Use the exact heading `## Acceptance Criteria`.".into())
        );
        assert_eq!(
            requirement_ids("## Acceptance Criteria\n- **R1:** Notes save.\n- R2: Notes sync.\n"),
            Err("Write each requirement as `- **R1:** ...`; found `- R2: Notes sync.`.".into())
        );
        assert_eq!(
            requirement_ids("## Acceptance Criteria\n- **R1:** Notes save.\n- **R1:** Again.\n"),
            Err("Duplicate requirement ID R1.".into())
        );
    }

    #[test]
    fn the_rules_shared_with_the_coordinator_hold() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../../../workflow-packs/development/tests/spec_requirements.json"))
                .unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let parsed = requirement_ids(case["spec"].as_str().unwrap());
            if case["error"] == serde_json::json!(true) {
                assert!(parsed.is_err(), "{name}: expected an error, got {parsed:?}");
            } else {
                let expected: Vec<String> = serde_json::from_value(case["requirements"].clone()).unwrap();
                assert_eq!(parsed, Ok(expected), "{name}");
            }
        }
    }
}
