mod support;

use bridge_proto::receipt::Verdict;
use bridge_proto::{BridgeCommand, BridgeRequest, BridgeResponse, ErrorCode, PROBLEM_MAX};
use sonata_core::engine::UiEvent;
use sonata_core::model::*;
use sonata_core::orchestration::Executor;
use sonata_core::store::DEFAULT_PROJECT;
use sonata_core::work_items::NewWorkItem;
use support::*;

const RECORDED: &str = "Recorded. Nobody will answer during this run; carry on if you can, or hand in blocked.";

fn problem(pane: &str, text: &str) -> BridgeRequest {
    request(pane, BridgeCommand::Problem { text: text.into() })
}

fn to(step: &str, outcome: Option<&str>) -> Arrow {
    Arrow { to: step.into(), outcome: outcome.map(Into::into) }
}

/// Write → Review (a verdict: passed → Done, changes_needed → Write).
fn reviewed(h: &Harness, writer: &Bot, reviewer: &Bot) -> Workflow {
    let write = Step {
        instructions: "Write the notes.".into(),
        arrows: vec![to("review", None)],
        ..Step::bot("write", "Write", &writer.id)
    };
    let review = Step {
        instructions: "Review the notes.".into(),
        arrows: vec![to(DONE, Some("passed")), to("write", Some("changes_needed"))],
        verdict: Some(VerdictRule::default()),
        ..Step::bot("review", "Review", &reviewer.id)
    };
    h.engine
        .create_workflow(NewWorkflow {
            name: "Reviewed".into(),
            when_to_use: String::new(),
            def: WorkflowDef {
                version: 2,
                start: Some("write".into()),
                steps: vec![write, review],
                start_pos: None,
                done_pos: None,
            },
        })
        .unwrap()
}

fn run_of(h: &Harness, session: &Session) -> (WorkflowRun, Vec<Visit>) {
    let first = h.engine.session_messages(&session.id).unwrap().remove(0);
    let mark = first.workflow_mark.expect("a run session starts with a marked visit");
    let view = h.engine.get_workflow_run(&mark.run_id).unwrap();
    (view.run, view.visits)
}

fn only_session(h: &Harness, bot: &Bot) -> Session {
    let sessions = h.engine.sessions_of(&bot.id).unwrap();
    let [session] = &sessions[..] else { panic!("@{} has {} sessions", bot.handle, sessions.len()) };
    session.clone()
}

async fn hand_in(h: &Harness, pane: &str, body: &str, verdict: Option<Verdict>) -> BridgeResponse {
    let command = BridgeCommand::Result {
        receipt: None,
        body: body.into(),
        files: vec![],
        outcome: None,
        verdict,
        decision: None,
        lesson: None,
    };
    let response = h.engine.handle_bridge(request(pane, command)).await;
    finish_turn(h, pane).await;
    response
}

fn told(rx: &mut tokio::sync::broadcast::Receiver<UiEvent>) -> usize {
    let problems = UiEvent::ProblemsChanged { project_id: DEFAULT_PROJECT.into() };
    events(rx).into_iter().filter(|e| *e == problems).count()
}

async fn task_of_session(h: &Harness, session: &Session) -> String {
    let items = h.engine.list_work_items().await.unwrap();
    items.into_iter().find(|w| w.session_ids.contains(&session.id)).expect("the session's task").id
}

#[tokio::test]
async fn a_problem_in_a_step_is_recorded_where_it_was_made_and_the_bot_carries_on_with_its_turn() {
    let h = harness_after(|_| {});
    let writer = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let reviewer = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
    let wf = reviewed(&h, &writer, &reviewer);
    let root = h.engine.start_workflow(&wf.id, "Write the release notes.", &[]).unwrap();
    settle().await;
    let root_pane = pane(&h, &root);
    let messages = h.engine.session_messages(&root.id).unwrap().len();
    let mut rx = h.engine.subscribe_ui();

    let response = h.engine.handle_bridge(problem(&root_pane, "  `npm` is not installed in the copy.\n")).await;

    assert!(response.ok, "{response:?}");
    assert_eq!(response.output.as_deref(), Some(RECORDED));
    assert_eq!((response.message_id, response.to), (None, None), "no message is sent");
    let shown: Vec<UiEvent> = events(&mut rx);
    assert!(!shown.iter().any(|e| matches!(e, UiEvent::MessageAdded { .. } | UiEvent::WorkflowRunChanged { .. })));
    assert_eq!(shown, [UiEvent::ProblemsChanged { project_id: DEFAULT_PROJECT.into() }]);
    assert_eq!(h.engine.session_messages(&root.id).unwrap().len(), messages, "nothing shows in the chat");
    let (run, visits) = run_of(&h, &root);
    assert_eq!(
        (run.status, run.pause, visits.len(), visits[0].ended_at.as_deref()),
        (RunStatus::Running, None, 1, None)
    );

    let [report] = &h.engine.problems(None).unwrap()[..] else { panic!("one report") };
    let task = task_of_session(&h, &root).await;
    assert_eq!(
        report,
        &ProblemReport {
            id: report.id.clone(),
            project_id: DEFAULT_PROJECT.into(),
            text: "`npm` is not installed in the copy.".into(),
            bot_id: Some(writer.id.clone()),
            handle: "writer".into(),
            session_id: Some(root.id.clone()),
            work_item_id: Some(task.clone()),
            run_id: Some(run.id.clone()),
            step_id: Some("write".into()),
            visit_id: Some(visits[0].id.clone()),
            work_items: vec![task.clone()],
            count: 1,
            first_at: report.first_at.clone(),
            last_at: report.first_at.clone(),
        }
    );
    assert_eq!(h.engine.problems(Some(&task)).unwrap(), [report.clone()]);

    // The step is still open: the bot's result moves the run on as usual.
    let handed = hand_in(&h, &root_pane, "The notes, without the npm check.", None).await;
    assert!(handed.ok, "{handed:?}");
    let (_, visits) = run_of(&h, &root);
    assert_eq!(visits.iter().map(|v| v.step_id.as_str()).collect::<Vec<_>>(), ["write", "review"]);
}

#[tokio::test]
async fn the_same_bot_and_text_in_one_run_count_again_and_anything_else_is_a_report_of_its_own() {
    let h = harness_after(|_| {});
    let writer = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let reviewer = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
    let wf = reviewed(&h, &writer, &reviewer);
    let root = h.engine.start_workflow(&wf.id, "Write the release notes.", &[]).unwrap();
    settle().await;
    let root_pane = pane(&h, &root);
    let mut rx = h.engine.subscribe_ui();

    assert!(h.engine.handle_bridge(problem(&root_pane, "The staging login fails.")).await.ok);
    let first = h.engine.problems(None).unwrap().remove(0);
    assert!(hand_in(&h, &root_pane, "The notes.", None).await.ok);
    let review = only_session(&h, &reviewer);
    let review_pane = pane(&h, &review);
    assert!(h.engine.handle_bridge(problem(&review_pane, "The staging login fails.")).await.ok);
    assert!(hand_in(&h, &review_pane, "Add the dates.", Some(Verdict::ChangesNeeded)).await.ok);
    // Visit 2 of Write, in the same run: trimmed and in any case, the same text counts again.
    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    let again = h.engine.handle_bridge(problem(&root_pane, "  THE STAGING LOGIN FAILS.  ")).await;
    assert_eq!(again.output.as_deref(), Some(RECORDED));
    assert!(h.engine.handle_bridge(problem(&root_pane, "The staging login fails again.")).await.ok);
    assert_eq!(told(&mut rx), 4, "each report, new or counted again, tells the views");

    let reports = h.engine.problems(None).unwrap();
    let summary: Vec<(&str, &str, u32)> =
        reports.iter().map(|r| (r.handle.as_str(), r.text.as_str(), r.count)).collect();
    assert_eq!(
        summary,
        [
            ("writer", "The staging login fails again.", 1),
            ("writer", "The staging login fails.", 2),
            ("reviewer", "The staging login fails.", 1),
        ],
        "the last reported first"
    );
    let counted = &reports[1];
    assert_eq!(counted.id, first.id);
    assert_eq!(
        (counted.first_at.as_str(), counted.visit_id.as_ref()),
        (first.first_at.as_str(), first.visit_id.as_ref())
    );
    assert!(counted.last_at > counted.first_at, "{counted:?}");
    assert_eq!(reports[2].step_id.as_deref(), Some("review"));

    // Another run of the same workflow is another place: the same text starts a report of its own.
    let other = h.engine.start_workflow(&wf.id, "Write the changelog.", &[]).unwrap();
    settle().await;
    assert_ne!(other.id, root.id);
    assert!(h.engine.handle_bridge(problem(&pane(&h, &other), "The staging login fails.")).await.ok);
    let reports = h.engine.problems(None).unwrap();
    assert_eq!(reports.len(), 4);
    assert_eq!((reports[0].count, reports[0].session_id.as_deref()), (1, Some(other.id.as_str())));
}

#[tokio::test]
async fn outside_a_run_a_problem_counts_again_only_in_the_same_chat() {
    let h = harness_after(|_| {});
    let (bot, _) = bot_with_delivered(&h, "hello").await;
    let first = latest_session(&h, &bot.id);
    let first_pane = h.rt.state().pane_of(&format!("s{}", first.to_lowercase())).expect("the chat's CLI started");

    for _ in 0..2 {
        let response = h.engine.handle_bridge(problem(&first_pane, "`gh` is not signed in.")).await;
        assert_eq!(response.output.as_deref(), Some(RECORDED));
    }
    let [report] = &h.engine.problems(None).unwrap()[..] else { panic!("one report") };
    assert_eq!(
        (report.count, report.session_id.as_deref(), report.run_id.as_ref(), report.step_id.as_ref()),
        (2, Some(first.as_str()), None, None)
    );
    let task = h.engine.list_work_items().await.unwrap().into_iter().find(|w| w.session_ids.contains(&first));
    assert_eq!(report.work_item_id, task.map(|w| w.id), "the chat's own task");
    assert_eq!(report.visit_id, None);

    let second = new_session(&h, &bot.id);
    h.engine.queue_user_message_to_session(&second.id, "again", &[]).unwrap();
    h.engine.pump(&bot.id).await;
    let second_pane = pane(&h, &second);
    assert!(h.engine.handle_bridge(problem(&second_pane, "`gh` is not signed in.")).await.ok);
    let reports = h.engine.problems(None).unwrap();
    assert_eq!(reports.iter().map(|r| r.count).collect::<Vec<_>>(), [1, 2], "another chat is another report");
}

#[tokio::test]
async fn an_empty_or_too_long_problem_is_refused_and_nothing_is_recorded() {
    let h = harness();
    let (bot, _) = bot_with_delivered(&h, "hello").await;
    let session = h.engine.sessions_of(&bot.id).unwrap().remove(0);
    let bot_pane = pane(&h, &session);
    let mut rx = h.engine.subscribe_ui();

    let empty = h.engine.handle_bridge(problem(&bot_pane, " \n ")).await;
    let error = empty.error.expect("a refusal");
    assert_eq!(
        (error.code, error.message.as_str()),
        (ErrorCode::EmptyBody, "The problem is empty. Name what is broken: sbot problem \"<what is broken>\"")
    );
    let long = h.engine.handle_bridge(problem(&bot_pane, &"é".repeat(PROBLEM_MAX + 1))).await;
    let error = long.error.expect("a refusal");
    assert_eq!(
        (error.code, error.message.as_str()),
        (
            ErrorCode::BadRequest,
            "The problem is 501 characters long. Name what is broken in at most 500 characters, without secret \
             values or file contents."
        )
    );
    assert!(h.engine.problems(None).unwrap().is_empty());
    assert_eq!(told(&mut rx), 0);

    let longest = format!("  {}  ", "é".repeat(PROBLEM_MAX));
    assert!(h.engine.handle_bridge(problem(&bot_pane, &longest)).await.ok, "the limit counts the trimmed characters");
    assert_eq!(h.engine.problems(None).unwrap()[0].text.chars().count(), PROBLEM_MAX);
}

fn bot_task(parent: Option<&str>, bot: &Bot, title: &str) -> NewWorkItem {
    NewWorkItem {
        parent_id: parent.map(Into::into),
        title: title.into(),
        instructions: format!("{title}, please."),
        executor: Executor::Bot { handle: bot.handle.clone() },
        manual_start: false,
        depends_on: vec![],
        files: vec![],
        review_depth: Default::default(),
    }
}

async fn session_of_task(h: &Harness, task: &str) -> Session {
    settle().await;
    let item = h.engine.list_work_items().await.unwrap().into_iter().find(|w| w.id == task).unwrap();
    let id = item.primary_session_id.expect("the task started");
    let bot = h
        .engine
        .list_bots()
        .await
        .unwrap()
        .into_iter()
        .map(|v| v.bot)
        .find(|b| h.engine.sessions_of(&b.id).unwrap().iter().any(|s| s.id == id));
    h.engine.sessions_of(&bot.expect("the task's bot").id).unwrap().into_iter().find(|s| s.id == id).unwrap()
}

#[tokio::test]
async fn a_task_lists_its_own_and_its_subtasks_problems_and_a_dismissed_one_leaves_the_list() {
    let h = harness_after(|_| {});
    let writer = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let helper = h.engine.create_bot(claude_bot("Helper")).unwrap();
    let parent = h.engine.create_work_item(bot_task(None, &writer, "Write the notes")).unwrap();
    let parent_session = session_of_task(&h, &parent.id).await;
    let child = h.engine.create_work_item(bot_task(Some(&parent.id), &helper, "Check the dates")).unwrap();
    let child_session = session_of_task(&h, &child.id).await;
    let other = h.engine.create_work_item(bot_task(None, &helper, "Write the changelog")).unwrap();
    let other_session = session_of_task(&h, &other.id).await;

    for (session, text) in
        [(&parent_session, "No `node`."), (&child_session, "No calendar access."), (&other_session, "No `git`.")]
    {
        assert!(h.engine.handle_bridge(problem(&pane(&h, session), text)).await.ok);
    }
    let texts =
        |task: Option<&str>| -> Vec<String> { h.engine.problems(task).unwrap().into_iter().map(|r| r.text).collect() };
    assert_eq!(texts(Some(&parent.id)), ["No calendar access.", "No `node`."]);
    assert_eq!(texts(Some(&child.id)), ["No calendar access."]);
    assert_eq!(texts(Some(&other.id)), ["No `git`."]);
    assert_eq!(texts(None).len(), 3);

    let mut rx = h.engine.subscribe_ui();
    let child_report = h.engine.problems(Some(&child.id)).unwrap().remove(0);
    let left = h.engine.dismiss_problem(&child_report.id).unwrap();
    assert_eq!(left.into_iter().map(|r| r.text).collect::<Vec<_>>(), ["No `git`.", "No `node`."]);
    assert_eq!(told(&mut rx), 1);
    assert_eq!(texts(Some(&parent.id)), ["No `node`."]);

    // Dismissing it again, or a report the project doesn't have, changes nothing.
    assert_eq!(h.engine.dismiss_problem(&child_report.id).unwrap().len(), 2);
    assert_eq!(h.engine.dismiss_problem("01JNOPROBLEM").unwrap().len(), 2);
    assert_eq!(told(&mut rx), 0);

    // Reported again after the user dismissed it, the problem opens a new report.
    assert!(h.engine.handle_bridge(problem(&pane(&h, &child_session), "No calendar access.")).await.ok);
    let again = h.engine.problems(Some(&child.id)).unwrap().remove(0);
    assert_ne!(again.id, child_report.id);
    assert_eq!(again.count, 1);
}

#[tokio::test]
async fn each_report_lists_its_task_and_every_task_above_it_and_none_without_a_task() {
    let h = harness_after(|_| {});
    let writer = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let helper = h.engine.create_bot(claude_bot("Helper")).unwrap();
    let checker = h.engine.create_bot(claude_bot("Checker")).unwrap();
    let delivery = h.engine.create_work_item(bot_task(None, &writer, "Write the notes")).unwrap();
    let delivery_session = session_of_task(&h, &delivery.id).await;
    let part = h.engine.create_work_item(bot_task(Some(&delivery.id), &helper, "Check the dates")).unwrap();
    let part_session = session_of_task(&h, &part.id).await;
    let piece = h.engine.create_work_item(bot_task(Some(&part.id), &checker, "Check the years")).unwrap();
    let piece_session = session_of_task(&h, &piece.id).await;
    let other = h.engine.create_work_item(bot_task(None, &helper, "Write the changelog")).unwrap();
    let other_session = session_of_task(&h, &other.id).await;

    for (session, text) in [
        (&delivery_session, "No `node`."),
        (&part_session, "No calendar access."),
        (&piece_session, "No `date`."),
        (&other_session, "No `git`."),
    ] {
        assert!(h.engine.handle_bridge(problem(&pane(&h, session), text)).await.ok);
    }
    // A report whose task is gone keeps no task.
    let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    conn.execute("UPDATE problem_reports SET work_item_id = NULL WHERE text = 'No `git`.'", []).unwrap();
    drop(conn);

    let listed = |reports: Vec<ProblemReport>| -> Vec<(String, Vec<String>)> {
        reports.into_iter().map(|r| (r.text, r.work_items)).collect()
    };
    let (piece, part, delivery) = (piece.id, part.id, delivery.id);
    assert_eq!(
        listed(h.engine.problems(None).unwrap()),
        [
            ("No `git`.".to_string(), vec![]),
            ("No `date`.".to_string(), vec![piece.clone(), part.clone(), delivery.clone()]),
            ("No calendar access.".to_string(), vec![part.clone(), delivery.clone()]),
            ("No `node`.".to_string(), vec![delivery.clone()]),
        ],
        "its own task first, up to the delivery"
    );
    assert_eq!(
        listed(h.engine.problems(Some(&part)).unwrap()),
        [
            ("No `date`.".to_string(), vec![piece.clone(), part.clone(), delivery.clone()]),
            ("No calendar access.".to_string(), vec![part.clone(), delivery.clone()]),
        ]
    );

    let part_report = h.engine.problems(Some(&part)).unwrap().remove(1);
    let left = h.engine.dismiss_problem(&part_report.id).unwrap();
    assert_eq!(
        listed(left),
        [
            ("No `git`.".to_string(), vec![]),
            ("No `date`.".to_string(), vec![piece.clone(), part.clone(), delivery.clone()]),
            ("No `node`.".to_string(), vec![delivery.clone()]),
        ],
        "a dismissed report stays out"
    );
}

fn version(h: &Harness) -> i64 {
    let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap()
}

fn backups(h: &Harness) -> Vec<String> {
    let entries = std::fs::read_dir(&h.paths.data_dir).unwrap().filter_map(|e| e.ok());
    entries.map(|e| e.file_name().to_string_lossy().into_owned()).filter(|name| name.ends_with(".bak")).collect()
}

/// Migration 29 adds the problem reports; a database rewound to version 28 that has them still opens, and keeps them.
#[tokio::test]
async fn a_version_28_database_gains_the_problem_reports_without_a_backup_and_a_rewound_one_still_opens() {
    let h = harness_after(|_| {});
    let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    conn.execute_batch("DROP TABLE problem_reports; PRAGMA user_version=28;").unwrap();
    drop(conn);

    let next = relaunch(&h);
    assert_eq!(version(&next), LATEST);
    assert!(backups(&next).is_empty(), "an added table needs no backup: {:?}", backups(&next));
    let (bot, _) = bot_with_delivered(&next, "hello").await;
    let session = next.engine.sessions_of(&bot.id).unwrap().remove(0);
    assert!(next.engine.handle_bridge(problem(&pane(&next, &session), "No `node`.")).await.ok);
    let conn = rusqlite::Connection::open(next.paths.db_path()).unwrap();
    conn.execute_batch("PRAGMA user_version=28;").unwrap();
    drop(conn);

    let rewound = relaunch(&next);
    assert_eq!(version(&rewound), LATEST);
    assert!(backups(&rewound).is_empty());
    let texts: Vec<String> = rewound.engine.problems(None).unwrap().into_iter().map(|r| r.text).collect();
    assert_eq!(texts, ["No `node`."]);
}
