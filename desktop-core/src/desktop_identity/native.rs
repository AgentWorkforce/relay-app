//! Optional sync extension. Old Cloud routes reject unknown fields, so only
//! advertise native chat targets, and the native attestation key, after this
//! exact account generation opts in.
use super::DesktopIdentitySync;
use super::Identities;
use agent_relay_node::relay::{
    cloud_session::CloudAccount,
    store::{Registration, SessionKind, Target},
    workspace::Secret,
};
use serde_json::{json, Value};

#[derive(PartialEq)]
pub(super) struct Capability {
    account: CloudAccount,
    generation: u64,
    supported: bool,
    codex_active_sender: bool,
    provider_supported: bool,
    claude_attestation: bool,
    /// Cloud takes Claude proofs ahead of the call (`claude_attestation_handoff`),
    /// so the hook never rewrites a tool call's arguments.
    claude_handoff: bool,
    /// Cloud waits briefly for a proof handed off after its call left
    /// (`claude_attestation_async_handoff`), so the hook need not wait.
    claude_async_handoff: bool,
    claude_active_alias: bool,
    copilot_attestation: bool,
    cursor_attestation: bool,
    antigravity: bool,
    /// `native_alias_reply_v1`: Cloud keeps a renamed chat's original
    /// principal as its authority while the alias owns the native session.
    native_alias_reply: bool,
}
/// Which native session kinds Cloud accepts for this account generation.
#[derive(Clone, Copy, Default)]
pub(super) struct Support {
    pub(super) codex: bool,
    pub(super) codex_active_sender: bool,
    pub(super) providers: bool,
    /// Claude Code chats, whose calls carry this installation's proof.
    pub(super) claude: bool,
    pub(super) claude_active_alias: bool,
    pub(super) copilot: bool,
    /// Cursor chats, named by their conversation id.
    pub(super) cursor: bool,
    /// Antigravity chats whose calls reach the managed native MCP bridge.
    pub(super) antigravity: bool,
    /// A renamed Antigravity, Cursor, Pi, Grok or OpenCode chat may send as
    /// its alias. See [`NATIVE_ALIAS_REPLY_ENABLED`].
    pub(super) native_alias_reply: bool,
}

/// Desktop-only capability Cloud must advertise before a renamed
/// Antigravity, Cursor, Pi, Grok or OpenCode chat's alias row carries its
/// `native_session`.
const NATIVE_ALIAS_REPLY_CAPABILITY: &str = "native_alias_reply_v1";

/// Off until Cloud keeps a renamed chat's authority on its original
/// principal. Desktop cannot guarantee that alone: Cloud's
/// `linkedDesktop()` resolves the linked identity from whichever synced row
/// carries `native_session`, and that identity is the owner-approval
/// requester, the reader of approvals and owner questions, and the Connect
/// principal, and is what Cloud excludes from self-approval. Moving
/// `native_session` to the alias row would move all of that to the alias
/// and drop the original from the exclusions. Desktop computes none of it
/// itself. So even when Cloud advertises `native_alias_reply_v1` these
/// kinds keep main's row shape (one row, the original, owning the native
/// session). Turn this on only together with the Cloud change that keeps
/// the original principal as the authority (and both names in the
/// self-approval exclusions) when `native_alias_reply_v1` is advertised.
const NATIVE_ALIAS_REPLY_ENABLED: bool = false;
impl DesktopIdentitySync {
    pub(super) fn native_providers_supported(
        &self,
        account: &CloudAccount,
        generation: u64,
    ) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| {
                c.account == *account && c.generation == generation && c.provider_supported
            })
    }
    /// Cloud verifies Claude chat proofs and takes them ahead of the call
    /// (`claude_attestation_handoff`).
    pub(crate) fn claude_handoff_supported(&self, account: &CloudAccount, generation: u64) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| {
                c.account == *account
                    && c.generation == generation
                    && c.claude_attestation
                    && c.claude_handoff
            })
    }
    /// Cloud also waits for a proof handed off after its call
    /// (`claude_attestation_async_handoff`), for a login that declared it.
    pub(super) fn claude_async_handoff_supported(
        &self,
        account: &CloudAccount,
        generation: u64,
    ) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| {
                c.account == *account
                    && c.generation == generation
                    && c.claude_attestation
                    && c.claude_handoff
                    && c.claude_async_handoff
            })
    }
    fn claude_active_alias_supported(&self, account: &CloudAccount, generation: u64) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| {
                c.account == *account
                    && c.generation == generation
                    && c.claude_attestation
                    && c.claude_active_alias
            })
    }
    /// Cloud verifies Claude chat proofs (`claude_session_attestation`).
    pub(crate) fn claude_attestation_supported(
        &self,
        account: &CloudAccount,
        generation: u64,
    ) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| {
                c.account == *account && c.generation == generation && c.claude_attestation
            })
    }
    /// Cloud verifies Copilot chat proofs for this exact account generation.
    pub(crate) fn copilot_attestation_supported(
        &self,
        account: &CloudAccount,
        generation: u64,
    ) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| {
                c.account == *account && c.generation == generation && c.copilot_attestation
            })
    }
    /// Cloud verifies Cursor chat proofs for this exact account generation.
    pub(crate) fn cursor_attestation_supported(
        &self,
        account: &CloudAccount,
        generation: u64,
    ) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| {
                c.account == *account && c.generation == generation && c.cursor_attestation
            })
    }
    pub(crate) fn antigravity_supported(&self, account: &CloudAccount, generation: u64) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| c.account == *account && c.generation == generation && c.antigravity)
    }
    /// Cloud advertises `native_alias_reply_v1` for this account generation.
    pub(super) fn native_alias_reply_supported(
        &self,
        account: &CloudAccount,
        generation: u64,
    ) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| {
                c.account == *account && c.generation == generation && c.native_alias_reply
            })
    }
    pub(super) fn native_supported(&self, account: &CloudAccount, generation: u64) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| c.account == *account && c.generation == generation && c.supported)
    }
    fn codex_active_sender_supported(&self, account: &CloudAccount, generation: u64) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| {
                c.account == *account && c.generation == generation && c.codex_active_sender
            })
    }
    /// Whether a capability is recorded for this account generation.
    pub(super) fn capability_known(&self, account: &CloudAccount, generation: u64) -> bool {
        self.native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| c.account == *account && c.generation == generation)
    }
    /// Records what Cloud advertises; whether that changed what is known.
    pub(super) fn record_native_capability(
        &self,
        account: &CloudAccount,
        generation: u64,
        response: &Value,
    ) -> bool {
        let recorded = Some(Capability {
            account: account.clone(),
            generation,
            supported: response["capabilities"]["native_session_identity"].as_u64() == Some(1),
            codex_active_sender: response["capabilities"]["codex_active_sender"].as_u64()
                == Some(1),
            provider_supported: response["capabilities"]["provider_native_session_identity"]
                .as_u64()
                == Some(1),
            copilot_attestation: response["capabilities"]["copilot_session_attestation"].as_u64()
                == Some(1),
            claude_attestation: response["capabilities"]["claude_session_attestation"].as_u64()
                == Some(1),
            claude_handoff: response["capabilities"]["claude_attestation_handoff"].as_u64()
                == Some(1),
            claude_async_handoff: response["capabilities"]["claude_attestation_async_handoff"]
                .as_u64()
                == Some(1),
            claude_active_alias: response["capabilities"]["claude_active_alias"].as_u64()
                == Some(1),
            cursor_attestation: response["capabilities"]["cursor_session_attestation"].as_u64()
                == Some(1),
            antigravity: response["capabilities"]["antigravity_session_identity"].as_u64()
                == Some(1),
            native_alias_reply: response["capabilities"][NATIVE_ALIAS_REPLY_CAPABILITY].as_u64()
                == Some(1),
        });
        let mut capability = self
            .native_capability
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let changed = *capability != recorded;
        *capability = recorded;
        changed
    }
}
impl Identities {
    /// This installation's key for Cloud to verify proofs with, when it has one.
    fn attestation_registration(&self) -> Option<Value> {
        let key = self
            .account
            .as_ref()?
            .attestation_key
            .get(&self.config.app_data_dir)?;
        Some(key.registration())
    }

    /// The native kinds Cloud accepts for this account generation, and the
    /// attestation key it verifies Claude, Copilot and Cursor proofs with. Those chats
    /// are named only together with that key.
    pub(super) fn native_support(
        &self,
        account: &CloudAccount,
        generation: u64,
    ) -> (Support, Option<Value>) {
        let sync = &self.state;
        let copilot = sync.copilot_attestation_supported(account, generation);
        let cursor = sync.cursor_attestation_supported(account, generation);
        let key = (sync.claude_attestation_supported(account, generation) || copilot || cursor)
            .then(|| self.attestation_registration())
            .flatten();
        let support = Support {
            codex: sync.native_supported(account, generation),
            codex_active_sender: sync.codex_active_sender_supported(account, generation),
            providers: sync.native_providers_supported(account, generation),
            claude: key.is_some() && sync.claude_attestation_supported(account, generation),
            claude_active_alias: key.is_some()
                && sync.claude_active_alias_supported(account, generation),
            copilot: key.is_some() && copilot,
            cursor: key.is_some() && cursor && self.cursor_transport_attested(),
            antigravity: sync.antigravity_supported(account, generation),
            native_alias_reply: NATIVE_ALIAS_REPLY_ENABLED
                && sync.native_alias_reply_supported(account, generation),
        };
        (support, key)
    }

    /// Cursor's calls reach the hosted MCP through this build's helper,
    /// with the hooks that announce each chat's call: Cursor chats are
    /// named as such only while their calls are actually attested.
    #[cfg(not(windows))]
    fn cursor_transport_attested(&self) -> bool {
        self.account
            .as_ref()
            .and_then(|account| account.mcp_config.get())
            .is_some_and(|installer| installer.cursor_attested_transport())
    }

    /// Windows has no Cursor hooks, so Cursor's calls are never attested.
    #[cfg(windows)]
    fn cursor_transport_attested(&self) -> bool {
        false
    }

    /// Cloud verifies Claude chat proofs for the account signed in now and
    /// its current identity-sync generation. Signing and provider status
    /// both ask this, so a switched account or generation reads false until
    /// Cloud advertises the capability for it.
    pub fn claude_attestation_verified(&self) -> bool {
        let cloud = &self.plugins.cloud;
        cloud.account().is_some_and(|account| {
            self.state
                .claude_attestation_supported(&account, cloud.identity_sync_generation())
        })
    }

    /// Cloud takes this generation's Claude proofs ahead of the call
    /// (`claude_attestation_handoff`), not in the tool's arguments.
    pub fn claude_attestation_handoff(&self) -> bool {
        let cloud = &self.plugins.cloud;
        cloud.account().is_some_and(|account| {
            self.state
                .claude_handoff_supported(&account, cloud.identity_sync_generation())
        })
    }

    /// Copilot proofs are enabled only for the current account generation.
    pub fn copilot_attestation_verified(&self) -> bool {
        let cloud = &self.plugins.cloud;
        cloud.account().is_some_and(|account| {
            self.state
                .copilot_attestation_supported(&account, cloud.identity_sync_generation())
        })
    }

    /// Cursor proofs are enabled only for the current account generation.
    pub fn cursor_attestation_verified(&self) -> bool {
        let cloud = &self.plugins.cloud;
        cloud.account().is_some_and(|account| {
            self.state
                .cursor_attestation_supported(&account, cloud.identity_sync_generation())
        })
    }
    /// Cloud accepts Antigravity native IDs only for this account generation.
    pub fn antigravity_identity_verified(&self) -> bool {
        let cloud = &self.plugins.cloud;
        cloud.account().is_some_and(|account| {
            self.state
                .antigravity_supported(&account, cloud.identity_sync_generation())
        })
    }

    /// Records what Cloud's identity read advertises, and points provider
    /// setup's Claude status at [`Core::claude_attestation_verified`].
    pub(super) fn record_native_capability(
        &self,
        account: &CloudAccount,
        generation: u64,
        response: &Value,
    ) {
        let changed = self
            .state
            .record_native_capability(account, generation, response);
        if let (true, Some(account)) = (changed, &self.account) {
            account.native_capability_changed(&self.core);
        }
    }
}

/// The sync body with the installation's attestation key, when Cloud
/// verifies Claude proofs.
pub(super) fn with_attestation_key(mut body: Value, key: Option<&Value>) -> Value {
    if let Some(key) = key {
        body["attestation_key"] = key.clone();
    }
    body
}

pub(super) fn identities(
    registration: &Registration,
    own_token: &Secret,
    prefix: &str,
    support: Support,
) -> Vec<Value> {
    let current = sending_identity(registration, own_token, prefix, support);
    if let Some((alias, token)) = (registration.target.kind == SessionKind::Codex
        && support.codex_active_sender
        && current.get("native_session").is_some())
    .then(|| registration.alias_credential())
    .flatten()
    {
        let mut sender = row(&alias, &token, prefix);
        sender["native_session"] =
            json!({"kind": "codex_sender", "id": current["native_session"]["id"]});
        return vec![current, sender];
    }
    if active_alias(registration, support) && registration.alias.is_some() {
        // The original remains linkable. Exactly one row owns the native SID.
        vec![row(registration, own_token, prefix), current]
    } else {
        vec![current]
    }
}

/// A renamed chat sends as its alias, which then owns the native session.
/// Codex keeps its own `codex_sender` pair; Claude needs Cloud to bind its
/// proof to the alias credential; Copilot needs only its own capability.
/// The other native kinds also need `native_alias_reply_v1`, which
/// [`Identities::native_support`] never grants while
/// [`NATIVE_ALIAS_REPLY_ENABLED`] is off. Without it every sync emits the
/// shipped shape again, so the original gets its native session back after
/// a withdrawal.
fn active_alias(registration: &Registration, support: Support) -> bool {
    let reply = support.native_alias_reply;
    match registration.target.kind {
        SessionKind::ClaudeTerminal => support.claude && support.claude_active_alias,
        SessionKind::Copilot => support.copilot,
        SessionKind::CursorCli => reply && support.cursor,
        SessionKind::Antigravity => reply && support.antigravity,
        SessionKind::Pi
        | SessionKind::Grok
        | SessionKind::GrokOpen
        | SessionKind::OpenCode
        | SessionKind::OpenCodeOpen => reply && support.providers,
        _ => false,
    }
}

pub(super) fn sending_identity(
    registration: &Registration,
    own_token: &Secret,
    prefix: &str,
    support: Support,
) -> Value {
    let current = active_alias(registration, support)
        .then(|| registration.alias_credential())
        .flatten();
    let (sender, token) = current
        .as_ref()
        .map(|(sender, token)| (sender, token))
        .unwrap_or((registration, own_token));
    let mut identity = row(sender, token, prefix);
    attach(&mut identity, &registration.target, support);
    identity
}

fn row(sender: &Registration, token: &Secret, prefix: &str) -> Value {
    json!({"name":sender.name, "address":sender.direct_address(prefix),
        "agent_id":sender.agent_id, "token":token})
}

pub(super) fn attach(identity: &mut Value, target: &Target, support: Support) {
    // These native identifiers come from verified runtime records, never tool
    // arguments. OpenClaw agents and Hermes profiles are not chat identities.
    let kind = match target.kind {
        SessionKind::Codex if support.codex => Some("codex"),
        SessionKind::ClaudeTerminal if support.claude => Some("claude"),
        SessionKind::Copilot if support.copilot => Some("copilot"),
        SessionKind::CursorCli if support.cursor => Some("cursor"),
        SessionKind::Antigravity if support.antigravity => Some("antigravity"),
        SessionKind::Pi if support.providers => Some("pi"),
        SessionKind::Grok | SessionKind::GrokOpen if support.providers => Some("grok"),
        SessionKind::OpenCode | SessionKind::OpenCodeOpen if support.providers => Some("opencode"),
        _ => None,
    };
    if let Some(kind) = kind.filter(|_| target.is_valid()) {
        let id = if kind == "opencode" {
            target.id.clone()
        } else {
            target.id.to_ascii_lowercase()
        };
        identity["native_session"] = json!({"kind":kind, "id":id});
    }
    // A claude.ai/code session's hosted MCP names its container's session
    // id, so Cloud links it to this identity without a `join_relay`.
    if let Some(id) = agent_relay_node::relay::claude_web::web_session_id(target) {
        identity["web_session_id"] = json!(id);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn support(codex: bool, providers: bool) -> Support {
        Support {
            codex,
            codex_active_sender: false,
            providers,
            claude: false,
            claude_active_alias: false,
            copilot: false,
            cursor: false,
            antigravity: false,
            native_alias_reply: false,
        }
    }
    #[test]
    fn capability_never_crosses_account_origin_workspace_or_generation() {
        let sync = DesktopIdentitySync::default();
        let account = CloudAccount {
            site_url: "https://cloud.test".into(),
            workspace_id: "workspace".into(),
            user_id: Some("alice".into()),
        };
        sync.record_native_capability(
            &account,
            7,
            &json!({"capabilities":{"native_session_identity":1,"provider_native_session_identity":1,"copilot_session_attestation":1}}),
        );
        assert!(sync.native_supported(&account, 7));
        assert!(sync.native_providers_supported(&account, 7));
        assert!(sync.copilot_attestation_supported(&account, 7));
        assert!(!sync.native_supported(&account, 8));
        assert!(!sync.native_providers_supported(&account, 8));
        assert!(!sync.copilot_attestation_supported(&account, 8));
        for other in [
            CloudAccount {
                user_id: Some("bob".into()),
                ..account.clone()
            },
            CloudAccount {
                site_url: "https://other.test".into(),
                ..account.clone()
            },
            CloudAccount {
                workspace_id: "other".into(),
                ..account.clone()
            },
        ] {
            assert!(!sync.native_supported(&other, 7));
            assert!(!sync.native_providers_supported(&other, 7));
            assert!(!sync.copilot_attestation_supported(&other, 7));
        }
        assert!(!sync.claude_attestation_supported(&account, 7));
        sync.record_native_capability(
            &account,
            7,
            &json!({"capabilities":{"claude_session_attestation":1}}),
        );
        assert!(sync.claude_attestation_supported(&account, 7));
        // Without the handoff capability the hook keeps the in-argument proof.
        assert!(!sync.claude_handoff_supported(&account, 7));
        assert!(!sync.copilot_attestation_supported(&account, 7));
        assert!(!sync.claude_attestation_supported(&account, 8));
        assert!(!sync.native_supported(&account, 7));
        assert!(!sync.cursor_attestation_supported(&account, 7));
        sync.record_native_capability(
            &account,
            7,
            &json!({"capabilities":{"cursor_session_attestation":1}}),
        );
        assert!(sync.cursor_attestation_supported(&account, 7));
        assert!(!sync.claude_attestation_supported(&account, 7));
        assert!(!sync.copilot_attestation_supported(&account, 7));
        assert!(!sync.cursor_attestation_supported(&account, 8));
        sync.record_native_capability(&account, 7, &json!({"identities":[]}));
        assert!(!sync.cursor_attestation_supported(&account, 7));
        assert!(!sync.native_supported(&account, 7));
        assert!(!sync.native_providers_supported(&account, 7));
        assert!(!sync.claude_attestation_supported(&account, 7));
    }

    #[test]
    fn native_alias_reply_is_recorded_only_as_one_for_this_generation() {
        let sync = DesktopIdentitySync::default();
        let account = CloudAccount {
            site_url: "https://cloud.test".into(),
            workspace_id: "workspace".into(),
            user_id: Some("alice".into()),
        };
        for absent in [
            json!({"capabilities":{"antigravity_session_identity":1}}),
            json!({"capabilities":{"native_alias_reply_v1":false}}),
            json!({"capabilities":{"native_alias_reply_v1":0}}),
            json!({"capabilities":{"native_alias_reply_v1":"1"}}),
            json!({"identities":[]}),
        ] {
            sync.record_native_capability(&account, 7, &absent);
            assert!(!sync.native_alias_reply_supported(&account, 7), "{absent}");
        }
        sync.record_native_capability(
            &account,
            7,
            &json!({"capabilities":{"native_alias_reply_v1":1}}),
        );
        assert!(sync.native_alias_reply_supported(&account, 7));
        assert!(!sync.native_alias_reply_supported(&account, 8));
        let other = CloudAccount {
            user_id: Some("bob".into()),
            ..account.clone()
        };
        assert!(!sync.native_alias_reply_supported(&other, 7));
        // Withdrawn on the next read of the same generation.
        sync.record_native_capability(&account, 7, &json!({"capabilities":{}}));
        assert!(!sync.native_alias_reply_supported(&account, 7));
    }

    #[test]
    fn claude_chats_name_their_session_only_with_attestation_support() {
        let id = "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA";
        let claude = Target::new(SessionKind::ClaudeTerminal, id);
        let mut value = json!({});
        attach(&mut value, &claude, support(true, true));
        assert!(value.get("native_session").is_none());
        let with_claude = Support {
            claude: true,
            ..Support::default()
        };
        attach(&mut value, &claude, with_claude);
        assert_eq!(
            value["native_session"],
            json!({"kind":"claude","id":id.to_ascii_lowercase()})
        );
        for target in [
            Target::new(SessionKind::ClaudeTerminal, "not-a-session"),
            Target::new(SessionKind::ClaudeCloud, "session_01abc"),
            Target::new(SessionKind::Codex, id),
        ] {
            let mut value = json!({});
            attach(&mut value, &target, with_claude);
            assert!(value.get("native_session").is_none(), "{target:?}");
        }
    }
    #[test]
    fn only_verified_supported_native_targets_are_advertised_after_negotiation() {
        let target = Target::new(SessionKind::Codex, "00000000-0000-4000-8000-000000000001");
        let mut old = json!({"agent_id":"immutable"});
        attach(&mut old, &target, support(false, false));
        assert!(old.get("native_session").is_none());
        attach(&mut old, &target, support(true, false));
        assert_eq!(
            old["native_session"],
            json!({"kind":"codex","id":target.id.to_ascii_lowercase()})
        );
        for target in [
            Target::new(SessionKind::Codex, "unverified"),
            Target::new(SessionKind::Pi, &target.id),
            Target::new(SessionKind::ClaudeTerminal, &target.id),
        ] {
            let mut value = json!({});
            attach(&mut value, &target, support(true, false));
            assert!(value.get("native_session").is_none());
        }
    }

    #[test]
    fn claude_handoff_needs_both_capabilities_for_this_generation() {
        let sync = DesktopIdentitySync::default();
        let account = CloudAccount {
            site_url: "https://cloud.test".into(),
            workspace_id: "workspace".into(),
            user_id: Some("alice".into()),
        };
        sync.record_native_capability(
            &account,
            7,
            &json!({"capabilities":{"claude_attestation_handoff":1}}),
        );
        assert!(!sync.claude_handoff_supported(&account, 7));
        sync.record_native_capability(
            &account,
            7,
            &json!({"capabilities":{"claude_session_attestation":1,"claude_attestation_handoff":1}}),
        );
        assert!(sync.claude_handoff_supported(&account, 7));
        assert!(!sync.claude_handoff_supported(&account, 8));
        let other = CloudAccount {
            user_id: Some("bob".into()),
            ..account.clone()
        };
        assert!(!sync.claude_handoff_supported(&other, 7));
    }

    #[test]
    fn copilot_native_identity_requires_its_own_attestation_capability() {
        let target = Target::new(SessionKind::Copilot, "1069773c-0824-4fad-b7f9-d3dc3c4ed148");
        let mut identity = json!({});
        attach(&mut identity, &target, support(true, true));
        assert!(identity.get("native_session").is_none());
        attach(
            &mut identity,
            &target,
            Support {
                copilot: true,
                ..support(false, false)
            },
        );
        assert_eq!(
            identity["native_session"],
            json!({"kind":"copilot","id":target.id})
        );
    }

    #[test]
    fn cursor_native_identity_requires_its_own_attestation_capability() {
        let target = Target::new(
            SessionKind::CursorCli,
            "5e0a3d8c-1b2f-4c6d-9e7a-0f1b2c3d4e5f",
        );
        let mut identity = json!({});
        attach(
            &mut identity,
            &target,
            Support {
                copilot: true,
                claude: true,
                ..support(true, true)
            },
        );
        assert!(identity.get("native_session").is_none());
        attach(
            &mut identity,
            &target,
            Support {
                cursor: true,
                ..support(false, false)
            },
        );
        assert_eq!(
            identity["native_session"],
            json!({"kind":"cursor","id":target.id})
        );
    }

    #[test]
    fn provider_native_ids_need_separate_negotiation_and_verified_target_shapes() {
        let id = "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA";
        for (target_kind, native_kind) in [
            (SessionKind::Pi, "pi"),
            (SessionKind::Grok, "grok"),
            (SessionKind::GrokOpen, "grok"),
        ] {
            let target = Target::new(target_kind, id);
            let mut value = json!({});
            attach(&mut value, &target, support(true, false));
            assert!(value.get("native_session").is_none());
            attach(&mut value, &target, support(true, true));
            assert_eq!(
                value["native_session"],
                json!({"kind":native_kind,"id":id.to_ascii_lowercase()})
            );
            let mut invalid = json!({});
            attach(
                &mut invalid,
                &Target::new(target_kind, "model-supplied-name"),
                support(true, true),
            );
            assert!(invalid.get("native_session").is_none());
        }
        for kind in [SessionKind::OpenCode, SessionKind::OpenCodeOpen] {
            let target = Target::new(kind, "ses_AbCd1234");
            let mut value = json!({});
            attach(&mut value, &target, support(true, false));
            assert!(value.get("native_session").is_none());
            attach(&mut value, &target, support(true, true));
            assert_eq!(
                value["native_session"],
                json!({"kind":"opencode","id":"ses_AbCd1234"})
            );
        }
        for target in [
            Target::new(SessionKind::OpenClaw, "main"),
            Target::new(SessionKind::Hermes, "default"),
            Target::new(SessionKind::ClaudeTerminal, id),
        ] {
            let mut value = json!({});
            attach(&mut value, &target, support(true, true));
            assert!(value.get("native_session").is_none());
        }
    }
}
