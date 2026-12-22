//! Factory's saved Cloud configuration, separate from local Droid and live chat readiness.
use super::*;
use std::future::Future;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Proof {
    Configured,
    OtherOwner,
    NotConfigured,
    Disabled,
    ServerUnconfigured,
    NotImplemented,
    Permission,
    Unavailable,
}

pub(super) struct FactoryCheck {
    binding: Binding,
    epoch: u64,
    generation: u64,
    checked: Instant,
    proof: Proof,
}

impl FactoryCheck {
    fn reusable(&self, binding: &Binding, epoch: u64, generation: u64, force: bool) -> bool {
        !force
            && self.binding == *binding
            && self.epoch == epoch
            && self.generation == generation
            && self.checked.elapsed() < Duration::from_secs(10)
    }
}

fn catalog(value: &Value) -> Option<Proof> {
    let providers = value["providers"].as_array()?;
    let mut matches = providers
        .iter()
        .filter(|row| row["id"].as_str() == Some("factory"));
    let row = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let implemented = row["implemented"].as_bool()?;
    let enabled = row["enabled"].as_bool()?;
    let configured = row["configured"].as_bool()?;
    Some(if !implemented {
        Proof::NotImplemented
    } else if !enabled {
        Proof::Disabled
    } else if !configured {
        Proof::ServerUnconfigured
    } else {
        Proof::NotConfigured
    })
}

fn connection(response: Result<Value, CloudError>) -> Proof {
    match response {
        Err(CloudError::Status { status: 403, .. }) => Proof::Permission,
        Ok(value) if value["history"].as_str() == Some("deferred") => {
            match (
                value["connected"].as_bool(),
                value["user_is_owner"].as_bool(),
            ) {
                (Some(false), Some(false)) => Proof::NotConfigured,
                (Some(true), Some(true)) => Proof::Configured,
                (Some(true), Some(false)) => Proof::OtherOwner,
                _ => Proof::Unavailable,
            }
        }
        _ => Proof::Unavailable,
    }
}

async fn fetch_proof<F, Fut>(workspace: &str, mut request: F) -> Proof
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = Result<Value, CloudError>>,
{
    let base = format!(
        "/workspaces/{}",
        agent_relay_node::relay::cloud_session::segment(workspace)
    );
    let available = match request(format!("{base}/providers")).await {
        Ok(value) => catalog(&value).unwrap_or(Proof::Unavailable),
        Err(CloudError::Status { status: 403, .. }) => Proof::Permission,
        _ => Proof::Unavailable,
    };
    if available != Proof::NotConfigured {
        return available;
    }
    connection(request(format!("{base}/factory/connection")).await)
}

fn apply(report: &mut ToolsReport, proof: Proof) {
    let Some(tool) = report.tools.iter_mut().find(|tool| tool.id == "factory") else {
        return;
    };
    let (state, label, detail) = match proof {
        Proof::Configured => ("configured", "Configured in Agent Relay Cloud", "Your Factory API connection is saved in this workspace. Open Cloud connections to manage existing Droid session bindings. Running chats and delivery are not verified here. Factory transcript history is not available through this connection."),
        Proof::OtherOwner => ("external_setup", "Managed by another member", "This workspace has a Factory connection managed by another member. Only that person can manage its key and sessions. Running chats and transcript history are not verified here."),
        Proof::NotConfigured => ("external_setup", "Not configured in Agent Relay Cloud", "Open Cloud connections to connect Factory and bind an existing Droid session. The API key stays in Cloud. Factory transcript history is not available through this connection."),
        Proof::Disabled => ("external_setup", "Factory is not enabled on this server", "Ask your administrator to enable Factory on this Agent Relay site. Local Factory Droid setup is separate."),
        Proof::ServerUnconfigured => ("external_setup", "Factory is not configured on this server", "Ask your administrator to configure Factory on this Agent Relay site. Local Factory Droid setup is separate."),
        Proof::NotImplemented => ("external_setup", "Factory Cloud setup is not available on this server", "This Agent Relay server does not implement Factory Cloud connections. Local Factory Droid setup is separate."),
        Proof::Permission => ("external_setup", "Owner or admin required", "An organization owner or admin must manage Factory in Cloud connections. Local Factory Droid setup is separate."),
        Proof::Unavailable => ("external_setup", "Cloud configuration not verified", "Agent Relay could not check Factory Cloud settings. Open Cloud connections or check again later. Your saved settings are unchanged."),
    };
    tool.state = state.into();
    tool.status_label = label.into();
    tool.detail = detail.into();
}

pub(super) async fn verify(
    account: &Arc<Account>,
    report: &mut ToolsReport,
    binding: Option<&Binding>,
    force: bool,
) {
    if !report.tools.iter().any(|tool| tool.id == "factory")
        || report.account_health.as_deref() != Some("ready")
    {
        return;
    }
    let Some(binding) = binding else { return };
    let epoch = account.epoch.load(Ordering::SeqCst);
    let generation = account.auth_generation.load(Ordering::SeqCst);
    let mut cache = account.connection_checks.factory.lock().await;
    let mut fetched = false;
    let proof = if let Some(cached) = cache
        .as_ref()
        .filter(|cached| cached.reusable(binding, epoch, generation, force))
    {
        cached.proof
    } else {
        fetched = true;
        // Like the existing Capy probe: a timeout must not drop token renewal halfway through persistence.
        let owned = account.clone();
        let workspace = binding.workspace_id.clone();
        let task = tokio::spawn(async move {
            fetch_proof(&workspace, |path| {
                let owned = owned.clone();
                async move { CloudAccess::request(owned.as_ref(), "GET", path, None).await }
            })
            .await
        });
        match tokio::time::timeout(Duration::from_secs(4), task).await {
            Ok(Ok(proof)) => proof,
            _ => Proof::Unavailable,
        }
    };
    let current = account.status();
    if account.epoch.load(Ordering::SeqCst) != epoch
        || account.auth_generation.load(Ordering::SeqCst) != generation
        || current.state != SignInState::SignedIn
        || current.site_url.as_deref() != Some(&binding.site_url)
        || current.workspace_id.as_deref() != Some(&binding.workspace_id)
        || current
            .person
            .as_ref()
            .and_then(|person| person.id.as_deref())
            != Some(&binding.account_id)
    {
        return;
    }
    if fetched {
        *cache = Some(FactoryCheck {
            binding: binding.clone(),
            epoch,
            generation,
            checked: Instant::now(),
            proof,
        });
    }
    apply(report, proof);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_never_crosses_site_workspace_person_or_auth_generation_and_expires() {
        let binding = Binding {
            site_url: "https://first.example".into(),
            workspace_id: "first".into(),
            account_id: "person".into(),
        };
        let mut cache = FactoryCheck {
            binding: binding.clone(),
            epoch: 1,
            generation: 2,
            checked: Instant::now(),
            proof: Proof::Configured,
        };
        assert!(cache.reusable(&binding, 1, 2, false));
        for changed in [
            Binding {
                site_url: "https://other.example".into(),
                ..binding.clone()
            },
            Binding {
                workspace_id: "other".into(),
                ..binding.clone()
            },
            Binding {
                account_id: "other".into(),
                ..binding.clone()
            },
        ] {
            assert!(!cache.reusable(&changed, 1, 2, false));
        }
        assert!(!cache.reusable(&binding, 2, 2, false));
        assert!(!cache.reusable(&binding, 1, 3, false));
        assert!(!cache.reusable(&binding, 1, 2, true));
        cache.checked = Instant::now() - Duration::from_secs(10);
        assert!(!cache.reusable(&binding, 1, 2, false));
    }

    fn ready() -> Value {
        json!({"providers":[{"id":"factory","implemented":true,"enabled":true,"configured":true}]})
    }
    #[tokio::test]
    async fn catalog_gates_connection_probe_and_permission_is_not_missing_configuration() {
        for (field, expected) in [
            ("enabled", Proof::Disabled),
            ("configured", Proof::ServerUnconfigured),
            ("implemented", Proof::NotImplemented),
        ] {
            let mut body = ready();
            body["providers"][0][field] = json!(false);
            let mut calls = Vec::new();
            let proof = fetch_proof("workspace", |path| {
                calls.push(path);
                let body = body.clone();
                async move { Ok(body) }
            })
            .await;
            assert_eq!(proof, expected);
            assert_eq!(calls, ["/workspaces/workspace/providers"]);
        }
        let mut calls = Vec::new();
        let proof = fetch_proof("workspace", |path| {
            calls.push(path.clone());
            async move {
                if path.ends_with("/providers") {
                    Ok(ready())
                } else {
                    Err(CloudError::Status {
                        status: 403,
                        message: None,
                        code: None,
                    })
                }
            }
        })
        .await;
        assert_eq!(proof, Proof::Permission);
        assert_eq!(
            calls,
            [
                "/workspaces/workspace/providers",
                "/workspaces/workspace/factory/connection"
            ]
        );
    }
    #[test]
    fn configuration_requires_exact_authoritative_fields_and_never_borrows_local_droid() {
        assert_eq!(catalog(&json!({"providers":[]})), None);
        let mut duplicate = ready();
        duplicate["providers"]
            .as_array_mut()
            .unwrap()
            .push(ready()["providers"][0].clone());
        assert_eq!(catalog(&duplicate), None);
        for (connected, owner, expected) in [
            (false, false, Proof::NotConfigured),
            (true, true, Proof::Configured),
            (true, false, Proof::OtherOwner),
        ] {
            assert_eq!(
                connection(Ok(
                    json!({"connected":connected,"user_is_owner":owner,"history":"deferred"})
                )),
                expected
            );
        }
        for malformed in [
            json!({"connected":true}),
            json!({"connected":true,"user_is_owner":true,"history":"ready"}),
            json!({"connected":false,"user_is_owner":true,"history":"deferred"}),
        ] {
            assert_eq!(connection(Ok(malformed)), Proof::Unavailable);
        }
        assert_eq!(
            connection(Err(CloudError::Status {
                status: 503,
                message: None,
                code: None,
            })),
            Proof::Unavailable
        );
        let row = |id| json!({"id":id,"name":id,"detected":false,"selected":false,"supported":false,"state":"external_setup","status_label":"setup","detail":"unchanged","can_install":false,"can_repair":false,"can_uninstall":false});
        let mut report: ToolsReport = serde_json::from_value(
            json!({"onboarding_complete":true,"tools":[row("factory"),row("droid")]}),
        )
        .unwrap();
        for proof in [
            Proof::Configured,
            Proof::OtherOwner,
            Proof::NotConfigured,
            Proof::Disabled,
            Proof::ServerUnconfigured,
            Proof::NotImplemented,
            Proof::Permission,
            Proof::Unavailable,
        ] {
            apply(&mut report, proof);
            assert_eq!(report.tools[1].detail, "unchanged");
            assert!(
                !report.tools[0].supported
                    && !report.tools[0].can_install
                    && !report.tools[0].can_repair
            );
        }
    }
}
