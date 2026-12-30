//! Exercise the actual pinned Claude adapter; a hand-made Retry would miss its
//! ambiguous exit-zero classifications. This fake never executes a program.
use super::*;
use agent_relay_node::relay::claude::{
    send_to_cloud_with, ClaudeConfig, CommandRunner, RunOutcome,
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

const SESSION: &str = "cse_01AbCdEfGhIjKlMnOpQrStUv";

struct LostReceiptRunner {
    program: PathBuf,
    stdout: &'static [u8],
    submissions: AtomicUsize,
}

impl CommandRunner for LostReceiptRunner {
    fn run(
        &self,
        program: &Path,
        arguments: &[String],
        input: &[u8],
        _timeout: Duration,
    ) -> RunOutcome {
        assert_eq!(program, self.program);
        if arguments == ["--help"] {
            assert!(input.is_empty());
            return RunOutcome::Exited {
                code: 0,
                stdout: b"--cloud <id>\n--output-format <format>\n".to_vec(),
                stderr: vec![],
            };
        }
        assert_eq!(
            arguments,
            ["--print", "--cloud", SESSION, "--output-format", "json"]
        );
        assert!(input.starts_with(b"[Agent Relay native tool completion]"));
        // Models a child that received the entire completion turn and exited,
        // but whose acceptance response was absent/unrecognized/truncated.
        self.submissions.fetch_add(1, Ordering::SeqCst);
        RunOutcome::Exited {
            code: 0,
            stdout: self.stdout.to_vec(),
            stderr: vec![],
        }
    }
}

#[test]
fn pinned_adapter_ambiguous_exit_zero_never_repeats_notice_or_original_relay_send() {
    for stdout in [
        b"".as_slice(),
        b"Provider response format was not recognized".as_slice(),
        b"{\"ok\":true,\"session_id\":".as_slice(),
    ] {
        let root = tempfile::tempdir().unwrap();
        let journal = Journal::open(root.path()).unwrap();
        prepared(&journal, 1);
        let attempt = journal.begin_notice([1; 32], START + 3).unwrap();
        let config = ClaudeConfig {
            home: root.path().join("unused-claude-config"),
            executable: Some(root.path().join("fake-claude-never-executed")),
            app_sessions: None,
            dirs: Default::default(),
        };
        let runner = LostReceiptRunner {
            program: config.executable.clone().unwrap(),
            stdout,
            submissions: AtomicUsize::new(0),
        };
        let classified = send_to_cloud_with(&config, &runner, SESSION, attempt.text());
        // This verifies the bug's real adapter seam. If Core changes its
        // contract, this test must be reconsidered rather than silently faked.
        assert!(matches!(classified, InjectOutcome::Retry(_)));
        journal
            .settle_notice(attempt, &classified, START + 4)
            .unwrap();
        assert!(matches!(
            journal.begin_notice([1; 32], START + 5),
            Err(Error::State)
        ));
        assert!(matches!(
            journal.begin_notice([1; 32], START + 60_000),
            Err(Error::State)
        ));
        assert_eq!(runner.submissions.load(Ordering::SeqCst), 1);
        assert_eq!(
            journal.begin_dispatch([1; 32], &witness(1), START + 5),
            Err(Error::State)
        );
        let status = journal.status([1; 32], &scope(), START + 5).unwrap();
        assert_eq!(status["notice"]["state"], "in_doubt");
        assert_eq!(status["result"], result(1));
        drop(journal);
        let journal = Journal::open(root.path()).unwrap();
        assert!(matches!(
            journal.begin_notice([1; 32], START + 60_001),
            Err(Error::State)
        ));
        assert_eq!(
            journal.begin_dispatch([1; 32], &witness(1), START + 60_001),
            Err(Error::State)
        );
        assert_eq!(runner.submissions.load(Ordering::SeqCst), 1);
        assert_eq!(
            journal.status([1; 32], &scope(), START + 60_001).unwrap()["result"],
            result(1)
        );
    }
}
