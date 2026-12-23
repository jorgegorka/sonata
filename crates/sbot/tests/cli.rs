use std::path::Path;
use std::process::Stdio;

use sonata_core::engine::{Engine, EngineConfig};
use sonata_core::model::{NewBot, Provider};
use sonata_core::paths::AppPaths;
use sonata_core::runtime::fake::FakeRuntime;
use sonata_core::store::Store;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::process::Command;

struct Setup {
    engine: Engine,
    bot_id: String,
    socket: std::path::PathBuf,
    _tmp: tempfile::TempDir,
}

async fn setup() -> Setup {
    setup_with(Provider::Claude).await
}

/// An earlier Development pack's coordinator still runs `sbot orchestration track` at the end of its `init`. The
/// command is gone from the help but still reaches the app, so the coordinator reads why instead of a usage error.
#[tokio::test]
async fn orchestration_track_is_hidden_and_tells_an_old_coordinator_that_deliver_batch_is_retired() {
    let nowhere = Path::new("/nonexistent/bridge.sock");
    let (ok, help, stderr) = sbot(&["orchestration", "--help"], None, nowhere, None).await;
    assert!(ok, "{stderr}");
    assert!(help.contains("catalog") && !help.contains("track"), "{help}");

    let s = setup().await;
    let path = s._tmp.path().join("batch.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({
            "version": 1, "config": {"title": "Notes delivery", "branch": "feature"},
            "worktree": s._tmp.path(), "head_sha": "a".repeat(40), "orchestration_id": null
        }))
        .unwrap(),
    )
    .unwrap();
    let before = s.engine.list_work_items().await.unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_sbot"))
        .args(["orchestration", "track", "--state", path.to_str().unwrap()])
        .env("HERDR_PANE_ID", "w1:p1")
        .env("SBOT_SOCKET", &s.socket)
        .env_remove("CODEX_THREAD_ID")
        .output()
        .await
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(3), "the app's refusal: {stderr}");
    assert_eq!(
        stderr.trim_end(),
        "sbot: Sonata no longer tracks coordinator state. Dev: Deliver batch is retired; ask the user to start the \
         work as Dev: Quick fix, Dev: Fix a defect, Dev: Feature or Dev: Large feature."
    );
    let overview = s.engine.project_overview().await.unwrap();
    assert!(overview.deliveries.is_empty() && overview.earlier.is_empty(), "nothing recorded: {overview:?}");
    let after = s.engine.list_work_items().await.unwrap();
    assert_eq!(after.len(), before.len());
    assert!(after.iter().all(|w| w.orchestration_id.is_none()));
}

#[tokio::test]
async fn orchestration_cli_starts_reads_and_cancels_real_persisted_tasks() {
    let s = setup().await;
    s.engine.finish_setup(None).unwrap();
    let master = s.engine.master_id().unwrap().unwrap();
    let (session, _) = s.engine.start_session_with_message(&master, "Coordinate two tasks", &[]).unwrap();
    s.engine.pump_session(&session.id).await;
    let body = r#"{"title":"Process","goal":"Two tasks","tasks":[{"key":"a","title":"First","instructions":"Do it","acceptance_criteria":["Checked"],"executor":{"kind":"bot","handle":"writer"}},{"key":"b","title":"Second","instructions":"Use first result","acceptance_criteria":["Checked"],"executor":{"kind":"bot","handle":"researcher"},"depends_on":["a"]}]}"#;
    let (ok, stdout, stderr) =
        sbot(&["orchestration", "start", "--key", "initial"], Some("w1:p2"), &s.socket, Some(body)).await;
    assert!(ok, "{stderr}");
    let run: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let id = run["id"].as_str().unwrap();
    assert_eq!(run["tasks"][0]["state"], "running");
    assert_eq!(run["tasks"][1]["state"], "waiting");
    let (ok, output, error) = sbot(&["orchestration", "show", id], Some("w1:p2"), &s.socket, None).await;
    assert!(ok, "{error}");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&output).unwrap()["id"], id);
    let revision = run["revision"].to_string();
    let (ok, _, _) =
        sbot(&["orchestration", "finish", id, "--revision", &revision], Some("w1:p2"), &s.socket, Some("Too soon"))
            .await;
    assert!(ok, "early completion is saved until children finish");
    assert_eq!(s.engine.orchestration_view(id).unwrap().run.status, sonata_core::orchestration::Status::Active);
    let (ok, _, error) = sbot(&["orchestration", "cancel", id], Some("w1:p2"), &s.socket, None).await;
    assert!(ok, "{error}");
    assert_eq!(s.engine.orchestration_view(id).unwrap().run.status, sonata_core::orchestration::Status::Cancelled);
}

async fn setup_with(provider: Provider) -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(tmp.path().join("data"), tmp.path().join("bots"));
    paths.ensure().unwrap();
    let engine = Engine::new(
        Store::open_in_memory().unwrap(),
        FakeRuntime::new(),
        EngineConfig { paths: paths.clone(), sbot_dir: tmp.path().into(), fallback_lines: 200, turn_start_grace: None },
    );
    let bot = engine
        .create_bot(NewBot {
            display_name: "Researcher".into(),
            color: "#3b82f6".into(),
            provider,
            model: None,
            effort: None,
            instructions: String::new(),
            skill_ids: vec![],
        })
        .unwrap();
    engine
        .create_bot(NewBot {
            display_name: "Writer".into(),
            color: "#16a34a".into(),
            provider: Provider::Claude,
            model: None,
            effort: None,
            instructions: "Writes drafts.".into(),
            skill_ids: vec![],
        })
        .unwrap();
    engine.queue_user_message(&bot.id, "hello").unwrap();
    engine.pump(&bot.id).await;
    let socket = paths.bridge_socket();
    sonata_core::bridge::serve(&socket, engine.clone()).unwrap();
    Setup { engine, bot_id: bot.id, socket, _tmp: tmp }
}

async fn sbot(args: &[&str], pane: Option<&str>, socket: &Path, stdin: Option<&str>) -> (bool, String, String) {
    sbot_in(None, &[], args, pane, socket, stdin).await
}

async fn sbot_in(
    dir: Option<&Path>,
    env: &[(&str, &str)],
    args: &[&str],
    pane: Option<&str>,
    socket: &Path,
    stdin: Option<&str>,
) -> (bool, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sbot"));
    cmd.args(args)
        .env_remove("HERDR_PANE_ID")
        .env_remove("CODEX_THREAD_ID")
        .env("SBOT_SOCKET", socket)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(d) = dir {
        cmd.current_dir(d);
    }
    if let Some(p) = pane {
        cmd.env("HERDR_PANE_ID", p);
    }
    cmd.envs(env.iter().copied());
    let mut child = cmd.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    if let Some(text) = stdin {
        // A command that refuses its arguments ends without reading its input; the caller checks what it said.
        if let Err(error) = input.write_all(text.as_bytes()).await {
            assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe, "{error}");
        }
    }
    drop(input);
    let out = child.wait_with_output().await.unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into(), String::from_utf8_lossy(&out.stderr).into())
}

#[tokio::test]
async fn reply_reaches_the_app_and_prints_the_message_id() {
    let s = setup().await;
    let (ok, stdout, stderr) = sbot(&["reply"], Some("w1:p1"), &s.socket, Some("Hello from **sbot**\n")).await;
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.starts_with("sent to user (message "), "{stdout}");
    let thread = s.engine.user_thread(&s.bot_id).unwrap();
    assert!(thread.iter().any(|m| m.body == "Hello from **sbot**"));
}

#[tokio::test]
async fn ask_prints_that_the_answer_comes_next() {
    let s = setup().await;
    let (ok, stdout, stderr) = sbot(&["ask"], Some("w1:p1"), &s.socket, Some("Which date?\n")).await;
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.starts_with("asked the user (message "), "{stdout}");
    let thread = s.engine.user_thread(&s.bot_id).unwrap();
    assert!(thread.iter().any(|m| m.body == "Which date?"));
}

#[tokio::test]
async fn ask_passes_its_options_in_order() {
    let s = setup().await;
    let args = ["ask", "--option", "Approve", "--option", "Change the plan"];
    let (ok, stdout, stderr) = sbot(&args, Some("w1:p1"), &s.socket, Some("Plan?\n")).await;
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.starts_with("asked the user (message "), "{stdout}");
    let session = s.engine.sessions_of(&s.bot_id).unwrap().remove(0);
    assert_eq!(session.waiting_options, vec!["Approve".to_string(), "Change the plan".to_string()]);
}

#[tokio::test]
async fn result_finishes_a_standalone_task() {
    let s = setup().await;
    let (ok, _, stderr) = sbot(&["result"], Some("w1:p1"), &s.socket, Some("Done.\n")).await;
    assert!(ok, "{stderr}");
    assert_eq!(s.engine.list_work_items().await.unwrap()[0].state, "finished");
}

#[tokio::test]
async fn result_passes_its_outcome() {
    let s = setup().await;
    let args = ["result", "--outcome", "approved"];
    let (ok, _, stderr) = sbot(&args, Some("w1:p1"), &s.socket, Some("Done.\n")).await;
    assert!(!ok);
    assert!(stderr.contains("--outcome is only for a workflow step"), "{stderr}");
}

/// Runs sbot in `dir` against a socket that answers like the app and returns the request it sent.
async fn sent(dir: Option<&Path>, args: &[&str]) -> serde_json::Value {
    let tmp = tempfile::tempdir().unwrap();
    let socket = tmp.path().join("bridge.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let app = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut write) = stream.into_split();
        let mut line = String::new();
        tokio::io::BufReader::new(read).read_line(&mut line).await.unwrap();
        write.write_all(b"{\"ok\":true,\"message_id\":\"m1\",\"to\":\"user\"}\n").await.unwrap();
        line
    });
    let (ok, stdout, stderr) = sbot_in(dir, &[], args, Some("w1:p1"), &socket, Some("Done.")).await;
    assert!(ok, "{stderr}");
    assert_eq!(stdout.trim_end(), "result sent to user (message m1)");
    serde_json::from_str(&app.await.unwrap()).unwrap()
}

/// Runs sbot with arguments clap must refuse, and returns its usage error. Were they accepted, sbot
/// would fail later with exit 1 at the missing socket.
async fn usage_error(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_sbot"))
        .args(args)
        .env("HERDR_PANE_ID", "w1:p1")
        .env("SBOT_SOCKET", "/nonexistent/bridge.sock")
        .env_remove("CODEX_THREAD_ID")
        .stdin(Stdio::null())
        .output()
        .await
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    stderr
}

#[tokio::test]
async fn result_sends_a_verdict_and_a_decision_on_protocol_3() {
    let args = ["result", "--verdict", "changes_needed", "--decision", "Q", "--option", "A", "--option", "B"];
    let request = sent(None, &args).await;
    assert_eq!(request["v"], 3);
    assert_eq!(request["cmd"], "result");
    assert_eq!(request["body"], "Done.");
    assert_eq!(request["verdict"], "changes_needed");
    assert_eq!(request["decision"], serde_json::json!({"question": "Q", "options": ["A", "B"]}));
    assert!(request.get("outcome").is_none() && request.get("receipt").is_none(), "{request}");
}

#[tokio::test]
async fn result_sends_each_verdict_by_its_wire_word_without_a_decision() {
    for word in ["passed", "changes_needed", "blocked", "failed"] {
        let request = sent(None, &["result", "--verdict", word]).await;
        assert_eq!(request["v"], 3);
        assert_eq!(request["verdict"], word);
        assert!(request.get("decision").is_none(), "{request}");
    }
}

#[tokio::test]
async fn result_without_gates_keeps_its_protocol() {
    let plain = sent(None, &["result"]).await;
    assert_eq!(plain["v"], 1);
    assert!(plain.get("verdict").is_none() && plain.get("decision").is_none(), "{plain}");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("spec.md"), "R1: Notes").unwrap();
    let receipt = serde_json::json!({
        "version": 1, "stage": "implement_change", "verdict": "blocked",
        "candidate": { "repository": "/repo", "worktree": "/repo/worktree", "branch": "feature", "base_sha": "a".repeat(40), "head_sha": "b".repeat(40), "dirty": false },
        "specs": [{"id": "notes", "file": "spec.md"}],
        "checks": [{"name": "Tests", "status": "blocked", "reason": "No test runner"}],
        "coverage": [{"spec_id": "notes", "requirement_id": "R1", "status": "blocked", "reason": "No test runner"}]
    });
    std::fs::write(dir.path().join("receipt.json"), receipt.to_string()).unwrap();
    let with_receipt = sent(Some(dir.path()), &["result", "--receipt", "receipt.json", "--file", "spec.md"]).await;
    assert_eq!(with_receipt["v"], 2);
    assert_eq!(with_receipt["receipt"]["verdict"], "blocked");
    assert!(with_receipt.get("verdict").is_none() && with_receipt.get("decision").is_none(), "{with_receipt}");
}

#[tokio::test]
async fn a_version_2_receipt_is_sent_on_protocol_4() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("spec.md"), "R1: Notes").unwrap();
    let receipt = serde_json::json!({
        "version": 2, "stage": "review_change", "verdict": "blocked",
        "specs": [{"id": "notes", "file": "spec.md"}],
        "checks": [{"name": "Tests", "status": "blocked", "reason": "No test runner"}],
        "coverage": []
    });
    std::fs::write(dir.path().join("receipt.json"), receipt.to_string()).unwrap();
    for extra in [&[][..], &["--verdict", "blocked"][..]] {
        let args = [&["result", "--receipt", "receipt.json", "--file", "spec.md"][..], extra].concat();
        let request = sent(Some(dir.path()), &args).await;
        assert_eq!(request["v"], 4, "{request}");
        assert_eq!(request["receipt"]["version"], 2);
        assert!(request["receipt"]["candidate"].is_null(), "{request}");
        assert!(request["receipt"]["scope_key"].is_null() && request["receipt"]["review_round"].is_null());
    }
}

/// sbot can't know the project's history: it sends a passed receipt with a check that failed before the change, and
/// the app holds that check against its setup check.
#[tokio::test]
async fn a_passed_receipt_with_a_check_that_failed_before_is_sent_for_the_app_to_hold_against_the_setup_check() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("tests.log"), "3 passing, 1 failing").unwrap();
    std::fs::write(dir.path().join("review.md"), "Nothing must change.").unwrap();
    let receipt = serde_json::json!({
        "version": 2, "stage": "review_change", "verdict": "passed", "specs": [],
        "checks": [{"name": "tests", "command": "npm test", "exit_code": 1, "status": "failed_before",
                    "reason": "Fails as before: keeps the zero in small cents.", "evidence": ["tests.log"]},
                   {"name": "review", "status": "passed", "evidence": ["review.md"]}],
        "coverage": []
    });
    std::fs::write(dir.path().join("receipt.json"), receipt.to_string()).unwrap();
    let args = ["result", "--receipt", "receipt.json", "--file", "tests.log", "--file", "review.md"];
    let request = sent(Some(dir.path()), &args).await;
    assert_eq!(request["v"], 4, "{request}");
    assert_eq!(request["receipt"]["verdict"], "passed");
    assert_eq!(request["receipt"]["checks"][0]["status"], "failed_before");
}

/// A passed receipt may rest on a new test that fails as expected: sbot sends it, and the app holds it against the
/// step's proof rule. One without the test's output is refused before it is sent, as the app would refuse it.
#[tokio::test]
async fn a_passed_receipt_resting_on_a_test_that_fails_as_expected_is_sent_and_one_without_its_output_is_not() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("new-test.log"), "1 failing: keeps the zero in small cents").unwrap();
    let check = serde_json::json!({"name": "new test", "command": "npm test -- price.test.js", "exit_code": 1,
                                   "status": "failed_as_expected", "reason": "Shows 1.5 instead of 1.50.",
                                   "evidence": ["new-test.log"]});
    let receipt = |check: &serde_json::Value| {
        serde_json::json!({"version": 2, "stage": "implement_change", "verdict": "passed", "specs": [],
                           "checks": [check], "coverage": []})
    };
    std::fs::write(dir.path().join("receipt.json"), receipt(&check).to_string()).unwrap();
    let args = ["result", "--receipt", "receipt.json", "--file", "new-test.log"];
    let request = sent(Some(dir.path()), &args).await;
    assert_eq!(request["v"], 4, "{request}");
    assert_eq!(request["receipt"]["verdict"], "passed");
    assert_eq!(request["receipt"]["checks"][0]["status"], "failed_as_expected");

    let mut unshown = check;
    unshown["evidence"] = serde_json::json!(["https://ci.example.com/run/1"]);
    std::fs::write(dir.path().join("receipt.json"), receipt(&unshown).to_string()).unwrap();
    let nowhere = Path::new("/nonexistent/bridge.sock");
    let (ok, _, stderr) =
        sbot_in(Some(dir.path()), &[], &["result", "--receipt", "receipt.json"], Some("w1:p1"), nowhere, Some("Done."))
            .await;
    assert!(!ok);
    assert!(stderr.contains("A failed_as_expected check needs the command that runs the test"), "{stderr}");
}

#[tokio::test]
async fn a_version_2_receipt_with_a_review_round_is_refused_before_it_is_sent() {
    let dir = tempfile::tempdir().unwrap();
    let receipt = serde_json::json!({
        "version": 2, "stage": "review_change", "verdict": "blocked", "scope_key": "batch:task", "review_round": 1,
        "specs": [], "checks": [], "coverage": []
    });
    std::fs::write(dir.path().join("receipt.json"), receipt.to_string()).unwrap();
    let nowhere = Path::new("/nonexistent/bridge.sock");
    let args = ["result", "--receipt", "receipt.json"];
    let (ok, _, stderr) = sbot_in(Some(dir.path()), &[], &args, Some("w1:p1"), nowhere, Some("Done.")).await;
    assert!(!ok);
    assert!(stderr.contains("Sonata records the review round."), "{stderr}");
}

#[tokio::test]
async fn result_sends_a_lesson_with_its_verdict_on_protocol_3() {
    let request = sent(None, &["result", "--verdict", "passed", "--lesson", "Format money with formatCents."]).await;
    assert_eq!(request["v"], 3);
    assert_eq!(request["verdict"], "passed");
    assert_eq!(request["lesson"], "Format money with formatCents.");
    let plain = sent(None, &["result", "--verdict", "passed"]).await;
    assert!(plain.get("lesson").is_none(), "{plain}");
}

/// sbot leaves the lesson's rules to the app, which knows the step and its round; it only makes sure an app that
/// would drop the lesson refuses it, also when the verdict comes from a version 1 receipt alone.
#[tokio::test]
async fn a_lesson_is_sent_as_written_on_the_protocol_of_a_verdict() {
    let dir = tempfile::tempdir().unwrap();
    let receipt = serde_json::json!({
        "version": 1, "stage": "review_change", "verdict": "blocked", "scope_key": "batch:task", "review_round": 2,
        "candidate": { "repository": "/repo", "worktree": "/repo/worktree", "branch": "feature", "base_sha": "a".repeat(40), "head_sha": "b".repeat(40), "dirty": false },
        "specs": [], "checks": [], "coverage": []
    });
    std::fs::write(dir.path().join("receipt.json"), receipt.to_string()).unwrap();
    let lesson = "  Check “/legacy” too.\n> Then push.  ";
    let request = sent(Some(dir.path()), &["result", "--receipt", "receipt.json", "--lesson", lesson]).await;
    assert_eq!(request["v"], 3, "{request}");
    assert_eq!(request["lesson"], lesson);
}

#[tokio::test]
async fn an_option_without_a_decision_is_a_usage_error() {
    let stderr = usage_error(&["result", "--option", "A"]).await;
    assert!(stderr.contains("required arguments were not provided") && stderr.contains("--decision"), "{stderr}");
}

#[tokio::test]
async fn an_unknown_verdict_word_is_a_usage_error() {
    let stderr = usage_error(&["result", "--verdict", "ok"]).await;
    assert!(stderr.contains("invalid value 'ok' for '--verdict"), "{stderr}");
    assert!(stderr.contains("passed, changes_needed, blocked, failed"), "{stderr}");
}

#[tokio::test]
async fn result_help_explains_verdicts_and_decisions() {
    let nowhere = Path::new("/nonexistent/bridge.sock");
    let (ok, stdout, stderr) = sbot(&["result", "--help"], None, nowhere, None).await;
    assert!(ok, "{stderr}");
    for text in [
        "--verdict <VERDICT>",
        "passed, changes_needed, blocked, failed",
        "--decision <TEXT>",
        "--option <TEXT>",
        "--lesson <TEXT>",
    ] {
        assert!(stdout.contains(text), "missing {text}: {stdout}");
    }
}

#[tokio::test]
async fn send_to_a_teammate_prints_where_it_was_queued() {
    let s = setup().await;
    let (ok, stdout, stderr) = sbot(&["send", "@writer"], Some("w1:p1"), &s.socket, Some("Draft, please.\n")).await;
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.starts_with("queued for @writer (message "), "{stdout}");
}

#[tokio::test]
async fn bots_lists_the_teammates() {
    let s = setup().await;
    let (ok, stdout, stderr) = sbot(&["bots"], Some("w1:p1"), &s.socket, None).await;
    assert!(ok, "stderr: {stderr}");
    assert_eq!(stdout.trim_end(), "@writer (Writer) · claude · offline — Writes drafts.");
}

#[tokio::test]
async fn relative_file_paths_are_sent_as_absolute_paths() {
    let s = setup().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.md"), "n").unwrap();
    let (ok, stdout, stderr) = sbot_in(
        Some(dir.path()),
        &[],
        &["reply", "--file", "notes.md"],
        Some("w1:p1"),
        &s.socket,
        Some("See attached."),
    )
    .await;
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.starts_with("sent to user (message "), "{stdout}");
    let sent = s.engine.user_thread(&s.bot_id).unwrap().into_iter().find(|m| m.body == "See attached.").unwrap();
    let expected = dir.path().canonicalize().unwrap().join("notes.md");
    assert_eq!(sent.attachments[0].path, expected.to_string_lossy());
}

#[tokio::test]
async fn an_unknown_recipient_is_explained() {
    let s = setup().await;
    let (ok, _, stderr) = sbot(&["send", "@nobody"], Some("w1:p1"), &s.socket, Some("hi")).await;
    assert!(!ok);
    assert!(stderr.contains("No bot named @nobody"), "{stderr}");
}

#[tokio::test]
async fn app_errors_exit_nonzero_with_the_message() {
    let s = setup().await;
    let (ok, _, stderr) = sbot(&["reply"], Some("w9:p9"), &s.socket, Some("hi")).await;
    assert!(!ok);
    assert!(stderr.contains("not a Sonata bot"), "{stderr}");
}

#[tokio::test]
async fn problem_prints_the_apps_fixed_answer_and_an_empty_one_is_refused() {
    let s = setup().await;
    let (ok, stdout, stderr) = sbot(&["problem", "`node` is not installed."], Some("w1:p1"), &s.socket, None).await;
    assert!(ok, "{stderr}");
    assert_eq!(
        stdout.trim_end(),
        "Recorded. Nobody will answer during this run; carry on if you can, or hand in blocked."
    );
    assert_eq!(s.engine.problems(None).unwrap()[0].text, "`node` is not installed.");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sbot"));
    cmd.args(["problem", " "]).env("HERDR_PANE_ID", "w1:p1").env("SBOT_SOCKET", &s.socket);
    let out = cmd.env_remove("CODEX_THREAD_ID").stdin(Stdio::null()).output().await.unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(3), "{stderr}");
    assert!(stderr.contains("The problem is empty."), "{stderr}");
}

#[tokio::test]
async fn empty_stdin_is_rejected_locally() {
    let s = setup().await;
    let (ok, _, stderr) = sbot(&["reply"], Some("w1:p1"), &s.socket, Some("  \n")).await;
    assert!(!ok);
    assert!(stderr.contains("the message is empty"), "{stderr}");
}

#[tokio::test]
async fn missing_socket_says_the_app_is_not_running() {
    let tmp = tempfile::tempdir().unwrap();
    let (ok, _, stderr) = sbot(&["reply"], Some("w1:p1"), &tmp.path().join("none.sock"), Some("hi")).await;
    assert!(!ok);
    assert!(stderr.contains("Sonata is not running"), "{stderr}");
}

#[tokio::test]
async fn missing_pane_id_is_reported() {
    let s = setup().await;
    let (ok, _, stderr) = sbot(&["reply"], None, &s.socket, None).await;
    assert!(!ok);
    assert!(stderr.contains("not running inside a Sonata bot"), "{stderr}");
}

fn saved_id(s: &Setup) -> Option<String> {
    s.engine.sessions_of(&s.bot_id).unwrap().into_iter().next().and_then(|session| session.provider_session_id)
}

#[tokio::test]
async fn the_codex_thread_id_reaches_the_app() {
    let s = setup_with(Provider::Codex).await;
    let id = "01a143db-8973-7a12-837a-0d8dc3e76759";
    let (ok, _, stderr) =
        sbot_in(None, &[("CODEX_THREAD_ID", id)], &["reply"], Some("w1:p1"), &s.socket, Some("done")).await;
    assert!(ok, "stderr: {stderr}");
    assert_eq!(saved_id(&s).as_deref(), Some(id));
}

#[tokio::test]
async fn a_blank_codex_thread_id_is_not_sent() {
    let s = setup_with(Provider::Codex).await;
    let (ok, _, stderr) =
        sbot_in(None, &[("CODEX_THREAD_ID", "  ")], &["reply"], Some("w1:p1"), &s.socket, Some("done")).await;
    assert!(ok, "stderr: {stderr}");
    assert_eq!(saved_id(&s), None);
}

#[tokio::test]
async fn bot_show_prints_the_bot() {
    let s = setup().await;
    s.engine.finish_setup(Some(s._tmp.path())).unwrap();
    let master = s.engine.master_bot().unwrap().expect("Master exists");
    s.engine.queue_user_message(&master.id, "hi").unwrap();
    s.engine.pump(&master.id).await;
    let (ok, stdout, stderr) = sbot(&["bot", "show", "@master"], Some("w1:p2"), &s.socket, None).await;
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.starts_with("@master (Master) · claude ·"), "{stdout}");
}

async fn setup_with_master() -> Setup {
    let s = setup().await;
    s.engine.finish_setup(Some(s._tmp.path())).unwrap();
    let master = s.engine.master_bot().unwrap().expect("Master exists");
    s.engine.queue_user_message(&master.id, "hi").unwrap();
    s.engine.pump(&master.id).await;
    s
}

#[tokio::test]
async fn skill_copy_prints_the_draft_path() {
    let s = setup_with_master().await;
    let (ok, stdout, stderr) = sbot(&["skill", "copy", "sonata-master"], Some("w1:p2"), &s.socket, None).await;
    assert!(ok, "stderr: {stderr}");
    let draft = s._tmp.path().join("bots/master/skill-drafts/session-1/sonata-master");
    assert_eq!(stdout.trim_end(), format!("draft at {}", draft.display()));
    assert!(draft.join("SKILL.md").is_file());
}

#[tokio::test]
async fn bot_create_prints_the_handle() {
    let s = setup_with_master().await;
    let args = ["bot", "create", "--name", "SEO", "--color", "#0ea5e9"];
    let (ok, stdout, stderr) = sbot(&args, Some("w1:p2"), &s.socket, Some("Does SEO.")).await;
    assert!(ok, "stderr: {stderr}");
    assert_eq!(stdout.trim_end(), "created @seo");
}

#[tokio::test]
async fn skills_end_with_the_drafts_folder() {
    let s = setup_with_master().await;
    let (ok, stdout, stderr) = sbot(&["skills"], Some("w1:p2"), &s.socket, None).await;
    assert!(ok, "stderr: {stderr}");
    let drafts = s._tmp.path().join("bots/master/skill-drafts/session-1");
    let last = stdout.trim_end().lines().last().unwrap().to_string();
    assert_eq!(last, format!("Drafts for this conversation go in {}/<name>/.", drafts.display()));
}

#[tokio::test]
async fn recreate_says_it_makes_again_what_the_user_deleted() {
    let nowhere = Path::new("/nonexistent/bridge.sock");
    let (ok, stdout, stderr) = sbot(&["bot", "create", "--help"], None, nowhere, None).await;
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.contains("Make again the bot this conversation created, after the user deleted it"), "{stdout}");
    let (ok, stdout, stderr) = sbot(&["skill", "add", "--help"], None, nowhere, None).await;
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.contains("Add again the skill this conversation added, after the user deleted it"), "{stdout}");
}

#[tokio::test]
async fn result_receipt_resolves_relative_evidence_and_records_engine_hashes() {
    let s = setup().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("spec.md"), "R1: Notes").unwrap();
    std::fs::write(dir.path().join("check.log"), "Tests pass").unwrap();
    let receipt = serde_json::json!({
        "version": 1, "stage": "review_change", "verdict": "passed",
        "scope_key": "batch:task", "review_round": 1,
        "candidate": { "repository": "/repo", "worktree": "/repo/worktree", "branch": "feature", "base_sha": "a".repeat(40), "head_sha": "b".repeat(40), "dirty": false },
        "specs": [{"id": "notes", "file": "spec.md"}],
        "checks": [{"name": "Tests", "command": "npm test", "exit_code": 0, "status": "passed", "evidence": ["check.log"]}],
        "coverage": [{"spec_id": "notes", "requirement_id": "R1", "status": "passed", "evidence": ["check.log"]}]
    });
    std::fs::write(dir.path().join("receipt.json"), receipt.to_string()).unwrap();
    let (ok, _, stderr) = sbot_in(
        Some(dir.path()),
        &[],
        &["result", "--receipt", "receipt.json", "--file", "spec.md", "--file", "check.log"],
        Some("w1:p1"),
        &s.socket,
        Some("Review complete"),
    )
    .await;
    assert!(ok, "{stderr}");
    let session = s.engine.sessions_of(&s.bot_id).unwrap().remove(0);
    let message =
        s.engine.session_messages(&session.id).unwrap().into_iter().find(|m| m.body == "Review complete").unwrap();
    assert_eq!(message.receipts.len(), 1);
    assert!(message.receipts[0].artifacts.iter().all(|a| a.attachment.sha256.as_ref().is_some_and(|h| h.len() == 64)));
}

#[tokio::test]
async fn orchestration_finish_receipt_survives_cli_retry() {
    let s = setup().await;
    let parent = s.engine.sessions_of(&s.bot_id).unwrap().remove(0);
    let request = s
        .engine
        .session_messages(&parent.id)
        .unwrap()
        .into_iter()
        .find(|m| m.sender == sonata_core::model::USER)
        .unwrap();
    let plan = serde_json::from_value(serde_json::json!({"title":"Batch","goal":"Verify","tasks":[{"key":"child","title":"Child","instructions":"Check","acceptance_criteria":["Checked"],"manual_start":true,"executor":{"kind":"bot","handle":"writer"}}]})).unwrap();
    let run = s.engine.start_orchestration(&parent.id, &request.id, "receipt-finish", plan).unwrap();
    s.engine.cancel_orchestration(&run.id, Some("child")).await.unwrap();
    let revision = s.engine.orchestration_view(&run.id).unwrap().run.revision.to_string();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("spec.md"), "R1: Verification").unwrap();
    let receipt = serde_json::json!({
        "version":1,"stage":"deliver_batch","verdict":"blocked",
        "candidate":{"repository":"/repo","worktree":"/repo/worktree","branch":"feature","base_sha":"a".repeat(40),"head_sha":"b".repeat(40),"dirty":false},
        "specs":[{"id":"notes","file":"spec.md"}],
        "checks":[{"name":"Child execution","status":"blocked","reason":"Child cancelled"}],
        "coverage":[{"spec_id":"notes","requirement_id":"R1","status":"blocked","reason":"Child cancelled"}]
    });
    std::fs::write(dir.path().join("receipt.json"), receipt.to_string()).unwrap();
    for _ in 0..2 {
        let (ok, _, error) = sbot_in(
            Some(dir.path()),
            &[],
            &[
                "orchestration",
                "finish",
                &run.id,
                "--revision",
                &revision,
                "--receipt",
                "receipt.json",
                "--file",
                "spec.md",
            ],
            Some("w1:p1"),
            &s.socket,
            Some("Blocked batch report"),
        )
        .await;
        assert!(ok, "{error}");
    }
    let messages = s.engine.session_messages(&parent.id).unwrap();
    let reports: Vec<_> = messages.iter().filter(|m| m.body == "Blocked batch report").collect();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].receipts.len(), 1);
    assert!(reports[0].receipts[0].artifacts[0].attachment.sha256.is_some());
}

#[tokio::test]
async fn nonmaster_catalog_reads_only_its_project_without_granting_master_commands() {
    use sonata_core::model::{Arrow, NewWorkflow, ProjectInput, Step, WorkflowDef, DONE};
    let s = setup().await;
    s.engine
        .create_workflow(NewWorkflow {
            name: "Dev: Review change".into(),
            when_to_use: "Review".into(),
            def: WorkflowDef {
                version: 1,
                start: Some("review_change".into()),
                start_pos: None,
                done_pos: None,
                steps: vec![Step {
                    instructions: "Private role text".into(),
                    arrows: vec![Arrow { to: DONE.into(), outcome: None }],
                    ..Step::bot("review_change", "Review", &s.bot_id)
                }],
            },
        })
        .unwrap();
    let other = s
        .engine
        .create_project(ProjectInput {
            name: "Other".into(),
            default_directory: Some(s._tmp.path().display().to_string()),
            default_provider: Provider::Codex,
        })
        .unwrap();
    s.engine
        .for_project(&other.id)
        .unwrap()
        .create_bot(NewBot {
            display_name: "Other project helper".into(),
            color: "#123456".into(),
            provider: Provider::Codex,
            model: Some("private-model".into()),
            effort: None,
            skill_ids: vec![],
            instructions: "Private".into(),
        })
        .unwrap();
    let (ok, output, error) = sbot(&["orchestration", "catalog"], Some("w1:p1"), &s.socket, None).await;
    assert!(ok, "{error}");
    let catalog: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(catalog["version"], 1);
    assert_eq!(catalog["bots"].as_array().unwrap().len(), 2);
    assert_eq!(catalog["workflows"][0]["name"], "Dev: Review change");
    assert_eq!(catalog["workflows"][0]["steps"][0]["bot_id"], s.bot_id);
    assert_eq!(catalog["workflows"][0]["steps"][0]["automatic_child_review"], false);
    assert!(!output.contains("private-model") && !output.contains("Private role text"));
    let (ok, _, error) = sbot(&["bot", "show", "writer"], Some("w1:p1"), &s.socket, None).await;
    assert!(!ok && error.contains("Only"), "Existing Master-only inspection remains restricted");
}

#[tokio::test]
async fn operation_lookup_and_start_recovery_survive_later_turns_without_reusing_changed_input() {
    let s = setup().await;
    let body = r#"{"title":"Recovery","goal":"Recover once","tasks":[{"key":"child","title":"Child","instructions":"Wait","acceptance_criteria":["Checked"],"executor":{"kind":"bot","handle":"writer"},"manual_start":true}]}"#;
    let (ok, output, error) =
        sbot(&["orchestration", "start", "--key", "durable"], Some("w1:p1"), &s.socket, Some(body)).await;
    assert!(ok, "{error}");
    let run: serde_json::Value = serde_json::from_str(&output).unwrap();
    let (ok, output, error) =
        sbot(&["orchestration", "lookup", "--key", "start:durable"], Some("w1:p1"), &s.socket, None).await;
    assert!(ok, "{error}");
    let lookup: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(lookup["applied"], true);
    assert_eq!(lookup["run"]["id"], run["id"]);
    let session = run["session_id"].as_str().unwrap();
    let later = s.engine.queue_user_message_to_session(session, "Resume the same operation", &[]).unwrap();
    let recovered =
        s.engine.start_orchestration(session, &later.id, "durable", serde_json::from_str(body).unwrap()).unwrap();
    assert_eq!(recovered.id, run["id"]);
    let changed = body.replace("Recover once", "Different work");
    assert!(s
        .engine
        .start_orchestration(session, &later.id, "durable", serde_json::from_str(&changed).unwrap())
        .is_err());
    let (ok, output, error) =
        sbot(&["orchestration", "lookup", "--key", "update:missing:never"], Some("w1:p1"), &s.socket, None).await;
    assert!(ok, "{error}");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&output).unwrap()["applied"], false);
}

#[tokio::test]
async fn application_refusals_have_a_distinct_exit_code_from_transport_failures() {
    let s = setup().await;
    let refused = Command::new(env!("CARGO_BIN_EXE_sbot"))
        .args(["orchestration", "show", "missing"])
        .env("HERDR_PANE_ID", "w1:p1")
        .env("SBOT_SOCKET", &s.socket)
        .env_remove("CODEX_THREAD_ID")
        .output()
        .await
        .unwrap();
    assert_eq!(refused.status.code(), Some(3));
    let transport = Command::new(env!("CARGO_BIN_EXE_sbot"))
        .args(["orchestration", "show", "missing"])
        .env("HERDR_PANE_ID", "w1:p1")
        .env("SBOT_SOCKET", s._tmp.path().join("absent.sock"))
        .env_remove("CODEX_THREAD_ID")
        .output()
        .await
        .unwrap();
    assert_eq!(transport.status.code(), Some(1));
}

/// Runs sbot in `dir` with `stdin` against a socket that answers `answer` like the app, and returns the request it
/// sent and what it printed.
async fn exchanged(dir: &Path, args: &[&str], stdin: &str, answer: &str) -> (serde_json::Value, String) {
    let tmp = tempfile::tempdir().unwrap();
    let socket = tmp.path().join("bridge.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let answer = format!("{answer}\n");
    let app = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut write) = stream.into_split();
        let mut line = String::new();
        tokio::io::BufReader::new(read).read_line(&mut line).await.unwrap();
        write.write_all(answer.as_bytes()).await.unwrap();
        line
    });
    let (ok, stdout, stderr) = sbot_in(Some(dir), &[], args, Some("w1:p1"), &socket, Some(stdin)).await;
    assert!(ok, "{stderr}");
    (serde_json::from_str(&app.await.unwrap()).unwrap(), stdout)
}

const PROPOSE: [&str; 8] =
    ["board", "propose", "--workflow", "Dev: Feature", "--title", "Export notes as CSV", "--why", "It needs a spec."];

#[tokio::test]
async fn board_propose_sends_the_request_from_stdin_with_its_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("mockup.png"), "png").unwrap();
    let args = [&PROPOSE[..], &["--file", "mockup.png"]].concat();
    let answer = r#"{"ok":true,"message_id":"m1","output":"The user sees your suggestion."}"#;
    let (request, stdout) = exchanged(dir.path(), &args, "Export the notes\nas CSV.\n", answer).await;
    assert_eq!(request["cmd"], "orchestration_propose");
    assert_eq!(request["v"], 4);
    assert_eq!(
        (&request["workflow"], &request["title"], &request["why"]),
        (
            &serde_json::json!("Dev: Feature"),
            &serde_json::json!("Export notes as CSV"),
            &serde_json::json!("It needs a spec.")
        )
    );
    assert_eq!(request["body"], "Export the notes\nas CSV.\n");
    let mockup = dir.path().canonicalize().unwrap().join("mockup.png");
    assert_eq!(request["files"], serde_json::json!([mockup.to_string_lossy()]));
    assert_eq!(stdout.trim_end(), "The user sees your suggestion.");
}

#[tokio::test]
async fn board_propose_may_suggest_how_much_review_the_task_needs() {
    let dir = tempfile::tempdir().unwrap();
    let answer = r#"{"ok":true,"message_id":"m1","output":"The user sees your suggestion."}"#;
    let (plain, _) = exchanged(dir.path(), &PROPOSE, "Export the notes.\n", answer).await;
    assert!(plain.get("review").is_none(), "{plain}");
    let args = [&PROPOSE[..], &["--review", "none"]].concat();
    let (request, _) = exchanged(dir.path(), &args, "Export the notes.\n", answer).await;
    assert_eq!((request["v"].as_u64(), request["review"].as_str()), (Some(4), Some("none")));
    let stderr = usage_error(&[&PROPOSE[..], &["--review", "three"]].concat()).await;
    assert!(stderr.contains("none") && stderr.contains("one"), "{stderr}");
}

#[tokio::test]
async fn board_propose_needs_a_request_on_stdin_and_every_flag() {
    let nowhere = Path::new("/nonexistent/bridge.sock");
    let (ok, _, stderr) = sbot(&PROPOSE, Some("w1:p1"), nowhere, Some(" \n")).await;
    assert!(!ok);
    assert!(stderr.contains("the message is empty"), "{stderr}");
    let stderr = usage_error(&PROPOSE[..6]).await;
    assert!(stderr.contains("--why"), "{stderr}");
    let (ok, help, stderr) = sbot(&["board", "propose", "--help"], None, nowhere, None).await;
    assert!(ok, "{stderr}");
    for text in ["--workflow <NAME>", "--title <TEXT>", "--why <TEXT>", "--review <DEPTH>", "--file <PATH>", "stdin"] {
        assert!(help.contains(text), "missing {text}: {help}");
    }
}

#[tokio::test]
async fn board_propose_shows_the_suggestion_to_the_user() {
    let s = setup().await;
    let step = sonata_core::model::Step {
        instructions: "Review it.".into(),
        arrows: vec![sonata_core::model::Arrow { to: sonata_core::model::DONE.into(), outcome: None }],
        ..sonata_core::model::Step::bot("review", "Review", &s.bot_id)
    };
    let def = sonata_core::model::WorkflowDef {
        version: sonata_core::model::WORKFLOW_FORMAT,
        start: Some("review".into()),
        steps: vec![step],
        start_pos: None,
        done_pos: None,
    };
    let review = sonata_core::model::NewWorkflow { name: "Review".into(), when_to_use: String::new(), def };
    s.engine.create_workflow(review).unwrap();
    let args = ["board", "propose", "--workflow", "Review", "--title", "Check the draft", "--why", "It is short."];
    let (ok, stdout, stderr) = sbot(&args, Some("w1:p1"), &s.socket, Some("Check the draft for typos.\n")).await;
    assert!(ok, "{stderr}");
    assert!(stdout.starts_with("The user sees your suggestion"), "{stdout}");
    let thread = s.engine.user_thread(&s.bot_id).unwrap();
    let card = thread.iter().find(|m| m.system_code.as_deref() == Some("delivery_proposal")).expect("a card");
    let params = card.system_params.clone().unwrap();
    assert_eq!(
        (params["title"].as_str(), params["request"].as_str()),
        (Some("Check the draft"), Some("Check the draft for typos."))
    );
}
#[tokio::test]
async fn quality_receipt_resolves_relative_evidence_and_records_engine_hashes() {
    let s = setup().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("spec.md"), "R1: Notes").unwrap();
    std::fs::write(dir.path().join("check.log"), "Tests pass").unwrap();
    let receipt = serde_json::json!({
        "version": 3, "stage":"review_change", "verdict":"passed",
        "quality": {
            "scenarios":[{"id":"run","surface":"runtime","status":"passed","expected":"ok","observed":"ok","journey":"start","logs":"ok","evidence":["check.log"]}],
            "findings":[{"id":"F1","severity":"suggestion","basis":"style","scenario":"labels","location":"list","consequence":"confusing","correction":"rename","evidence":["check.log"]}],
            "responses":[{"id":"F2","status":"resolved","reason":"fixed","scenario":"sort","regressions":"none","evidence":["check.log"]}]
        },
        "specs": [{"id": "notes", "file": "spec.md"}],
        "checks": [{"name": "Tests", "command": "npm test", "exit_code": 0, "status": "passed", "evidence": ["check.log"]}],
        "coverage": [{"spec_id": "notes", "requirement_id": "R1", "status": "passed", "evidence": ["check.log"]}]
    });
    std::fs::write(dir.path().join("receipt.json"), receipt.to_string()).unwrap();
    let (ok, _, stderr) = sbot_in(
        Some(dir.path()),
        &[],
        &["result", "--receipt", "receipt.json", "--file", "spec.md", "--file", "check.log"],
        Some("w1:p1"),
        &s.socket,
        Some("Review complete"),
    )
    .await;
    assert!(ok, "{stderr}");
    let session = s.engine.sessions_of(&s.bot_id).unwrap().remove(0);
    let message =
        s.engine.session_messages(&session.id).unwrap().into_iter().find(|m| m.body == "Review complete").unwrap();
    let q = message.receipts[0].report.quality.as_ref().unwrap();
    for file in [&q.responses[0].evidence[0], &q.findings[0].evidence[0], &q.scenarios[0].evidence[0]] {
        assert!(std::path::Path::new(file).is_absolute());
    }
    assert!(message.receipts[0].artifacts.iter().all(|a| a.attachment.sha256.as_ref().is_some_and(|h| h.len() == 64)));
}

#[tokio::test]
async fn quality_receipts_negotiate_protocol_five() {
    let dir = tempfile::tempdir().unwrap();
    let receipt = serde_json::json!({"version":3,"stage":"review_change","verdict":"blocked","specs":[],"checks":[],"coverage":[],"quality":{}});
    std::fs::write(dir.path().join("receipt.json"), receipt.to_string()).unwrap();
    let request = sent(Some(dir.path()), &["result", "--receipt", "receipt.json"]).await;
    assert_eq!(request["v"], 5);
    assert_eq!(request["receipt"]["version"], 3);
}
