use std::ops::Range;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy)]
pub struct MasterBot {
    pub display_name: &'static str,
    pub handle: &'static str,
    pub color: &'static str,
    pub role_line: &'static str,
    pub skill_slug: &'static str,
    pub skill_description: &'static str,
}

pub const MASTER: MasterBot = MasterBot {
    display_name: "Master",
    handle: "master",
    color: "#4f46e5",
    role_line: "Coordinates your bots, checks their results, and helps create bots, skills and workflows.",
    skill_slug: "sonata-master",
    skill_description: "Coordinate work, discover available bots, propose helpers, and report verified results.",
};
const MASTER_PLAYBOOK: &str = include_str!("../bundled/master/playbook.md");
pub const NEW_ASK: &str = "ask with `sbot ask` and end the turn";

pub fn master_skill_body() -> String {
    format!("{MASTER_PLAYBOOK}\n\n{}", include_str!("../bundled/master/orchestration.md"))
}

/// The `playbook_hash` of today's `master_skill_body()`. When the body changes, move this into `EARLIER_PLAYBOOKS`
/// and set the new one, so the change reaches every playbook the user has not edited.
pub const MASTER_PLAYBOOK_HASH: &str = "f137233be2b2813aa29bd9b72443c24d713933bfcec785d97c925ba958fa51db";

/// The `playbook_hash` of every body `master_skill_body()` built before, oldest first, marked with the commit that made
/// it and the releases that shipped it. A stored playbook that matches one was never edited, so startup brings it up
/// to date. Built from git history by scripts/earlier_playbooks.py, which rebuilds each commit's body from that
/// commit's `master_skill_body()`: the playbook alone until ee9ab67 added orchestration.md.
pub const EARLIER_PLAYBOOKS: &[&str] = &[
    "be156ea27c5053f5834e9742951d8d725f1d2521ee6b504e96f6fea0355c2f0a", // 6810988, shipped in 1.0.1 to 1.0.5
    "0542b6ca2173bb9bd6d2b1897f4ae496b57bf9561dd26cb959f3278ad396577e", // 0b56e87, 1.0.6
    "4d7b19d84d7b5800e3bdf56c832f6536ae04f5d4a9d701fe583aa3f74e742554", // ee9ab67, 1.0.7
    "a9485ca9c4b6b0a4b0ad8748810234394aa716877ee81d759237feb48da335d6", // b13f8f5, 1.0.15 and 1.0.17
    "36f2a7a55ac76f59aa89914ead8dc2fc3d8cf89bc05d2cbc691ab55250d1ed7a", // a7867f1
    "46826be0799cdf9c4c501c596668724fcd78e3b9b76930a98ec87db53ad5a082", // a48462a
    "c2eacb9c214409c3f5eab0c7a0a3b93d75630f9233b74077d8804d49910a6cf0", // 81c2c04
    "0f9931376a2f2fae3513fe707d98c26754db5db9c8af2967eb4248fed2658696", // 58d5e5c
    "31b00ca0f110838189ae6fdd7a74a6334a11285d3ef9105efe958d373a6fda38", // 6f2a362
    "de49e80927d2e4e41076a8492ee854b6154b4e5112084d9bf730fcae9d800295", // 9a6003f
    "0dadd624d9d5fb524f7125bca3bd517222a3472ee06af345edc711af92754b99", // c0a1ced
    "3d13d4ad055e1ef693f560e9711854fb92769e9bfbb26c19278c1359868cea01", // 7b61ae1, 2.0.0 and 2.0.1
    "062dd8eb55ef1e5b56ad710e58dd20313386ff7f5e4f73afc38b082bb1b0e0e8", // 0c0cb81, 2.0.2
    "93a4819d90055f6db1115c57f04026c4e44a2f05be04e93176298e69fed3e654", // ff8598b, 2.0.3
    "c7cd76249209c7631febfafdc59fc4a49b825a78d57533de2d09a0850328e444", // 7006862
    "e9e07b0ee90e227e0dc4ff2e39c1d0834fb148abe7fde34d9bd73c3b8d274a95", // 1fd5edc
    "2d04bc447e79b3f578d7712804c6e08e22b92caaadbf8da9b273472ffbda4a25", // Before user-controlled delivery parts
    "2790249a48d714c8d356d4636825d0a9dae21468b5867ec5a41448b5c026f3cb", // de25fbf
    "19acc4e5fd27787db501ea932686a975d6acb6019d85c6dac81ff8d9900e46f0", // 2.0.5
];

/// What a playbook is known by: the SHA-256, in hex, of its body without trailing whitespace, which a stored skill
/// does not keep exactly.
pub fn playbook_hash(body: &str) -> String {
    format!("{:x}", Sha256::digest(body.trim_end().as_bytes()))
}

pub fn master_instructions(project: Option<&Path>) -> String {
    format!(
        "{role}\n\nYou are the orchestrator of the Sonata bots. Read your playbook \
         `.claude/skills/{slug}/SKILL.md` (also available in `.agents/skills/{slug}/SKILL.md`) \
         and follow it for every message. Discover the bots and skills that actually exist.\n\n\
         {project}\n\nThis pane has no AskUserQuestion tool: when you need the user's answer or approval, \
         {ask}; the answer arrives as your next message.",
        role = MASTER.role_line,
        slug = MASTER.skill_slug,
        project = checkout_paragraph(project),
        ask = NEW_ASK,
    )
}

pub fn checkout_paragraph(project: Option<&Path>) -> String {
    legacy_checkout_paragraph(project).replace(
        "Work in this folder when the request concerns this project.",
        "Use this folder by default. When task instructions name a dedicated worktree, use that path instead and keep the original checkout unchanged.",
    )
}

fn legacy_checkout_paragraph(project: Option<&Path>) -> String {
    match project {
        Some(path) => format!(
            "The project folder is at `{}`. Work in this folder when the request concerns this project. \
             Check its instructions and available tools before working. Keep durable notes in MEMORY.md; \
             the skill copies in your bot folder are regenerated when a session starts.",
            path.display()
        ),
        None => "The project folder is not set. When a request needs files or a repository, ask the user for \
                 the absolute path and record it in MEMORY.md. Other requests do not need a project folder."
            .to_string(),
    }
}

pub fn find_checkout_paragraph(instructions: &str) -> Option<(Range<usize>, Option<PathBuf>)> {
    let unset = checkout_paragraph(None);
    if let Some(start) = instructions.find(&unset) {
        return Some((start..start + unset.len(), None));
    }
    for template in [checkout_paragraph(Some(Path::new("\0"))), legacy_checkout_paragraph(Some(Path::new("\0")))] {
        let (head, tail) = template.split_once('\0')?;
        let Some(start) = instructions.find(head) else { continue };
        let path_start = start + head.len();
        let Some(end) = instructions[path_start..].find(tail) else { continue };
        let path_end = path_start + end;
        let path = &instructions[path_start..path_end];
        if path.is_empty() || path.contains('\n') {
            continue;
        }
        return Some((start..path_end + tail.len(), Some(PathBuf::from(path))));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_paragraph_round_trips_and_preserves_user_edits() {
        for path in [None, Some(Path::new("/Users/example/My Project"))] {
            let paragraph = checkout_paragraph(path);
            let text = format!("Custom instructions.\n\n{paragraph}\n\nOther notes.");
            let (range, found) = find_checkout_paragraph(&text).unwrap();
            assert_eq!(&text[range], paragraph);
            assert_eq!(found.as_deref(), path);
            assert!(find_checkout_paragraph(&text.replace("project folder", "custom workspace")).is_none());
        }
    }

    #[test]
    fn old_checkout_instructions_are_still_recognized_for_export_and_replacement() {
        let old = legacy_checkout_paragraph(Some(Path::new("/original/project")));
        let text = format!("Role.\n\n{old}\n\nCustom notes.");
        let (range, path) = find_checkout_paragraph(&text).unwrap();
        assert_eq!(path.as_deref(), Some(Path::new("/original/project")));
        let mut updated = text.clone();
        updated.replace_range(range, &checkout_paragraph(Some(Path::new("/new/project"))));
        assert!(!updated.contains("/original/project"));
        assert!(updated.contains("dedicated worktree") && updated.ends_with("Custom notes."));
    }

    #[test]
    fn master_has_a_standalone_playbook_and_valid_identity() {
        assert!(crate::skills::is_valid_slug(MASTER.skill_slug));
        assert_eq!(crate::handle::derive_handle(MASTER.display_name, &[]), MASTER.handle);
        let body = master_skill_body();
        for command in [
            "sbot bots",
            "sbot skills",
            "sbot ask",
            "sbot send",
            "sbot result",
            "sbot bot create",
            "sbot task create",
            "sbot tasks",
            "sbot task edit",
            "sbot task delete",
            "sbot sessions",
            "sbot session show",
            "sbot session archive",
            "sbot skill update",
            "sbot bot edit",
            "sbot workflow run",
        ] {
            assert!(body.contains(command), "missing command: {command}");
        }
        assert!(body.contains("after the user approves"));
    }

    #[test]
    fn the_playbook_hash_is_todays_body() {
        assert_eq!(
            playbook_hash(&master_skill_body()),
            MASTER_PLAYBOOK_HASH,
            "Master's playbook changed: move MASTER_PLAYBOOK_HASH into EARLIER_PLAYBOOKS and set it to the new hash, \
             so playbooks the user has not edited get the change"
        );
        assert!(!EARLIER_PLAYBOOKS.contains(&MASTER_PLAYBOOK_HASH));
    }
}
