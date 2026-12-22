//! Skip's own-provider runs, against fake `claude` and `codex` command
//! lines: no real command line or network is ever used.

use super::*;
use std::path::Path;

pub(super) fn local_with(dir: &Path, extra: &[(&str, &str)]) -> Local {
    let mut env = BTreeMap::from([
        ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        (
            "RELAY_DESKTOP_CLAUDE".to_string(),
            dir.join("claude").display().to_string(),
        ),
        (
            "RELAY_DESKTOP_CODEX".to_string(),
            dir.join("codex").display().to_string(),
        ),
    ]);
    for (key, value) in extra {
        env.insert(key.to_string(), value.to_string());
    }
    Local::new(env, dir, dir)
}

pub(super) fn turns() -> Vec<(String, String)> {
    vec![
        ("user".into(), "Page: Sessions\n---\n- fix-ci\n---".into()),
        ("assistant".into(), "One session.".into()),
        ("user".into(), "Who is stuck?".into()),
    ]
}

pub(super) fn collect() -> (OnProgress, Arc<Mutex<Vec<Progress>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    (Arc::new(move |p| kept.lock().unwrap().push(p)), seen)
}

#[test]
fn the_prompt_is_the_brief_then_the_conversation_in_order() {
    let prompt = prompt(&turns());
    assert!(prompt.starts_with(BRIEF));
    let person = prompt.find("=== Person ===\nPage: Sessions").unwrap();
    let skip = prompt.find("=== Orchestrator ===\nOne session.").unwrap();
    let question = prompt.find("=== Person ===\nWho is stuck?").unwrap();
    assert!(person < skip && skip < question);
    assert!(prompt.ends_with("=== Orchestrator ===\n"));
}

#[test]
fn a_run_inherits_no_agent_relay_variables_or_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let local = local_with(
        dir.path(),
        &[
            ("AGENT_RELAY_WORKSPACE_KEY", "rk_live"),
            ("RELAY_API_KEY", "rk_other"),
            ("relay_agent_token", "t"),
            ("CLOUD_API_ACCESS_TOKEN", "a"),
            ("CLOUD_API_REFRESH_TOKEN", "r"),
            ("HOME", "/home/me"),
            ("ANTHROPIC_API_KEY", "the person's own"),
            ("CODEX_HOME", "/home/me/.codex"),
        ],
    );
    let env = local.child_env();
    for gone in [
        "AGENT_RELAY_WORKSPACE_KEY",
        "RELAY_API_KEY",
        "relay_agent_token",
        "RELAY_DESKTOP_CLAUDE",
        "CLOUD_API_ACCESS_TOKEN",
        "CLOUD_API_REFRESH_TOKEN",
    ] {
        assert!(!env.contains_key(gone), "{gone} was passed on");
    }
    for kept in ["PATH", "HOME", "ANTHROPIC_API_KEY", "CODEX_HOME"] {
        assert!(env.contains_key(kept), "{kept} was dropped");
    }
}

#[test]
fn the_runs_answer_only() {
    let work = Path::new("/work");
    let claude = Provider::Claude.ask_args(work);
    let pair = |args: &[String], flag: &str, value: &str| {
        args.windows(2).any(|w| w[0] == flag && w[1] == value)
    };
    assert_eq!(claude[0], "-p");
    assert!(pair(&claude, "--tools", ""));
    assert!(pair(&claude, "--permission-mode", "plan"));
    assert!(pair(&claude, "--output-format", "stream-json"));
    assert!(pair(&claude, "--settings", r#"{"disableAllHooks":true}"#));
    assert!(claude.contains(&"--strict-mcp-config".to_string()));
    assert!(claude.contains(&"--no-session-persistence".to_string()));
    let codex = Provider::Codex.ask_args(work);
    assert_eq!(&codex[..2], ["exec", "--json"]);
    assert!(pair(&codex, "--sandbox", "read-only"));
    assert!(pair(&codex, "-c", "features.shell_tool=false"));
    assert!(pair(&codex, "-c", "mcp_servers={}"));
    assert!(pair(&codex, "--cd", "/work"));
    assert_eq!(codex.last().unwrap(), "-");
}

#[test]
fn claude_streams_its_text_and_ends_with_its_result() {
    let (progress, seen) = collect();
    let mut reader = Reader::new(Provider::Claude);
    for line in [
        r#"{"type":"system","subtype":"init"}"#,
        r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hm"}}}"#,
        r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"fix-ci "}}}"#,
        r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"is stuck."}}}"#,
        r#"{"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"text","text":"fix-ci is stuck."}]}}"#,
        "not json",
        r#"{"type":"result","subtype":"success","is_error":false,"result":"fix-ci is stuck."}"#,
    ] {
        reader.line(line, &*progress);
    }
    let finished = Finished {
        success: true,
        stderr: String::new(),
    };
    assert_eq!(reader.finish(&finished).unwrap(), "fix-ci is stuck.");
    assert_eq!(
        *seen.lock().unwrap(),
        [
            Progress::Text("fix-ci ".into()),
            Progress::Text("is stuck.".into())
        ]
    );

    // A Claude Code that writes no parts still tells its text once.
    let (progress, seen) = collect();
    let mut whole = Reader::new(Provider::Claude);
    whole.line(r#"{"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"text","text":"All good."}]}}"#, &*progress);
    whole.line(
        r#"{"type":"result","subtype":"success","is_error":false,"result":"All good."}"#,
        &*progress,
    );
    assert_eq!(whole.finish(&finished).unwrap(), "All good.");
    assert_eq!(*seen.lock().unwrap(), [Progress::Text("All good.".into())]);
}

#[test]
fn claude_s_errors_are_its_own_words() {
    let finished = Finished {
        success: false,
        stderr: "boom".into(),
    };
    let mut failed = Reader::new(Provider::Claude);
    failed.line(r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}"#, &|_| {});
    assert_eq!(
        failed.finish(&finished).unwrap_err(),
        "Not logged in · Please run /login"
    );
    let mut silent = Reader::new(Provider::Claude);
    assert_eq!(silent.finish(&finished).unwrap_err(), "boom");
    let mut empty = Reader::new(Provider::Claude);
    let quiet = Finished {
        success: false,
        stderr: String::new(),
    };
    assert_eq!(
        empty.finish(&quiet).unwrap_err(),
        "it stopped without answering."
    );
}

#[test]
fn codex_keeps_each_streamed_message_in_its_final_answer() {
    let (progress, seen) = collect();
    let mut reader = Reader::new(Provider::Codex);
    for line in [
        r#"{"type":"thread.started","thread_id":"t"}"#,
        r#"{"type":"item.completed","item":{"id":"item_0","type":"error","message":"Model metadata not found."}}"#,
        r#"{"type":"turn.started"}"#,
        r#"{"type":"item.started","item":{"id":"item_1","type":"agent_message","text":"Look"}}"#,
        r#"{"type":"item.updated","item":{"id":"item_1","type":"agent_message","text":"Looking."}}"#,
        r#"{"type":"item.completed","item":{"id":"item_1","type":"agent_message","text":"Looking."}}"#,
        r#"{"type":"item.started","item":{"id":"item_2","type":"command_execution","command":"ls"}}"#,
        r#"{"type":"item.completed","item":{"id":"item_3","type":"agent_message","text":"fix-ci is stuck."}}"#,
        r#"{"type":"turn.completed","usage":{}}"#,
    ] {
        reader.line(line, &*progress);
    }
    let finished = Finished {
        success: true,
        stderr: String::new(),
    };
    assert_eq!(
        reader.finish(&finished).unwrap(),
        "Looking.\n\nfix-ci is stuck."
    );
    assert_eq!(
        *seen.lock().unwrap(),
        [
            Progress::Text("Look".into()),
            Progress::Text("ing.".into()),
            Progress::Tool("ls".into()),
            Progress::Text("\n\n".into()),
            Progress::Text("fix-ci is stuck.".into()),
        ]
    );
}

#[test]
fn a_failed_codex_turn_says_why_without_its_json() {
    let mut reader = Reader::new(Provider::Codex);
    reader.line(
        r#"{"type":"error","message":"Reconnecting... 1/5"}"#,
        &|_| {},
    );
    reader.line(
        r#"{"type":"turn.failed","error":{"message":"{\"type\":\"error\",\"status\":400,\"error\":{\"message\":\"The model is not supported.\"}}"}}"#,
        &|_| {},
    );
    let finished = Finished {
        success: false,
        stderr: String::new(),
    };
    assert_eq!(
        reader.finish(&finished).unwrap_err(),
        "The model is not supported."
    );
    let mut errored = Reader::new(Provider::Codex);
    errored.line(
        r#"{"type":"error","message":"stream disconnected"}"#,
        &|_| {},
    );
    assert_eq!(
        errored.finish(&finished).unwrap_err(),
        "stream disconnected"
    );
}

#[test]
fn codex_can_be_asked_first() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        local_with(dir.path(), &[]).order(),
        [Provider::Claude, Provider::Codex]
    );
    let codex_first = local_with(dir.path(), &[(PREFERENCE_KEY, " Codex ")]);
    assert_eq!(codex_first.order(), [Provider::Codex, Provider::Claude]);
}

#[cfg(unix)]
mod processes {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A fake command line `name` in `dir` running `body` under `/bin/sh`.
    /// Emit JSON with fixed-format `printf`: `echo` can expand its escapes
    /// and turn one NDJSON record into several malformed lines.
    fn fake(dir: &Path, name: &str, body: &str) {
        let path = dir.join(name);
        std::fs::write(
            &path,
            format!("#!/bin/sh\nd=\"$(dirname \"$0\")\"\n{body}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    const CLAUDE_SIGNED_IN: &str = r#"if [ "$1" = --help ]; then echo '  -p, --print  --output-format <f>  --verbose  --include-partial-messages  --tools <t...>  --permission-mode <m>  --strict-mcp-config  --no-session-persistence  --disable-slash-commands  --settings <s>'; exit 0; fi
if [ "$1" = auth ]; then echo x >> "$d/checks"; printf '%s\n' '{"loggedIn": true, "authMethod": "claude.ai"}'; exit 0; fi"#;
    const CODEX_SIGNED_OUT: &str =
        r#"if [ "$1" = login ]; then echo 'Not logged in' >&2; exit 1; fi"#;
    const CODEX_SIGNED_IN: &str = r#"if [ "$1" = -c ]; then printf '%s\n' 'shell_tool stable false' 'unified_exec under development false' 'apps experimental false' 'plugins experimental false' 'hooks under development false' 'memories under development false'; exit 0; fi
if [ "$1 $2" = "exec --help" ]; then echo '  --json  -s, --sandbox <MODE>  --skip-git-repo-check  --ephemeral  --color <C>  -C, --cd <DIR>  -c, --config <k=v>'; exit 0; fi
if [ "$1" = login ]; then echo 'Logged in using ChatGPT' >&2; exit 0; fi"#;

    #[tokio::test]
    async fn a_provider_is_usable_only_installed_and_signed_in() {
        let dir = tempfile::tempdir().unwrap();
        let local = local_with(dir.path(), &[]);
        // Neither installed.
        let none = local.availability().await;
        assert!(none.chosen().is_none());
        assert!(none
            .unavailable()
            .unwrap()
            .message
            .contains("Claude Code isn't installed"));
        let state = none.state(true, false);
        assert!(!state.available && !state.enabled);
        assert_eq!(state.backend.as_deref(), Some(BACKEND));

        // Claude signed out (its own JSON says so), Codex signed out.
        let other = tempfile::tempdir().unwrap();
        fake(
            other.path(),
            "claude",
            r#"printf '%s\n' '{"loggedIn": false}'; exit 1"#,
        );
        fake(other.path(), "codex", CODEX_SIGNED_OUT);
        let out = local_with(other.path(), &[]).availability().await;
        assert!(out.chosen().is_none());
        let reasons: Vec<_> = out
            .providers
            .iter()
            .map(|s| s.reason.clone().unwrap())
            .collect();
        assert_eq!(
            reasons,
            [
                "Claude Code isn't signed in: run `claude auth login` in a terminal.",
                "Codex isn't signed in: run `codex login` in a terminal.",
            ]
        );

        // Claude signed in: it answers, and Codex first still falls to it.
        let ready = tempfile::tempdir().unwrap();
        fake(ready.path(), "claude", CLAUDE_SIGNED_IN);
        fake(ready.path(), "codex", CODEX_SIGNED_OUT);
        let local = local_with(ready.path(), &[(PREFERENCE_KEY, "codex")]);
        let state = local.availability().await.state(true, false);
        assert!(state.available && state.enabled);
        assert_eq!(state.provider.as_deref(), Some("claude"));
        assert!(!local.availability().await.state(false, false).enabled);

        // Codex signed in and asked first.
        let both = tempfile::tempdir().unwrap();
        fake(both.path(), "claude", CLAUDE_SIGNED_IN);
        fake(both.path(), "codex", CODEX_SIGNED_IN);
        let state = local_with(both.path(), &[(PREFERENCE_KEY, "codex")])
            .availability()
            .await
            .state(true, false);
        assert_eq!(state.provider.as_deref(), Some("codex"));
    }

    #[tokio::test]
    async fn an_older_command_line_without_the_answer_only_options_is_not_offered() {
        let dir = tempfile::tempdir().unwrap();
        // Signed in, but its help has no `--tools` or `--settings`.
        fake(
            dir.path(),
            "claude",
            r#"if [ "$1" = --help ]; then echo '  -p, --print  --output-format <f>  --verbose  --include-partial-messages  --toolsets  --permission-mode <m>  --strict-mcp-config  --no-session-persistence  --disable-slash-commands'; exit 0; fi
printf '%s\n' '{"loggedIn": true}'"#,
        );
        let status = local_with(dir.path(), &[]).availability().await;
        let claude = &status.providers[0];
        assert!(!claude.usable);
        assert_eq!(
            claude.reason.as_deref(),
            Some("Claude Code on this computer is too old for the Orchestrator (it has no --tools, --settings): update it.")
        );
        // A help that cannot be read is no better.
        let broken = tempfile::tempdir().unwrap();
        fake(
            broken.path(),
            "codex",
            r#"if [ "$1" = login ]; then exit 0; fi; exit 2"#,
        );
        let codex = local_with(broken.path(), &[])
            .availability()
            .await
            .providers[1]
            .clone();
        assert_eq!(
            codex.reason.as_deref(),
            Some("Codex's options could not be read here.")
        );
    }

    #[tokio::test]
    async fn a_check_is_reused_until_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        fake(dir.path(), "claude", CLAUDE_SIGNED_IN);
        let local = local_with(dir.path(), &[]);
        let checks = || {
            std::fs::read_to_string(dir.path().join("checks"))
                .unwrap()
                .lines()
                .count()
        };
        assert!(local.availability().await.chosen().is_some());
        assert!(local.availability().await.chosen().is_some());
        assert_eq!(checks(), 1);
        local.forget(Provider::Claude);
        local.availability().await;
        assert_eq!(checks(), 2);
    }

    #[tokio::test]
    async fn claude_answers_from_its_own_run_in_an_empty_folder() {
        let dir = tempfile::tempdir().unwrap();
        fake(
            dir.path(),
            "claude",
            &format!(
                r#"{CLAUDE_SIGNED_IN}
printf '%s\n' "$@" > "$d/args"; pwd > "$d/cwd"; env > "$d/env"; cat > "$d/prompt"
printf '%s\n' '{{"type":"stream_event","parent_tool_use_id":null,"event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"fix-ci "}}}}}}'
printf '%s\n' '{{"type":"stream_event","parent_tool_use_id":null,"event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"is stuck."}}}}}}'
printf '%s\n' '{{"type":"result","subtype":"success","is_error":false,"result":"fix-ci is stuck.\nSUGGESTIONS: Why?"}}'"#
            ),
        );
        let local = local_with(dir.path(), &[("AGENT_RELAY_WORKSPACE_KEY", "rk_live")]);
        let status = local.availability().await.chosen().unwrap().clone();
        let (progress, seen) = collect();
        let reply = local
            .ask(&status, &turns(), &AtomicBool::new(false), &*progress)
            .await
            .unwrap();
        assert_eq!(reply, "fix-ci is stuck.\nSUGGESTIONS: Why?");
        assert_eq!(
            *seen.lock().unwrap(),
            [
                Progress::Text("fix-ci ".into()),
                Progress::Text("is stuck.".into())
            ]
        );
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
        assert_eq!(read("prompt"), prompt(&turns()));
        let args: Vec<String> = read("args").lines().map(str::to_string).collect();
        assert_eq!(args, Provider::Claude.ask_args(&dir.path().join(WORK_DIR)));
        let cwd = std::fs::canonicalize(read("cwd").trim()).unwrap();
        assert_eq!(
            cwd,
            std::fs::canonicalize(dir.path().join(WORK_DIR)).unwrap()
        );
        assert!(!read("env").contains("rk_live"));
        assert!(!read("env").contains("RELAY_DESKTOP_CLAUDE"));
    }

    #[tokio::test]
    async fn codex_answers_from_its_own_run() {
        let dir = tempfile::tempdir().unwrap();
        fake(
            dir.path(),
            "codex",
            &format!(
                r#"{CODEX_SIGNED_IN}
printf '%s\n' "$@" > "$d/args"; cat > "$d/prompt"
printf '%s\n' '{{"type":"item.completed","item":{{"id":"item_1","type":"agent_message","text":"fix-ci is stuck."}}}}'
printf '%s\n' '{{"type":"turn.completed","usage":{{}}}}'"#
            ),
        );
        let local = local_with(dir.path(), &[]);
        let status = local.availability().await.chosen().unwrap().clone();
        assert_eq!(status.provider, Provider::Codex);
        let (progress, _) = collect();
        let reply = local
            .ask(&status, &turns(), &AtomicBool::new(false), &*progress)
            .await
            .unwrap();
        assert_eq!(reply, "fix-ci is stuck.");
        let args: Vec<String> = std::fs::read_to_string(dir.path().join("args"))
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        assert_eq!(args, Provider::Codex.ask_args(&dir.path().join(WORK_DIR)));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("prompt")).unwrap(),
            prompt(&turns())
        );
    }

    #[tokio::test]
    async fn a_failed_answer_says_why_and_checks_again() {
        let dir = tempfile::tempdir().unwrap();
        fake(
            dir.path(),
            "claude",
            &format!(
                r#"{CLAUDE_SIGNED_IN}
printf '%s\n' '{{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}}'; exit 1"#
            ),
        );
        let local = local_with(dir.path(), &[]);
        let status = local.availability().await.chosen().unwrap().clone();
        let (progress, _) = collect();
        let error = local
            .ask(&status, &turns(), &AtomicBool::new(false), &*progress)
            .await
            .unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::Internal);
        assert_eq!(
            error.message,
            "Claude Code couldn't answer: Not logged in · Please run /login"
        );
        local.availability().await;
        let checks = std::fs::read_to_string(dir.path().join("checks")).unwrap();
        assert_eq!(checks.lines().count(), 2, "the failure is checked again");
    }

    /// Waits for `pid` to be gone, or fails after a while.
    async fn gone(pid: i32) {
        for _ in 0..200 {
            if !agent_relay_node::platform::process::exists(pid) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("{pid} is still running");
    }

    #[tokio::test]
    async fn a_stop_ends_the_run_and_everything_it_started() {
        let dir = tempfile::tempdir().unwrap();
        fake(
            dir.path(),
            "claude",
            &format!(
                r#"{CLAUDE_SIGNED_IN}
sleep 60 & echo $! > "$d/child"
printf '%s\n' '{{"type":"stream_event","parent_tool_use_id":null,"event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"Hi"}}}}}}'
sleep 60"#
            ),
        );
        let local = local_with(dir.path(), &[]);
        let status = local.availability().await.chosen().unwrap().clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let (progress, seen) = collect();
        let asked = {
            let (local, cancel) = (local.clone(), cancel.clone());
            tokio::spawn(async move { local.ask(&status, &turns(), &cancel, &*progress).await })
        };
        while seen.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        cancel.store(true, Ordering::SeqCst);
        let error = tokio::time::timeout(Duration::from_secs(5), asked)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::Conflict);
        let child: i32 = std::fs::read_to_string(dir.path().join("child"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        gone(child).await;
    }

    /// A fake Claude Code that starts a child, writes one part, then waits.
    fn lingering(dir: &Path) {
        fake(
            dir,
            "claude",
            &format!(
                r#"{CLAUDE_SIGNED_IN}
sleep 60 & echo $! > "$d/child"
printf '%s\n' '{{"type":"stream_event","parent_tool_use_id":null,"event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"Hi"}}}}}}'
sleep 60"#
            ),
        );
    }

    async fn child_of(dir: &Path) -> i32 {
        let path = dir.join("child");
        for _ in 0..400 {
            if let Some(pid) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| text.trim().parse().ok())
            {
                return pid;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the run never started");
    }

    #[tokio::test]
    async fn the_app_s_cancel_or_its_connection_closing_ends_the_run() {
        use crate::contract::skip_panel::*;
        use crate::skip_panel::{answers, SkipPanel};
        let _turn = answers::tests::serial().await;
        let params = SkipAskParams {
            page: SkipPage {
                title: "Sessions".into(),
                text: "- fix-ci".into(),
            },
            turns: vec![],
            question: None,
            spoken: false,
        };
        for closes in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            lingering(dir.path());
            let panel = SkipPanel::new(dir.path(), Some("1".into()), local_with(dir.path(), &[]));
            assert_eq!(panel.state().await.provider.as_deref(), Some("claude"));
            let question = panel
                .ask_stream(answers::tests::by(Some(41)), &params)
                .await
                .unwrap();
            let child = child_of(dir.path()).await;
            assert!(agent_relay_node::platform::process::exists(child));
            if closes {
                answers::connection_closed(answers::tests::by(Some(41)));
            } else {
                answers::cancel(
                    answers::tests::by(Some(41)),
                    &SkipAskCancelParams { id: question.id },
                );
            }
            gone(child).await;
        }
        for _ in 0..400 {
            if answers::open_count() == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("questions are still open");
    }

    #[tokio::test]
    async fn spoken_turns_are_offered_only_with_a_ready_provider_and_the_panel_on() {
        use crate::skip_panel::voice::{LOCAL_TURNS, UNAVAILABLE};
        use crate::skip_panel::SkipPanel;
        let ready = tempfile::tempdir().unwrap();
        fake(ready.path(), "claude", CLAUDE_SIGNED_IN);
        let panel = SkipPanel::new(ready.path(), None, local_with(ready.path(), &[]));
        let state = panel.voice_state().await;
        // An older app still sees no call; a newer one may talk in turns.
        assert!(!state.available);
        assert_eq!(state.reason.as_deref(), Some(UNAVAILABLE));
        assert_eq!(state.mode.as_deref(), Some(LOCAL_TURNS));
        // The panel turned off: no turns.
        panel.set_enabled(false).await.unwrap();
        assert_eq!(panel.voice_state().await.mode, None);
        // Signed in but too old for an answer-only run: no turns.
        let old = tempfile::tempdir().unwrap();
        fake(old.path(), "claude", r#"if [ "$1" = --help ]; then echo '-p'; exit 0; fi
echo '{"loggedIn": true}'"#);
        let panel = SkipPanel::new(old.path(), None, local_with(old.path(), &[]));
        assert_eq!(panel.voice_state().await.mode, None);
    }

    #[tokio::test]
    async fn a_run_past_its_time_is_stopped() {
        let mut command = tokio::process::Command::new("/bin/sh");
        command
            .args(["-c", "sleep 60"])
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        own_group_tokio(&mut command);
        let started = Instant::now();
        let stopped = run(
            command,
            None,
            Duration::from_millis(200),
            &AtomicBool::new(false),
            |_| {},
        )
        .await;
        assert!(matches!(stopped, Err(Stop::TimedOut)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
