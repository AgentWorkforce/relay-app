//! Bounded local-provider transport and capability regressions; no real CLI.

use super::tests::{collect, local_with};
use super::*;

#[test]
fn codex_empty_starts_and_repeated_completed_items_keep_one_complete_reply() {
    let (progress, seen) = collect();
    let mut reader = Reader::new(Provider::Codex);
    for (kind, id, text) in [
        ("item.started", "one", ""),
        ("item.updated", "one", "First."),
        ("item.completed", "one", "First."),
        ("item.started", "two", ""),
        ("item.updated", "two", "Second"),
        ("item.completed", "two", "Second."),
        ("item.completed", "two", ""),
        ("item.completed", "two", "Second."),
    ] {
        reader.line(
            &serde_json::json!({"type":kind,"item":{"type":"agent_message","id":id,"text":text}})
                .to_string(),
            &*progress,
        );
    }
    let streamed: String = seen
        .lock()
        .unwrap()
        .iter()
        .filter_map(|p| match p {
            Progress::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(streamed, "First.\n\nSecond.");
    assert_eq!(
        reader
            .finish(&Finished {
                success: true,
                stderr: String::new()
            })
            .unwrap(),
        streamed
    );
}

#[test]
fn codex_keeps_completed_corrections_but_does_not_accept_a_crashed_partial_run() {
    for success in [true, false] {
        let mut reader = Reader::new(Provider::Codex);
        for (kind, text) in [
            ("item.updated", "Old prefix"),
            ("item.completed", "Corrected answer"),
        ] {
            reader.line(&serde_json::json!({"type":kind,"item":{"type":"agent_message","id":"one","text":text}}).to_string(), &|_| {});
        }
        let result = reader.finish(&Finished {
            success,
            stderr: "process crashed".into(),
        });
        if success {
            assert_eq!(result.unwrap(), "Corrected answer");
        } else {
            assert_eq!(result.unwrap_err(), "process crashed");
        }
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake(dir: &Path, name: &str, body: &str) {
        let path = dir.join(name);
        std::fs::write(
            &path,
            format!("#!/bin/sh\nd=\"$(dirname \"$0\")\"\n{body}\n"),
        )
        .unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn shell(body: &str) -> tokio::process::Command {
        let mut command = tokio::process::Command::new("/bin/sh");
        command
            .args(["-c", body])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        own_group_tokio(&mut command);
        command
    }

    #[tokio::test]
    async fn stderr_is_drained_past_the_retained_prefix_before_stdout_closes() {
        let mut lines = String::new();
        let finished = run(
            shell("head -c 262144 /dev/zero >&2; printf 'ready\\n'"),
            None,
            Duration::from_secs(5),
            &AtomicBool::new(false),
            |line| lines.push_str(line),
        )
        .await
        .unwrap();
        assert!(finished.success);
        assert_eq!(finished.stderr.len(), STDERR_BYTES);
        assert_eq!(lines, "ready\n");
    }

    #[tokio::test]
    async fn excessive_stdout_stops_explicitly_instead_of_waiting_for_the_answer_timeout() {
        let body = format!("head -c {} /dev/zero; sleep 60", OUTPUT_BYTES + 1);
        let started = Instant::now();
        let result = run(
            shell(&body),
            None,
            Duration::from_secs(5),
            &AtomicBool::new(false),
            |_| {},
        )
        .await;
        assert!(matches!(result, Err(Stop::OutputLimit)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn exactly_the_stdout_budget_is_allowed_without_a_truncated_extra_byte() {
        let mut bytes = 0;
        let body = format!("head -c {OUTPUT_BYTES} /dev/zero");
        let result = run(
            shell(&body),
            None,
            Duration::from_secs(5),
            &AtomicBool::new(false),
            |line| bytes += line.len(),
        )
        .await
        .unwrap();
        assert!(result.success);
        assert_eq!(bytes as u64, OUTPUT_BYTES);
    }

    #[tokio::test]
    async fn concurrent_availability_shares_a_probe_and_a_new_configuration_does_not() {
        let dir = tempfile::tempdir().unwrap();
        fake(
            dir.path(),
            "claude",
            r#"if [ "$1" = auth ]; then echo x >> "$d/checks"; sleep 0.1; printf '%s\n' '{"loggedIn":true}'; exit; fi
echo '--output-format --verbose --include-partial-messages --tools --permission-mode --strict-mcp-config --no-session-persistence --disable-slash-commands --settings'"#,
        );
        let local = local_with(dir.path(), &[]);
        let mut calls = Vec::new();
        for _ in 0..8 {
            let local = local.clone();
            calls.push(tokio::spawn(async move { local.availability().await }));
        }
        for call in calls {
            assert!(call.await.unwrap().chosen().is_some());
        }
        let checks = || {
            std::fs::read_to_string(dir.path().join("checks"))
                .unwrap()
                .lines()
                .count()
        };
        assert_eq!(checks(), 1);
        local.forget(Provider::Claude);
        assert!(local.availability().await.chosen().is_some());
        assert_eq!(checks(), 2);
        // A distinct configured Local never inherits this instance's probe.
        assert!(
            local_with(dir.path(), &[("CLAUDE_CONFIG_DIR", "another-profile")])
                .availability()
                .await
                .chosen()
                .is_some()
        );
        assert_eq!(checks(), 3);
    }

    #[tokio::test]
    async fn codex_must_report_every_effective_disabled_feature_before_it_is_offered() {
        for bad in [None, Some("missing"), Some("true")] {
            let dir = tempfile::tempdir().unwrap();
            let rows: String = CODEX_DISABLED_FEATURES
                .iter()
                .filter(|key| bad != Some("missing") || **key != "hooks")
                .map(|key| {
                    format!(
                        "{key} under development {}\n",
                        if bad == Some("true") && *key == "hooks" {
                            "true"
                        } else {
                            "false"
                        }
                    )
                })
                .collect();
            fake(
                dir.path(),
                "codex",
                &format!(
                    r#"if [ "$1" = login ]; then exit 0; fi
if [ "$1 $2" = 'exec --help' ]; then echo '--json --sandbox --skip-git-repo-check --ephemeral --color --cd -c, --config'; exit; fi
if [ "$1" = -c ]; then printf '%s\n' "$@" > "$d/feature-args"; printf '%s' '{rows}'; exit; fi
exit 9"#
                ),
            );
            let status = local_with(dir.path(), &[]).availability().await.providers[1].clone();
            assert_eq!(status.usable, bad.is_none());
            if bad.is_some() {
                assert!(status.reason.unwrap().contains("hooks"));
            }
            let args = std::fs::read_to_string(dir.path().join("feature-args")).unwrap();
            for config in codex_feature_overrides() {
                assert!(args.lines().any(|arg| arg == config));
            }
            assert!(args.ends_with("features\nlist\n"));
        }
    }

    #[tokio::test]
    async fn codex_without_the_config_option_is_not_offered_or_asked() {
        let dir = tempfile::tempdir().unwrap();
        fake(dir.path(), "codex", "if [ \"$1\" = login ]; then exit 0; fi\necho '--json --sandbox --skip-git-repo-check --ephemeral --color --cd'");
        let status = local_with(dir.path(), &[]).availability().await.providers[1].clone();
        assert!(!status.usable);
        assert!(status.reason.unwrap().contains("-c"));
    }
}
