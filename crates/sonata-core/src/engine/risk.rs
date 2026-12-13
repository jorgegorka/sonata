//! A small allowlist. Ambiguous changes always receive independent review.
use super::*;
use bridge_proto::receipt::{Candidate, Quality, RiskCategory, Surface};

fn sensitive(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "auth",
        "permission",
        "security",
        "password",
        "secret",
        "token",
        "session",
        "cookie",
        "access",
        "policy",
        "role",
        "privilege",
        "admin",
        "migration",
        "database",
        "schema",
        "storage",
        "background",
        "worker",
        "concurr",
        "shared",
        "integration",
        "api",
        "webhook",
        "endpoint",
        "contract",
        "persist",
        "oauth",
        "credential",
        "login",
        "acl",
        "grant",
        "denied",
        "rights",
        "csrf",
        "cors",
        "private",
        "public key",
        "sudo",
    ]
    .iter()
    .any(|w| lower.contains(w))
}

fn safe_lines(category: RiskCategory, path: &str, diff: &str, browser: bool) -> bool {
    if sensitive(path)
        || sensitive(diff)
        || diff.len() > 16000
        || diff.contains("Binary files")
        || diff.contains("GIT binary patch")
        || !diff.contains("\n@@ ")
    {
        return false;
    }
    let lines = diff
        .lines()
        .skip_while(|l| !l.starts_with("@@ "))
        .filter(|l| l.starts_with(['+', '-']))
        .map(|l| l[1..].trim())
        .collect::<Vec<_>>();
    if lines.is_empty() || lines.len() > 100 {
        return false;
    }
    if category != RiskCategory::Documentation {
        let changes = diff.lines().skip_while(|l| !l.starts_with("@@ ")).collect::<Vec<_>>();
        let [_, removed, added] = changes.as_slice() else { return false };
        if !removed.starts_with('-')
            || !added.starts_with('+')
            || removed.trim_end().ends_with(',') != added.trim_end().ends_with(',')
        {
            return false;
        }
    }
    let ext = path.rsplit('.').next().unwrap_or("");
    match category {
        RiskCategory::Documentation => {
            matches!(ext, "md" | "txt")
                && (path.starts_with("docs/") || matches!(path, "README.md" | "CHANGELOG.md"))
                && !path.contains("/.")
                && lines.iter().all(|l| !l.contains(['<', '>', '{', '}']))
        }
        RiskCategory::Wording if path.starts_with("locales/") || path.contains("/locales/") => {
            if ext != "json" || lines.len() != 2 {
                return false;
            }
            let key = |s: &str| -> Option<String> {
                let row: Value = serde_json::from_str(&format!("{{{}}}", s.trim_end_matches(','))).ok()?;
                let obj = row.as_object()?;
                let (key, value) = obj.iter().next()?;
                let value = value.as_str()?;
                (obj.len() == 1
                    && !value.is_empty()
                    && value.chars().all(|c| c.is_alphabetic() || " .,!?-".contains(c)))
                .then(|| key.clone())
            };
            key(lines[0]).is_some_and(|k| key(lines[1]) == Some(k))
        }
        RiskCategory::Presentation if browser && ext == "css" && lines.len() == 2 => {
            let property = |s: &str| -> Option<String> {
                let (name, value) = s.strip_suffix(';')?.split_once(':')?;
                let value = value.trim();
                let color = value.strip_prefix('#')?;
                (matches!(name, "color" | "background-color" | "border-color")
                    && matches!(color.len(), 3 | 6)
                    && color.bytes().all(|c| c.is_ascii_hexdigit()))
                .then(|| name.into())
            };
            property(lines[0]).is_some_and(|k| property(lines[1]) == Some(k))
        }
        _ => false,
    }
}

impl Engine {
    pub(super) fn low_risk(&self, c: &Candidate, q: &Quality, request: &str) -> bool {
        let Some(risk) = &q.risk else { return false };
        if sensitive(request) || risk.category == RiskCategory::Mandatory || c.dirty || c.head_sha == c.base_sha {
            return false;
        }
        let dir = Path::new(&c.worktree);
        let Ok(raw) = self.git(
            dir,
            &["diff", "--raw", "-z", "--no-renames", "--no-ext-diff", "--no-textconv", &c.base_sha, &c.head_sha, "--"],
        ) else {
            return false;
        };
        let fields = raw.split_terminator('\0').collect::<Vec<_>>();
        let [meta, path] = fields.as_slice() else { return false };
        if !(meta.starts_with(":100644 100644 ") && meta.ends_with(" M")
            || risk.category == RiskCategory::Documentation
                && meta.starts_with(":000000 100644 ")
                && meta.ends_with(" A"))
        {
            return false;
        }
        let Ok(diff) = self.git(
            dir,
            &[
                "diff",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--unified=0",
                &c.base_sha,
                &c.head_sha,
                "--",
            ],
        ) else {
            return false;
        };
        safe_lines(risk.category, path, &diff, q.scenarios.iter().any(|s| s.surface == Surface::Browser))
    }
}

#[test]
fn only_single_wording_replacements_qualify() {
    let wording = |change: &str| {
        safe_lines(RiskCategory::Wording, "locales/en.json", &format!("header\n@@ -1 +1 @@\n{change}"), false)
    };
    assert!(wording("-\"label\": \"Note\"\n+\"label\": \"Notes\""));
    assert!(!wording("-\"label\": \"Note\"\n@@ -3 +3 @@\n+\"label\": \"Notes\""));
    assert!(!wording("+\"label\": \"Note\"\n+\"label\": \"Notes\""));
    assert!(!wording("-\"role\": \"Member\"\n+\"role\": \"Guest\""));
}
