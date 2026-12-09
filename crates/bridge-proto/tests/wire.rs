use bridge_proto::*;
use serde_json::json;

#[test]
fn orchestration_commands_preserve_revision_keys_and_stdin_bodies() {
    for command in [
        BridgeCommand::OrchestrationStart { key: "initial".into(), body: "{\"tasks\":[]}".into() },
        BridgeCommand::OrchestrationShow { id: "process".into() },
        BridgeCommand::OrchestrationUpdate {
            id: "process".into(),
            revision: 7,
            key: "review".into(),
            body: "{\"reviews\":[]}".into(),
        },
        BridgeCommand::OrchestrationFinish {
            receipt: None,
            id: "process".into(),
            revision: 8,
            body: "Full result\nwith evidence".into(),
            files: vec!["/tmp/report.md".into()],
        },
        BridgeCommand::OrchestrationCancel { id: "process".into(), task: Some("research".into()) },
    ] {
        let request = BridgeRequest { v: PROTOCOL_VERSION, pane_id: "p1".into(), cli_session_id: None, command };
        assert_eq!(serde_json::from_value::<BridgeRequest>(serde_json::to_value(&request).unwrap()).unwrap(), request);
    }
}

#[test]
fn onboarding_proposal_keeps_generation_and_json_body_separate() {
    let body = json!({"workflows": [{"name": "Research\nreport"}]}).to_string();
    let request = BridgeRequest {
        v: PROTOCOL_VERSION,
        pane_id: "w1:p2".into(),
        cli_session_id: None,
        command: BridgeCommand::OnboardingPropose { generation: "g1".into(), body: body.clone() },
    };
    let value = serde_json::to_value(&request).unwrap();
    assert_eq!(value["cmd"], "onboarding_propose");
    assert_eq!(value["body"], body);
    assert_eq!(serde_json::from_value::<BridgeRequest>(value).unwrap(), request);
}

#[test]
fn reply_request_matches_spec_json() {
    let req = BridgeRequest {
        v: PROTOCOL_VERSION,
        pane_id: "w1:p3".into(),
        cli_session_id: None,
        command: BridgeCommand::Reply { body: "hi".into(), files: vec![] },
    };
    let value = serde_json::to_value(&req).unwrap();
    assert_eq!(value, json!({"v":1,"pane_id":"w1:p3","cmd":"reply","body":"hi","files":[]}));
    let back: BridgeRequest = serde_json::from_value(value).unwrap();
    assert_eq!(back, req);
}

#[test]
fn send_request_parses_without_files() {
    let req: BridgeRequest =
        serde_json::from_str(r#"{"v":1,"pane_id":"w1:p3","cmd":"send","to":"@writer","body":"x"}"#).unwrap();
    assert_eq!(req.command, BridgeCommand::Send { to: "@writer".into(), body: "x".into(), files: vec![] });
}

#[test]
fn bots_request_parses() {
    let req: BridgeRequest = serde_json::from_str(r#"{"v":1,"pane_id":"w1:p3","cmd":"bots"}"#).unwrap();
    assert_eq!(req.command, BridgeCommand::Bots);
}

#[test]
fn sent_response_names_the_recipient_and_omits_empty_fields() {
    let s = serde_json::to_string(&BridgeResponse::sent("01J", "@writer")).unwrap();
    assert_eq!(s, r#"{"ok":true,"message_id":"01J","to":"@writer"}"#);
}

#[test]
fn a_response_without_to_still_parses() {
    let r: BridgeResponse = serde_json::from_str(r#"{"ok":true,"message_id":"01J"}"#).unwrap();
    assert_eq!((r.message_id.as_deref(), r.to), (Some("01J"), None));
}

#[test]
fn bots_response_round_trips() {
    let r = BridgeResponse::bots(vec![BotSummary {
        handle: "writer".into(),
        display_name: "Writer".into(),
        provider: "grok".into(),
        status: "idle".into(),
        role: "Writes drafts.".into(),
        waiting_for_user: false,
    }]);
    let back: BridgeResponse = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
    assert_eq!(back, r);
}

#[test]
fn error_response_matches_spec_json() {
    let r = BridgeResponse::error(ErrorCode::UnknownRecipient, "No bot named @writr.");
    assert_eq!(
        serde_json::to_value(&r).unwrap(),
        json!({"ok":false,"error":{"code":"unknown_recipient","message":"No bot named @writr."}})
    );
}

#[test]
fn a_request_carries_the_cli_session_id_only_when_it_has_one() {
    let req = BridgeRequest {
        v: 1,
        pane_id: "w1:p3".into(),
        cli_session_id: Some("01a1".into()),
        command: BridgeCommand::Bots,
    };
    assert_eq!(
        serde_json::to_value(&req).unwrap(),
        json!({"v":1,"pane_id":"w1:p3","cli_session_id":"01a1","cmd":"bots"})
    );
    let old: BridgeRequest = serde_json::from_str(r#"{"v":1,"pane_id":"w1:p3","cmd":"bots"}"#).unwrap();
    assert_eq!(old.cli_session_id, None);
}

#[test]
fn a_field_this_side_does_not_know_is_ignored() {
    let req: BridgeRequest =
        serde_json::from_str(r#"{"v":1,"pane_id":"w1:p3","cmd":"reply","body":"x","from_the_future":true}"#).unwrap();
    assert_eq!(req.command, BridgeCommand::Reply { body: "x".into(), files: vec![] });
}

#[test]
fn new_commands_round_trip_and_default_their_fields() {
    let ask: BridgeRequest = serde_json::from_str(r#"{"v":1,"pane_id":"p","cmd":"ask","body":"Which date?"}"#).unwrap();
    assert_eq!(ask.command, BridgeCommand::Ask { body: "Which date?".into(), files: vec![], options: vec![] });
    let create: BridgeRequest = serde_json::from_str(
        r##"{"v":1,"pane_id":"p","cmd":"bot_create","name":"SEO","color":"#111111","instructions":"SEO.\n"}"##,
    )
    .unwrap();
    assert_eq!(
        create.command,
        BridgeCommand::BotCreate {
            name: "SEO".into(),
            color: "#111111".into(),
            provider: "".into(),
            skills: vec![],
            instructions: "SEO.\n".into(),
            recreate: false,
            model: None,
            effort: None,
        }
    );
    for (cmd, json) in [
        (
            BridgeCommand::Result {
                receipt: None,
                body: "Done.".into(),
                files: vec![],
                outcome: None,
                verdict: None,
                decision: None,
                lesson: None,
            },
            r#""cmd":"result""#,
        ),
        (BridgeCommand::BotShow { handle: "@plan".into() }, r#""cmd":"bot_show""#),
        (BridgeCommand::Skills, r#""cmd":"skills""#),
        (BridgeCommand::SkillCopy { slug: "sonata-plan".into() }, r#""cmd":"skill_copy""#),
        (BridgeCommand::SkillAdd { folder: "/x".into(), recreate: false }, r#""cmd":"skill_add""#),
    ] {
        let req = BridgeRequest { v: 1, pane_id: "p".into(), cli_session_id: None, command: cmd };
        let text = serde_json::to_string(&req).unwrap();
        assert!(text.contains(json), "{text}");
        assert_eq!(serde_json::from_str::<BridgeRequest>(&text).unwrap(), req);
    }
}

#[test]
fn old_responses_still_parse_and_new_fields_are_omitted_when_empty() {
    let r: BridgeResponse = serde_json::from_str(r#"{"ok":true,"message_id":"m","to":"user"}"#).unwrap();
    assert_eq!((r.bot, r.skills, r.draft, r.created), (None, None, None, None));
    let text = serde_json::to_string(&BridgeResponse::created("seo", false)).unwrap();
    assert_eq!(text, r#"{"ok":true,"created":{"name":"seo","already":false}}"#);
    let summary = BotSummary {
        handle: "plan".into(),
        display_name: "Plan".into(),
        provider: "claude".into(),
        status: "idle".into(),
        role: "Plans.".into(),
        waiting_for_user: false,
    };
    assert!(!serde_json::to_string(&summary).unwrap().contains("waiting_for_user"));
}

#[test]
fn a_skills_response_names_the_drafts_folder_and_others_omit_it() {
    let skill = SkillSummary { slug: "seo".into(), name: "SEO".into(), description: "SEO.".into(), used_by: vec![] };
    let r = BridgeResponse::skills(vec![skill], "/bots/master/skill-drafts/session-1");
    assert_eq!(r.drafts_dir.as_deref(), Some("/bots/master/skill-drafts/session-1"));
    let text = serde_json::to_string(&r).unwrap();
    assert!(text.contains(r#""drafts_dir":"/bots/master/skill-drafts/session-1""#), "{text}");
    assert_eq!(serde_json::from_str::<BridgeResponse>(&text).unwrap(), r);
    let draft = serde_json::to_string(&BridgeResponse::draft("/d/seo", true)).unwrap();
    assert_eq!(draft, r#"{"ok":true,"draft":{"path":"/d/seo","resumed":true}}"#);
    let old: BridgeResponse = serde_json::from_str(r#"{"ok":true,"skills":[]}"#).unwrap();
    assert_eq!(old.drafts_dir, None);
}

#[test]
fn task_session_skill_update_and_bot_edit_commands_round_trip() {
    for (cmd, json) in [
        (BridgeCommand::Tasks, r#""cmd":"tasks""#),
        (
            BridgeCommand::TaskCreate {
                name: "Daily".into(),
                bot: "@plan".into(),
                every: 1,
                at: Some("09:00".into()),
                from: None,
                prompt: "Go.\n".into(),
                recreate: false,
            },
            r#""cmd":"task_create""#,
        ),
        (
            BridgeCommand::TaskEdit {
                task: "daily".into(),
                name: None,
                bot: None,
                every: Some(2),
                at: None,
                from: Some("2026-11-01".into()),
                enabled: Some(false),
                prompt: None,
            },
            r#""cmd":"task_edit""#,
        ),
        (BridgeCommand::TaskDelete { task: "daily".into() }, r#""cmd":"task_delete""#),
        (BridgeCommand::Sessions { archived: true, all: false }, r#""cmd":"sessions""#),
        (BridgeCommand::SessionShow { session: "@plan/1".into() }, r#""cmd":"session_show""#),
        (BridgeCommand::SessionArchive { sessions: vec!["@plan/1".into()] }, r#""cmd":"session_archive""#),
        (BridgeCommand::SkillUpdate { slug: "seo".into(), folder: "/x".into() }, r#""cmd":"skill_update""#),
        (
            BridgeCommand::BotEdit {
                handle: "@plan".into(),
                instructions: Some("New.".into()),
                add_skills: vec!["seo".into()],
                remove_skills: vec![],
                model: None,
                effort: None,
            },
            r#""cmd":"bot_edit""#,
        ),
    ] {
        let req = BridgeRequest { v: 1, pane_id: "p".into(), cli_session_id: None, command: cmd };
        let text = serde_json::to_string(&req).unwrap();
        assert!(text.contains(json), "{text}");
        assert_eq!(serde_json::from_str::<BridgeRequest>(&text).unwrap(), req);
    }
}

#[test]
fn optional_fields_of_the_new_commands_default() {
    let c: BridgeCommand = serde_json::from_str(r#"{"cmd":"task_edit","task":"x"}"#).unwrap();
    assert_eq!(
        c,
        BridgeCommand::TaskEdit {
            task: "x".into(),
            name: None,
            bot: None,
            every: None,
            at: None,
            from: None,
            enabled: None,
            prompt: None
        }
    );
    let c: BridgeCommand = serde_json::from_str(r#"{"cmd":"sessions"}"#).unwrap();
    assert_eq!(c, BridgeCommand::Sessions { archived: false, all: false });
    let c: BridgeCommand = serde_json::from_str(r#"{"cmd":"bot_edit","handle":"@a"}"#).unwrap();
    assert_eq!(
        c,
        BridgeCommand::BotEdit {
            handle: "@a".into(),
            instructions: None,
            add_skills: vec![],
            remove_skills: vec![],
            model: None,
            effort: None
        }
    );
}

#[test]
fn an_output_response_round_trips_and_old_ones_have_none() {
    let r = BridgeResponse::output("one\ntwo");
    let text = serde_json::to_string(&r).unwrap();
    assert_eq!(text, r#"{"ok":true,"output":"one\ntwo"}"#);
    assert_eq!(serde_json::from_str::<BridgeResponse>(&text).unwrap(), r);
    let old: BridgeResponse = serde_json::from_str(r#"{"ok":true}"#).unwrap();
    assert_eq!(old.output, None);
}

#[test]
fn ask_carries_its_options_in_order() {
    let line = r#"{"v":1,"pane_id":"p","cmd":"ask","body":"Plan?","options":["Approve","Change the plan"]}"#;
    let req: BridgeRequest = serde_json::from_str(line).unwrap();
    assert_eq!(
        req.command,
        BridgeCommand::Ask {
            body: "Plan?".into(),
            files: vec![],
            options: vec!["Approve".into(), "Change the plan".into()]
        }
    );
    let again: BridgeRequest = serde_json::from_str(&serde_json::to_string(&req).unwrap()).unwrap();
    assert_eq!(again, req);
}

#[test]
fn a_result_carries_its_outcome_and_one_without_leaves_it_out() {
    let old: BridgeRequest = serde_json::from_str(r#"{"v":1,"pane_id":"p","cmd":"result","body":"Done."}"#).unwrap();
    assert_eq!(
        old.command,
        BridgeCommand::Result {
            receipt: None,
            body: "Done.".into(),
            files: vec![],
            outcome: None,
            verdict: None,
            decision: None,
            lesson: None
        }
    );
    assert!(!serde_json::to_string(&old).unwrap().contains("outcome"));
    let req = BridgeRequest {
        v: 1,
        pane_id: "p".into(),
        cli_session_id: None,
        command: BridgeCommand::Result {
            receipt: None,
            body: "LGTM".into(),
            files: vec![],
            outcome: Some("approved".into()),
            verdict: None,
            decision: None,
            lesson: None,
        },
    };
    let text = serde_json::to_string(&req).unwrap();
    assert!(text.contains(r#""outcome":"approved""#), "{text}");
    assert_eq!(serde_json::from_str::<BridgeRequest>(&text).unwrap(), req);
}

fn plain_result(verdict: Option<receipt::Verdict>) -> BridgeCommand {
    BridgeCommand::Result {
        receipt: None,
        body: "Blocked.".into(),
        files: vec![],
        outcome: None,
        verdict,
        decision: None,
        lesson: None,
    }
}

#[test]
fn a_result_carries_its_verdict_and_one_without_leaves_it_out() {
    let blocked = plain_result(Some(receipt::Verdict::Blocked));
    let text = serde_json::to_string(&blocked).unwrap();
    assert!(text.contains(r#""verdict":"blocked""#), "{text}");
    assert_eq!(serde_json::from_str::<BridgeCommand>(&text).unwrap(), blocked);
    assert!(!serde_json::to_string(&plain_result(None)).unwrap().contains("verdict"));
    let old: BridgeCommand = serde_json::from_str(r#"{"cmd":"result","body":"Done."}"#).unwrap();
    assert!(matches!(old, BridgeCommand::Result { verdict: None, .. }), "{old:?}");
}

fn version_1() -> receipt::Receipt {
    serde_json::from_value(json!({
        "version": 1, "stage": "implement_change", "verdict": "blocked",
        "candidate": { "repository": "/repo", "worktree": "/repo/w", "branch": "b",
            "base_sha": "a".repeat(40), "head_sha": "b".repeat(40), "dirty": false },
        "specs": [], "checks": [], "coverage": []
    }))
    .unwrap()
}

fn with_receipt(verdict: Option<receipt::Verdict>) -> BridgeCommand {
    BridgeCommand::Result {
        receipt: Some(version_1()),
        body: "Blocked.".into(),
        files: vec![],
        outcome: None,
        verdict,
        decision: None,
        lesson: None,
    }
}

#[test]
fn only_a_result_with_a_verdict_needs_protocol_3() {
    assert_eq!(GATES_PROTOCOL_VERSION, 3);
    assert_eq!(plain_result(Some(receipt::Verdict::Passed)).protocol_version(), GATES_PROTOCOL_VERSION);
    assert_eq!(with_receipt(Some(receipt::Verdict::Blocked)).protocol_version(), GATES_PROTOCOL_VERSION);
    assert_eq!(plain_result(None).protocol_version(), PROTOCOL_VERSION);
    assert_eq!(with_receipt(None).protocol_version(), RECEIPT_PROTOCOL_VERSION);
    assert_eq!(BridgeCommand::Bots.protocol_version(), PROTOCOL_VERSION);
    assert_eq!(BridgeCommand::OrchestrationCatalog.protocol_version(), RECEIPT_PROTOCOL_VERSION);
}

/// A version 2 receipt: no candidate, scope or round, which Sonata records itself.
fn version_2() -> receipt::Receipt {
    serde_json::from_value(json!({
        "version": 2, "stage": "review_change", "verdict": "blocked",
        "specs": [], "checks": [], "coverage": []
    }))
    .unwrap()
}

#[test]
fn a_version_2_receipt_needs_protocol_4_whatever_else_the_request_carries() {
    assert_eq!(RECEIPT_V2_PROTOCOL_VERSION, 4);
    let result = |verdict, decision| BridgeCommand::Result {
        receipt: Some(version_2()),
        body: "Blocked.".into(),
        files: vec![],
        outcome: None,
        verdict,
        decision,
        lesson: None,
    };
    assert_eq!(result(None, None).protocol_version(), RECEIPT_V2_PROTOCOL_VERSION);
    assert_eq!(result(Some(receipt::Verdict::Blocked), None).protocol_version(), RECEIPT_V2_PROTOCOL_VERSION);
    assert_eq!(result(None, Some(recoverable())).protocol_version(), RECEIPT_V2_PROTOCOL_VERSION);
    let finish = |receipt| BridgeCommand::OrchestrationFinish {
        receipt: Some(receipt),
        id: "process".into(),
        revision: 3,
        body: "Done".into(),
        files: vec![],
    };
    assert_eq!(finish(version_2()).protocol_version(), RECEIPT_V2_PROTOCOL_VERSION);
    assert_eq!(
        finish(version_1()).protocol_version(),
        RECEIPT_PROTOCOL_VERSION,
        "a version 1 receipt keeps protocol 2"
    );
}

fn asking(decision: Option<DecisionRequest>) -> BridgeCommand {
    BridgeCommand::Result {
        receipt: None,
        body: "The spec is ready.".into(),
        files: vec![],
        outcome: None,
        verdict: None,
        decision,
        lesson: None,
    }
}

fn recoverable() -> DecisionRequest {
    DecisionRequest {
        question: "Should deleted notes be recoverable?".into(),
        options: vec!["Yes, for 30 days".into(), "No".into()],
    }
}

#[test]
fn a_result_carries_its_decision_and_one_without_leaves_it_out() {
    let asked = asking(Some(recoverable()));
    let text = serde_json::to_string(&asked).unwrap();
    assert!(
        text.contains(
            r#""decision":{"question":"Should deleted notes be recoverable?","options":["Yes, for 30 days","No"]}"#
        ),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<BridgeCommand>(&text).unwrap(), asked);
    assert!(!serde_json::to_string(&asking(None)).unwrap().contains("decision"));
    let bare: BridgeCommand =
        serde_json::from_str(r#"{"cmd":"result","body":"Done.","decision":{"question":"Ship it?"}}"#).unwrap();
    let expected = DecisionRequest { question: "Ship it?".into(), options: vec![] };
    assert!(matches!(bare, BridgeCommand::Result { decision: Some(d), .. } if d == expected), "options default");
}

#[test]
fn a_result_with_a_decision_needs_protocol_3() {
    assert_eq!(asking(Some(recoverable())).protocol_version(), GATES_PROTOCOL_VERSION);
    assert_eq!(asking(None).protocol_version(), PROTOCOL_VERSION);
    let both = match asking(Some(recoverable())) {
        BridgeCommand::Result { verdict: None, decision, receipt, body, files, outcome, lesson } => {
            BridgeCommand::Result {
                verdict: Some(receipt::Verdict::Blocked),
                decision,
                receipt,
                body,
                files,
                outcome,
                lesson,
            }
        }
        other => other,
    };
    assert_eq!(both.protocol_version(), GATES_PROTOCOL_VERSION);
}

fn teaching(receipt: Option<receipt::Receipt>, lesson: Option<&str>) -> BridgeCommand {
    BridgeCommand::Result {
        receipt,
        body: "Passed.".into(),
        files: vec![],
        outcome: None,
        verdict: None,
        decision: None,
        lesson: lesson.map(Into::into),
    }
}

#[test]
fn a_result_carries_its_lesson_and_one_without_leaves_it_out() {
    let taught = teaching(None, Some("Format money with formatCents."));
    let text = serde_json::to_string(&taught).unwrap();
    assert!(text.contains(r#""lesson":"Format money with formatCents.""#), "{text}");
    assert_eq!(serde_json::from_str::<BridgeCommand>(&text).unwrap(), taught);
    assert!(!serde_json::to_string(&teaching(None, None)).unwrap().contains("lesson"));
    let old: BridgeCommand = serde_json::from_str(r#"{"cmd":"result","body":"Done."}"#).unwrap();
    assert!(matches!(old, BridgeCommand::Result { lesson: None, .. }), "{old:?}");
}

/// An older app would drop the lesson and record the rest: a lesson needs the protocol of the verdict it goes with,
/// even when the verdict comes from a version 1 receipt alone.
#[test]
fn a_result_with_a_lesson_needs_protocol_3() {
    let lesson = Some("Check /legacy too.");
    assert_eq!(teaching(None, lesson).protocol_version(), GATES_PROTOCOL_VERSION);
    assert_eq!(teaching(Some(version_1()), lesson).protocol_version(), GATES_PROTOCOL_VERSION);
    assert_eq!(teaching(Some(version_2()), lesson).protocol_version(), RECEIPT_V2_PROTOCOL_VERSION);
    assert_eq!(teaching(None, None).protocol_version(), PROTOCOL_VERSION);
}

#[test]
fn workflow_commands_round_trip_and_default_their_fields() {
    for (cmd, json) in [
        (BridgeCommand::Workflows, r#""cmd":"workflows""#),
        (BridgeCommand::WorkflowShow { name: "Flow".into() }, r#""cmd":"workflow_show""#),
        (
            BridgeCommand::WorkflowRun { name: "Flow".into(), body: "TASK-1".into(), files: vec!["/a.md".into()] },
            r#""cmd":"workflow_run""#,
        ),
        (
            BridgeCommand::WorkflowCreate { definition: "Workflow: Flow\n".into(), recreate: true },
            r#""cmd":"workflow_create""#,
        ),
        (
            BridgeCommand::WorkflowEdit { name: "Flow".into(), definition: "Workflow: Flow\n".into() },
            r#""cmd":"workflow_edit""#,
        ),
        (BridgeCommand::WorkflowDelete { name: "Flow".into() }, r#""cmd":"workflow_delete""#),
    ] {
        let req = BridgeRequest { v: 1, pane_id: "p".into(), cli_session_id: None, command: cmd };
        let text = serde_json::to_string(&req).unwrap();
        assert!(text.contains(json), "{text}");
        assert_eq!(serde_json::from_str::<BridgeRequest>(&text).unwrap(), req);
    }
    let c: BridgeCommand = serde_json::from_str(r#"{"cmd":"workflow_run","name":"Flow","body":"Go."}"#).unwrap();
    assert_eq!(c, BridgeCommand::WorkflowRun { name: "Flow".into(), body: "Go.".into(), files: vec![] });
    let c: BridgeCommand = serde_json::from_str(r#"{"cmd":"workflow_create","definition":"x"}"#).unwrap();
    assert_eq!(c, BridgeCommand::WorkflowCreate { definition: "x".into(), recreate: false });
}

#[test]
fn bot_create_and_edit_carry_a_model_only_when_given() {
    for (cmd, json) in [
        (
            BridgeCommand::BotCreate {
                name: "Scout".into(),
                color: "#111111".into(),
                provider: "opencode".into(),
                skills: vec![],
                instructions: "Scouts.".into(),
                recreate: false,
                model: Some("opencode-go/kimi-k3".into()),
                effort: None,
            },
            r#""model":"opencode-go/kimi-k3""#,
        ),
        (
            BridgeCommand::BotEdit {
                handle: "@scout".into(),
                instructions: None,
                add_skills: vec![],
                remove_skills: vec![],
                model: Some(String::new()),
                effort: None,
            },
            r#""model":"""#,
        ),
    ] {
        let req = BridgeRequest { v: 1, pane_id: "p".into(), cli_session_id: None, command: cmd };
        let text = serde_json::to_string(&req).unwrap();
        assert!(text.contains(json), "{text}");
        assert_eq!(serde_json::from_str::<BridgeRequest>(&text).unwrap(), req);
    }
    let edit = BridgeCommand::BotEdit {
        handle: "@scout".into(),
        instructions: None,
        add_skills: vec![],
        remove_skills: vec![],
        model: None,
        effort: None,
    };
    assert!(!serde_json::to_string(&edit).unwrap().contains("model"), "an older app gets the request it knows");
    let old: BridgeCommand =
        serde_json::from_str(r##"{"cmd":"bot_create","name":"S","color":"#111111","instructions":"S."}"##).unwrap();
    assert!(matches!(old, BridgeCommand::BotCreate { model: None, .. }), "{old:?}");
}

#[test]
fn bot_create_and_edit_carry_an_effort_only_when_given() {
    for (cmd, json) in [
        (
            BridgeCommand::BotCreate {
                name: "Scout".into(),
                color: "#111111".into(),
                provider: "codex".into(),
                skills: vec![],
                instructions: "Scouts.".into(),
                recreate: false,
                model: None,
                effort: Some("high".into()),
            },
            r#""effort":"high""#,
        ),
        (
            BridgeCommand::BotEdit {
                handle: "@scout".into(),
                instructions: None,
                add_skills: vec![],
                remove_skills: vec![],
                model: None,
                effort: Some("default".into()),
            },
            r#""effort":"default""#,
        ),
    ] {
        let req = BridgeRequest { v: 1, pane_id: "p".into(), cli_session_id: None, command: cmd };
        let text = serde_json::to_string(&req).unwrap();
        assert!(text.contains(json), "{text}");
        assert_eq!(serde_json::from_str::<BridgeRequest>(&text).unwrap(), req);
    }
    let edit: BridgeCommand = serde_json::from_str(r#"{"cmd":"bot_edit","handle":"@a"}"#).unwrap();
    assert!(matches!(edit, BridgeCommand::BotEdit { effort: None, .. }), "{edit:?}");
    assert!(!serde_json::to_string(&edit).unwrap().contains("effort"), "an older app gets the request it knows");
}

#[test]
fn a_bot_detail_names_its_model_only_when_it_has_one() {
    let detail = BotDetail {
        handle: "scout".into(),
        display_name: "Scout".into(),
        provider: "opencode".into(),
        status: "idle".into(),
        role: "Scouts.".into(),
        instructions: "Scouts.".into(),
        skills: vec![],
        model: None,
        effort: None,
    };
    assert!(!serde_json::to_string(&detail).unwrap().contains("model"));
    assert!(!serde_json::to_string(&detail).unwrap().contains("effort"));
    let with = BotDetail { model: Some("opencode-go/kimi-k3".into()), ..detail };
    let text = serde_json::to_string(&with).unwrap();
    assert!(text.contains(r#""model":"opencode-go/kimi-k3""#), "{text}");
    assert_eq!(serde_json::from_str::<BotDetail>(&text).unwrap(), with);
    let with = BotDetail { effort: Some("high".into()), ..with };
    let text = serde_json::to_string(&with).unwrap();
    assert!(text.contains(r#""effort":"high""#), "{text}");
    assert_eq!(serde_json::from_str::<BotDetail>(&text).unwrap(), with);
}

#[test]
fn a_suggested_task_keeps_its_fields_and_needs_the_protocol_it_ships_with() {
    let command = BridgeCommand::OrchestrationPropose {
        workflow: "Dev: Feature".into(),
        title: "Export notes as CSV".into(),
        why: "It adds a screen and a setting, so the spec is worth agreeing first.".into(),
        body: "Let people export their notes\nas a CSV file.".into(),
        files: vec!["/tmp/mockup.png".into()],
        review: Some(ReviewDepth::None),
    };
    assert_eq!(command.protocol_version(), RECEIPT_V2_PROTOCOL_VERSION);
    let request = BridgeRequest { v: command.protocol_version(), pane_id: "p1".into(), cli_session_id: None, command };
    let value = serde_json::to_value(&request).unwrap();
    assert_eq!(value["cmd"], "orchestration_propose");
    assert_eq!(value["body"], "Let people export their notes\nas a CSV file.");
    assert_eq!(serde_json::from_value::<BridgeRequest>(value).unwrap(), request);
    let without_files: BridgeRequest = serde_json::from_value(json!({
        "v": 4, "pane_id": "p1", "cmd": "orchestration_propose",
        "workflow": "Dev: Quick fix", "title": "Fix", "why": "Small.", "body": "Fix it."
    }))
    .unwrap();
    assert!(
        matches!(without_files.command, BridgeCommand::OrchestrationPropose { files, review: None, .. } if files.is_empty())
    );
}

#[test]
fn a_suggested_tasks_review_is_a_word_and_left_out_when_the_bot_suggests_none() {
    let command = |review| BridgeCommand::OrchestrationPropose {
        workflow: "Dev: Quick fix".into(),
        title: "Fix".into(),
        why: "Small.".into(),
        body: "Fix it.".into(),
        files: vec![],
        review,
    };
    let value = serde_json::to_value(command(Some(ReviewDepth::One))).unwrap();
    assert_eq!(value["review"], "one");
    assert!(serde_json::to_value(command(None)).unwrap().get("review").is_none());
    let none: BridgeCommand =
        serde_json::from_value(json!({"cmd": "orchestration_propose", "workflow": "Dev: Quick fix",
        "title": "Fix", "why": "Small.", "body": "Fix it.", "review": "none"}))
        .unwrap();
    assert_eq!(none, command(Some(ReviewDepth::None)));
}

#[test]
fn a_problem_report_carries_its_text_and_needs_no_newer_protocol() {
    let command = BridgeCommand::Problem { text: "`npm` is not installed in the copy.".into() };
    assert_eq!(command.protocol_version(), PROTOCOL_VERSION);
    let request = BridgeRequest { v: PROTOCOL_VERSION, pane_id: "p1".into(), cli_session_id: None, command };
    let value = serde_json::to_value(&request).unwrap();
    assert_eq!(
        value,
        json!({"v": 1, "pane_id": "p1", "cmd": "problem", "text": "`npm` is not installed in the copy."})
    );
    assert_eq!(serde_json::from_value::<BridgeRequest>(value).unwrap(), request);
}
