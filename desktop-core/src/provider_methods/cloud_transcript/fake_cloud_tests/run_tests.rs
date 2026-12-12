//! Skip's Claude Code and Codex runs, as fake command lines that keep the
//! prompt they read: given what a fake Cloud answered, neither run reads
//! anything of the session.

use super::*;
use crate::skip_panel::local::{Local, Progress, Provider, PREFERENCE_KEY};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;

const CLAUDE: &str = r#"if [ "$1" = --help ]; then echo '  -p, --print  --output-format <f>  --verbose  --include-partial-messages  --tools <t...>  --permission-mode <m>  --strict-mcp-config  --no-session-persistence  --disable-slash-commands  --settings <s>'; exit 0; fi
if [ "$1" = auth ]; then printf '%s\n' '{"loggedIn": true}'; exit 0; fi
cat > "$d/prompt"
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"Nothing to say."}'"#;

const CODEX: &str = r#"if [ "$1" = -c ]; then printf '%s\n' 'shell_tool stable false' 'unified_exec under development false' 'apps experimental false' 'plugins experimental false' 'hooks under development false' 'memories under development false'; exit 0; fi
if [ "$1 $2" = "exec --help" ]; then echo '  --json  -s, --sandbox <MODE>  --skip-git-repo-check  --ephemeral  --color <C>  -C, --cd <DIR>  -c, --config <k=v>'; exit 0; fi
if [ "$1" = login ]; then exit 0; fi
cat > "$d/prompt"
printf '%s\n' '{"type":"item.completed","item":{"id":"i","type":"agent_message","text":"Nothing to say."}}' '{"type":"turn.completed","usage":{}}'"#;

/// The prompt `provider`'s fake run read for `context`.
async fn read_by(provider: Provider, context: &CloudSessionContext) -> String {
    let dir = tempfile::tempdir().unwrap();
    for (name, body) in [("claude", CLAUDE), ("codex", CODEX)] {
        let path = dir.path().join(name);
        std::fs::write(
            &path,
            format!("#!/bin/sh\nd=\"$(dirname \"$0\")\"\n{body}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let env = BTreeMap::from([
        ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        (
            "RELAY_DESKTOP_CLAUDE".to_string(),
            dir.path().join("claude").display().to_string(),
        ),
        (
            "RELAY_DESKTOP_CODEX".to_string(),
            dir.path().join("codex").display().to_string(),
        ),
        (PREFERENCE_KEY.to_string(), provider.id().to_string()),
    ]);
    let local = Local::new(env, dir.path(), dir.path());
    let status = local.availability().await.chosen().unwrap().clone();
    assert_eq!(status.provider, provider);
    let progress = |_: Progress| {};
    let turns = with_cloud(&turns(), context);
    local
        .ask(&status, &turns, &AtomicBool::new(false), &progress)
        .await
        .unwrap();
    let read = std::fs::read_to_string(dir.path().join("prompt")).unwrap();
    assert_eq!(read, prompt(&turns));
    read
}

#[tokio::test]
async fn neither_claude_nor_codex_reads_the_session_whatever_cloud_answered() {
    for (case, answer, _) in cases() {
        let context = assistant_context(&FakeCloud::answering(answer), SESSION).await;
        for provider in [Provider::Claude, Provider::Codex] {
            let read = read_by(provider, &context).await;
            assert_nothing_of_the_session(&format!("{case} ({})", provider.id()), &read);
            assert!(read.contains(CLOUD_WITHHELD), "{case}");
            assert!(read.contains("Publication: unknown."), "{case}");
        }
    }
}
