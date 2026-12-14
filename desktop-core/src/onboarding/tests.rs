use super::*;
use std::collections::VecDeque;

fn ready() -> Value {
    json!({"state":"signed_in", "site_url":"https://agentrelay.com", "workspace_id":"workspace-a", "auth_health":"ready"})
}
fn pending_account() -> Value {
    json!({"state":"pending_approval", "phase":"waiting_for_device_approval", "site_url":"https://agentrelay.com", "verification_url":"https://agentrelay.com/device", "verification_url_complete":"https://agentrelay.com/device?code=ABCD-EFGH", "user_code":"ABCD-EFGH", "interval":1, "device_code":"SECRET_DEVICE_CODE", "access_token":"SECRET_ACCESS_TOKEN"})
}
fn options(args: &[&str]) -> Options {
    Options::try_parse_from(std::iter::once("setup").chain(args.iter().copied())).unwrap()
}
struct Fake {
    account: Value,
    statuses: VecDeque<Value>,
    sign_in: Value,
    /// Answers to successive sign-ins before `sign_in` takes over.
    sign_ins: VecDeque<Value>,
    tools: Value,
    uploader: Value,
    settings: Value,
    workspace: Value,
    calls: Vec<(&'static str, Value)>,
    elapsed: Duration,
    failed: Option<&'static str>,
}
impl Default for Fake {
    fn default() -> Self {
        Self {
            account: ready(),
            statuses: VecDeque::new(),
            sign_in: pending_account(),
            sign_ins: VecDeque::new(),
            tools: json!({"onboarding_complete":true,"account_health":"ready","tools":[
                {"id":"codex","detected":true,"supported":true,"selected":true,"state":"configured"},
                {"id":"claude","detected":true,"supported":true,"selected":false,"state":"not_installed"},
                {"id":"cursor","detected":false,"supported":false,"selected":false,"state":"external_setup"},
                {"id":"capy","detected":false,"supported":false,"selected":false,"state":"external_setup"}
            ]}),
            uploader: json!({"sharing_mode":"all","running":true,"paused":false,"stage":"watching","directory":"PRIVATE_TRANSCRIPT_PATH","sessions":{"private":"SECRET_HISTORY"}}),
            settings: json!({"cursor_direct_delivery":false}),
            workspace: json!({"verification":"verified"}),
            calls: Vec::new(),
            elapsed: Duration::ZERO,
            failed: None,
        }
    }
}
impl Backend for Fake {
    fn call(&mut self, method: &'static str, params: Value) -> Result<Value, ()> {
        self.calls.push((method, params.clone()));
        if self.failed == Some(method) {
            return Err(());
        }
        match method {
            "account.status" => {
                if let Some(report) = self.statuses.pop_front() {
                    self.account = report;
                }
                Ok(self.account.clone())
            }
            "account.sign_in" => {
                self.account = self
                    .sign_ins
                    .pop_front()
                    .unwrap_or_else(|| self.sign_in.clone());
                Ok(self.account.clone())
            }
            "tools.status" | "tools.check" => Ok(self.tools.clone()),
            "tools.select" => {
                for tool in self.tools["tools"].as_array_mut().unwrap() {
                    tool["selected"] =
                        json!(params["tool_ids"].as_array().unwrap().contains(&tool["id"]));
                    if tool["selected"] == true {
                        tool["state"] = json!("configured");
                    }
                }
                self.tools["onboarding_complete"] = json!(true);
                Ok(self.tools.clone())
            }
            "uploader.status" => Ok(self.uploader.clone()),
            "uploader.sharing.set" => {
                // As the core: a switch to All re-sends the whole history and
                // is refused unless confirmed.
                let replays = params["mode"] == "all";
                if replays && params["replay_confirmed"] != true {
                    return Err(());
                }
                self.uploader["sharing_mode"] = params["mode"].clone();
                Ok(json!({"sharing_mode":params["mode"],"replays_history":replays}))
            }
            "settings.get" => Ok(self.settings.clone()),
            "settings.set" => {
                for (key, value) in params.as_object().unwrap() {
                    self.settings[key] = value.clone();
                }
                Ok(self.settings.clone())
            }
            "workspace.verify" => Ok(self.workspace.clone()),
            "uploader.start" | "account.select_workspace" => Ok(json!({})),
            other => panic!("unexpected method {other}"),
        }
    }
    fn pause(&mut self, duration: Duration) {
        self.elapsed += duration;
    }
    fn elapsed(&self) -> Duration {
        self.elapsed
    }
    fn start_service(&mut self) -> bool {
        false
    }
}
#[derive(Default)]
struct Console {
    interactive: bool,
    answers: VecDeque<String>,
    events: Vec<Value>,
}
impl Interface for Console {
    fn interactive(&self) -> bool {
        self.interactive
    }
    fn event(&mut self, event: &'static str, mut fields: Value) {
        fields["event"] = json!(event);
        self.events.push(fields);
    }
    fn prompt(&mut self, _: &str) -> Result<String, ()> {
        assert!(self.interactive, "noninteractive setup prompted");
        self.answers.pop_front().ok_or(())
    }
}
impl Console {
    fn result(&self) -> &Value {
        self.events
            .iter()
            .rev()
            .find(|event| event["event"] == "result")
            .unwrap()
    }
    fn assert_private(&self) {
        let output = serde_json::to_string(&self.events).unwrap();
        for secret in [
            "SECRET_DEVICE_CODE",
            "SECRET_ACCESS_TOKEN",
            "SECRET_ENROLLMENT_KEY",
            "PRIVATE_TRANSCRIPT_PATH",
            "SECRET_HISTORY",
            "RAW_BACKEND_FAILURE",
        ] {
            assert!(!output.contains(secret), "private data printed");
        }
    }
}
#[test]
fn existing_login_and_preferences_are_preserved_without_flags() {
    let mut core = Fake::default();
    let mut ui = Console::default();
    assert_eq!(
        setup(
            &mut core,
            &mut ui,
            &options(&["--json", "--non-interactive"])
        )
        .unwrap(),
        0
    );
    assert!(!core.calls.iter().any(|(method, _)| matches!(
        *method,
        "account.sign_in" | "tools.select" | "uploader.sharing.set"
    )));
    assert_eq!(ui.result()["sharing"], "all");
    ui.assert_private();
}
#[test]
fn new_noninteractive_setup_returns_public_device_instructions_without_waiting() {
    let mut core = Fake {
        account: json!({"state":"signed_out"}),
        ..Fake::default()
    };
    let mut ui = Console::default();
    assert_eq!(setup(&mut core, &mut ui, &options(&["--json"])).unwrap(), 2);
    let request = &core
        .calls
        .iter()
        .find(|(method, _)| *method == "account.sign_in")
        .unwrap()
        .1;
    assert_eq!(request["flow"], "device");
    assert_eq!(request["sharing"], "selected");
    assert_eq!(request["acknowledge_uninspected_schedules"], false);
    assert_eq!(ui.result()["user_code"], "ABCD-EFGH");
    assert!(!core
        .calls
        .iter()
        .any(|(method, _)| *method == "tools.select"));
    ui.assert_private();
}
#[test]
fn pending_device_login_is_resumed_without_creating_another_attempt() {
    let mut core = Fake {
        statuses: VecDeque::from([pending_account(), ready()]),
        ..Fake::default()
    };
    let mut ui = Console::default();
    assert_eq!(
        setup(
            &mut core,
            &mut ui,
            &options(&["--wait", "--non-interactive"])
        )
        .unwrap(),
        0
    );
    assert!(!core
        .calls
        .iter()
        .any(|(method, _)| *method == "account.sign_in"));
    ui.assert_private();
}
#[test]
fn explicit_provider_and_upload_choices_are_applied_after_approval() {
    let mut core = Fake {
        statuses: VecDeque::from([json!({"state":"signed_out"}), ready()]),
        ..Fake::default()
    };
    core.tools["onboarding_complete"] = json!(false);
    for tool in core.tools["tools"].as_array_mut().unwrap() {
        tool["selected"] = json!(false);
    }
    core.uploader["sharing_mode"] = json!("selected");
    let mut ui = Console::default();
    let opts = options(&[
        "--providers",
        "codex,claude",
        "--sharing",
        "new",
        "--json",
        "--wait",
    ]);
    assert_eq!(setup(&mut core, &mut ui, &opts).unwrap(), 0);
    assert_eq!(
        provider_ids(&core.tools),
        BTreeSet::from(["claude".into(), "codex".into()])
    );
    assert_eq!(core.uploader["sharing_mode"], "new");
    ui.assert_private();
}
#[test]
fn a_named_switch_to_all_confirms_the_replay_and_says_so() {
    let mut core = Fake::default();
    core.uploader["sharing_mode"] = json!("new");
    let mut ui = Console::default();
    let opts = options(&["--sharing", "all", "--non-interactive"]);
    assert_eq!(setup(&mut core, &mut ui, &opts).unwrap(), 0);
    assert_eq!(core.uploader["sharing_mode"], "all");
    let (_, params) = core
        .calls
        .iter()
        .find(|(method, _)| *method == "uploader.sharing.set")
        .unwrap();
    assert_eq!(params["replay_confirmed"], true);
    assert!(ui.events.iter().any(|event| event["event"] == "sharing"
        && event["message"] == crate::history::session_model::SHARING_REPLAY_DETAIL));
    ui.assert_private();
}
#[test]
fn an_enforced_upload_policy_is_neither_asked_nor_changed() {
    let mut core = Fake::default();
    core.uploader["sharing_mode"] = json!("new");
    core.uploader["enforced_settings"] = json!({"sharing_mode":"new"});
    for (args, answers) in [
        (vec!["--sharing", "all", "--non-interactive"], vec![]),
        (vec![], vec![String::new(), "all".to_string()]),
    ] {
        let mut ui = Console {
            interactive: args.is_empty(),
            answers: answers.into(),
            ..Console::default()
        };
        assert_eq!(setup(&mut core, &mut ui, &options(&args)).unwrap(), 0);
        assert!(!core
            .calls
            .iter()
            .any(|(method, _)| *method == "uploader.sharing.set"));
        assert!(ui.events.iter().any(|event| event["event"] == "sharing"
            && event["message"] == "Upload policy is new. Managed by your organization."));
        // The interactive run asked for providers only.
        let unasked: Vec<String> = ui.answers.into();
        let expected: &[&str] = if args.is_empty() { &["all"] } else { &[] };
        assert_eq!(unasked, expected);
    }
}
#[test]
fn external_provider_requests_do_not_disconnect_or_install_local_mcp() {
    for connected in [false, true] {
        let mut core = Fake::default();
        if connected {
            core.tools["tools"][3]["state"] = json!("configured");
        }
        let mut ui = Console::default();
        let exit = setup(&mut core, &mut ui, &options(&["--providers", "capy"])).unwrap();
        assert_eq!(exit, if connected { 0 } else { 2 });
        assert!(!core
            .calls
            .iter()
            .any(|(method, _)| *method == "tools.select"));
        assert_eq!(provider_ids(&core.tools), BTreeSet::from(["codex".into()]));
        ui.assert_private();
    }
}
#[test]
fn cursor_uses_only_an_advertised_public_setting() {
    let mut core = Fake::default();
    let mut ui = Console::default();
    assert_eq!(
        setup(&mut core, &mut ui, &options(&["--providers", "cursor"])).unwrap(),
        0
    );
    assert_eq!(core.settings["cursor_direct_delivery"], true);
    assert!(!core
        .calls
        .iter()
        .any(|(method, _)| *method == "tools.select"));
    core.settings = json!({});
    let mut ui = Console::default();
    assert_eq!(
        setup(&mut core, &mut ui, &options(&["--providers", "cursor"])).unwrap(),
        2
    );
}
#[test]
fn denied_approval_and_backend_errors_have_static_safe_reasons() {
    let mut core = Fake {
        statuses: VecDeque::from([
            pending_account(),
            json!({"state":"denied","error":"SECRET_ACCESS_TOKEN"}),
        ]),
        ..Fake::default()
    };
    let mut ui = Console::default();
    assert_eq!(
        setup(&mut core, &mut ui, &options(&["--wait"]))
            .unwrap_err()
            .code,
        "approval_denied"
    );
    ui.assert_private();
    let mut core = Fake {
        failed: Some("tools.status"),
        ..Fake::default()
    };
    assert_eq!(
        setup(&mut core, &mut ui, &options(&[])).unwrap_err().code,
        "core_request_failed"
    );
    ui.assert_private();
}
/// The running core, for setup: its account answers the account calls.
struct Running(crate::account::login_start::tests::TestAccount);
impl Backend for Running {
    fn call(&mut self, method: &'static str, params: Value) -> Result<Value, ()> {
        let account = &self.0.account;
        let report = match method {
            "account.status" => Ok(account.report()),
            "account.sign_in" => self
                .0
                .runtime
                .block_on(account.sign_in(serde_json::from_value(params).unwrap())),
            _ => return Err(()),
        };
        report
            .map(|report| serde_json::to_value(report).unwrap())
            .map_err(|_| ())
    }
    fn pause(&mut self, _: Duration) {}
    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
    fn start_service(&mut self) -> bool {
        false
    }
}
/// Run in a child process with `SSL_CERT_FILE` set; see the parent below.
#[test]
fn renewal_refused_through_setup_child() {
    if std::env::var_os("RELAY_SETUP_RENEWAL_CHILD").is_none() {
        return;
    }
    let mut core = Running(crate::account::login_start::tests::test_account());
    let root_path = std::env::var("SSL_CERT_FILE").unwrap();
    for args in [
        &["--json"][..],
        &["--json", "--enrollment-key-file", KEY_FILE],
    ] {
        // Each flow starts signed in and needing renewal, with no reason yet,
        // so the refusal below is the one this flow's setup wrote.
        let signed_in = core.0.needing_renewal();
        assert_eq!(core.0.account.status().phase, None, "{args:?}");
        assert_eq!(core.0.account.status().error, None, "{args:?}");
        let mut ui = Console::default();
        let failure = setup(&mut core, &mut ui, &options(args)).unwrap_err();
        assert_eq!(failure.code, "tls_roots_refused", "{args:?}");
        assert_eq!(
            failure.message,
            crate::account::login_start::TLS_ROOTS_REFUSED_MESSAGE
        );
        ui.assert_private();
        assert!(!failure.message.contains(&root_path), "{args:?}");
        assert!(
            !serde_json::to_string(&ui.events)
                .unwrap()
                .contains(&root_path),
            "{args:?}"
        );
        // Still signed in to the same workspace: only the reason is added.
        let status = core.0.account.status();
        assert_eq!(status.phase.as_deref(), Some("tls_roots_refused"));
        assert_eq!(
            agent_relay_node::relay::state::AccountStatus {
                phase: None,
                error: None,
                ..status
            },
            signed_in
        );
    }
}
#[test]
fn renewal_refused_through_setup_reports_tls_roots_refused() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "onboarding::tests::renewal_refused_through_setup_child",
        ])
        .env_remove("SSL_CERT_DIR")
        .env("SSL_CERT_FILE", "unused-test-root-path")
        .env("RELAY_SETUP_RENEWAL_CHILD", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("1 passed"), "{stdout}");
}
#[test]
fn a_refused_certificate_override_says_how_to_fix_it() {
    let refused = || json!({"state":"error","phase":"tls_roots_refused","error":"SECRET_ACCESS_TOKEN PRIVATE_TRANSCRIPT_PATH"});
    for args in [
        &["--json"][..],
        &["--json", "--enrollment-key-file", KEY_FILE],
    ] {
        let mut core = Fake {
            account: json!({"state":"signed_out"}),
            statuses: VecDeque::from([json!({"state":"signed_out"}), refused()]),
            failed: Some("account.sign_in"),
            ..Fake::default()
        };
        let mut ui = Console::default();
        let failure = setup(&mut core, &mut ui, &options(args)).unwrap_err();
        assert_eq!(failure.code, "tls_roots_refused", "{args:?}");
        assert_eq!(failure.message, crate::account::login_start::TLS_ROOTS_REFUSED_MESSAGE);
        assert!(failure.message.contains("SSL_CERT_FILE"));
        assert!(!failure.message.contains("SECRET"));
        ui.assert_private();
    }
    // Any other failed sign-in stays a failed step: no RPC text is echoed.
    let mut core = Fake {
        account: json!({"state":"signed_out"}),
        statuses: VecDeque::from([
            json!({"state":"signed_out"}),
            json!({"state":"error","error":"SECRET_ACCESS_TOKEN"}),
        ]),
        failed: Some("account.sign_in"),
        ..Fake::default()
    };
    let mut ui = Console::default();
    assert_eq!(
        setup(&mut core, &mut ui, &options(&["--json"]))
            .unwrap_err()
            .code,
        "core_request_failed"
    );
    ui.assert_private();
    // A refusal the core reports in status is named as well.
    let mut core = Fake {
        account: json!({"state":"signed_out"}),
        sign_in: refused(),
        ..Fake::default()
    };
    let mut ui = Console::default();
    assert_eq!(
        setup(&mut core, &mut ui, &options(&["--json", "--wait"]))
            .unwrap_err()
            .code,
        "tls_roots_refused"
    );
    ui.assert_private();
}
#[test]
fn schedule_acknowledgement_is_never_implied_by_automation() {
    let mut core = Fake {
        account: json!({"state":"signed_out"}),
        sign_in: json!({"state":"error","action":"acknowledge_uninspected_schedules"}),
        ..Fake::default()
    };
    let mut ui = Console::default();
    assert_eq!(setup(&mut core, &mut ui, &options(&["--json"])).unwrap(), 2);
    assert_eq!(ui.result()["code"], "schedule_acknowledgement_required");
    let mut core = Fake {
        account: json!({"state":"signed_out"}),
        sign_in: ready(),
        ..Fake::default()
    };
    assert_eq!(
        setup(
            &mut core,
            &mut ui,
            &options(&["--acknowledge-uninspected-schedules"])
        )
        .unwrap(),
        0
    );
    assert_eq!(
        core.calls
            .iter()
            .find(|(method, _)| *method == "account.sign_in")
            .unwrap()
            .1["acknowledge_uninspected_schedules"],
        true
    );
}
#[test]
fn timeout_keeps_the_core_attempt_instead_of_cancelling_or_stopping_it() {
    let mut core = Fake {
        account: pending_account(),
        ..Fake::default()
    };
    let mut ui = Console::default();
    assert_eq!(
        setup(&mut core, &mut ui, &options(&["--wait", "--timeout", "1"])).unwrap(),
        2
    );
    assert_eq!(ui.result()["code"], "setup_timeout");
    assert!(!core.calls.iter().any(|(method, _)| matches!(
        *method,
        "account.sign_in" | "account.sign_in.cancel" | "daemon.shutdown"
    )));
}
#[test]
fn help_and_invalid_arguments_finish_before_rpc_work() {
    let error = Options::try_parse_from(["setup", "--help"]).unwrap_err();
    assert_eq!(error.exit_code(), 0);
    assert!(Options::try_parse_from(["setup", "--timeout", "0"]).is_err());
    assert!(!error.to_string().contains("--site-url"));
    assert!(Options::try_parse_from(["setup", "--token", "SECRET_ACCESS_TOKEN"]).is_err());
}

/// `--site-url` is gone: it still parses (hidden) so setup can say why,
/// as a result event naming the site this core is built for, before any
/// call reaches the core.
#[test]
fn a_site_url_is_refused_with_why_before_any_rpc() {
    let mut core = Fake::default();
    let mut ui = Console::default();
    let exit = setup(
        &mut core,
        &mut ui,
        &options(&[
            "--site-url",
            "http://localhost:3100",
            "--json",
            "--non-interactive",
        ]),
    )
    .unwrap();
    assert_eq!(exit, 1, "a usage error is not action_required (2)");
    assert!(core.calls.is_empty(), "{:?}", core.calls);
    let result = ui.result();
    assert_eq!(result["status"], "error");
    assert_eq!(result["code"], "site_url_gone");
    let message = result["message"].as_str().unwrap();
    assert!(message.starts_with("--site-url is gone: this core is built for "));
    assert!(message.contains(built_in_site_url()));
    assert!(message.contains("fixed when the core is built"));
    assert!(!message.contains("http://localhost:3100"));
}

#[test]
fn interactive_wizard_accepts_explicit_choices_after_device_approval() {
    let mut core = Fake {
        statuses: VecDeque::from([pending_account(), ready()]),
        ..Fake::default()
    };
    let mut ui = Console {
        interactive: true,
        answers: VecDeque::from(["codex,claude".into(), "selected".into()]),
        ..Console::default()
    };
    assert_eq!(setup(&mut core, &mut ui, &options(&[])).unwrap(), 0);
    assert!(ui.answers.is_empty());
    assert_eq!(
        provider_ids(&core.tools),
        BTreeSet::from(["codex".into(), "claude".into()])
    );
    assert_eq!(core.uploader["sharing_mode"], "selected");
    ui.assert_private();
}

/// The interactive question names the policy in effect, with no sharing
/// disclosure before it; a named policy asks nothing.
#[test]
fn the_interactive_upload_question_names_the_policy_without_a_disclosure() {
    let mut core = Fake::default();
    core.uploader["sharing_mode"] = json!("new");
    let mut ui = Console {
        interactive: true,
        answers: VecDeque::from(["codex".into(), String::new()]),
        ..Console::default()
    };
    assert_eq!(setup(&mut core, &mut ui, &options(&[])).unwrap(), 0);
    let sharing: Vec<&str> = ui
        .events
        .iter()
        .filter(|event| event["event"] == "sharing")
        .filter_map(|event| event["message"].as_str())
        .collect();
    assert_eq!(sharing.len(), 1, "{sharing:?}");
    assert!(sharing[0].starts_with("Upload policy is new."));
    assert_eq!(core.uploader["sharing_mode"], "new");

    let mut ui = Console::default();
    let opts = options(&["--sharing", "all", "--non-interactive"]);
    assert_eq!(setup(&mut core, &mut ui, &opts).unwrap(), 0);
    assert!(!ui.events.iter().any(|event| event["message"]
        .as_str()
        .is_some_and(|message| message.starts_with(crate::sharing_disclosure::TITLE))));
}

#[test]
fn unhealthy_results_require_action_without_private_error_details() {
    for broken in [
        "account",
        "workspace",
        "provider",
        "uploader",
        "claude_cloud",
    ] {
        let mut core = Fake::default();
        match broken {
            "account" => core.tools["account_health"] = json!("sign_in_required"),
            "workspace" => {
                core.workspace = json!({"verification":"rejected","detail":"SECRET_HISTORY"})
            }
            "uploader" => core.uploader["stage"] = json!("needs_attention"),
            "claude_cloud" => {
                core.uploader["claude_cloud"] = json!({"state":"blocked","reason":"SECRET_HISTORY","keychain_error_code":-25293})
            }
            _ => core.tools["tools"][0]["state"] = json!("action_required"),
        }
        let mut ui = Console::default();
        assert_eq!(setup(&mut core, &mut ui, &options(&["--json"])).unwrap(), 2);
        assert_eq!(ui.result()["status"], "action_required");
        ui.assert_private();
    }
}

#[test]
fn an_unavailable_workspace_asks_to_check_the_account_and_workspace_access() {
    let mut core = Fake::default();
    core.tools["account_health"] = json!("workspace_unavailable");
    let mut ui = Console::default();
    assert_eq!(setup(&mut core, &mut ui, &options(&["--json"])).unwrap(), 2);
    let result = ui.result();
    assert_eq!(result["status"], "action_required");
    assert_eq!(result["health"]["account"], "workspace_unavailable");
    let actions = result["actions"].as_array().unwrap();
    let action = actions
        .iter()
        .find(|action| action["action"] == "check_account")
        .expect("check_account action");
    assert_eq!(
        action["message"],
        "This computer couldn't join the account's workspace. Check the account and workspace access, then retry setup."
    );
    ui.assert_private();
}

#[test]
fn workspace_mismatch_and_missing_service_do_not_mutate_preferences() {
    let mut core = Fake::default();
    let mut ui = Console::default();
    assert_eq!(
        setup(
            &mut core,
            &mut ui,
            &options(&["--workspace", "workspace-b", "--sharing", "new"])
        )
        .unwrap(),
        2
    );
    assert_eq!(core.calls.len(), 1);
    assert_eq!(ui.result()["code"], "different_workspace");
    core.failed = Some("account.status");
    assert_eq!(
        setup(&mut core, &mut ui, &options(&["--start-service"])).unwrap(),
        2
    );
    assert_eq!(ui.result()["code"], "core_not_running");
}

fn signed_out() -> Value {
    json!({"state":"signed_out"})
}
fn exchanging() -> Value {
    json!({"state":"preparing", "phase":"exchanging_enrollment_key", "site_url":"https://agentrelay.com"})
}
fn connecting() -> Value {
    json!({"state":"preparing", "phase":"connecting_workspace", "site_url":"https://agentrelay.com"})
}
fn key_ended(phase: &str) -> Value {
    json!({"state":"error", "phase":phase, "site_url":"https://agentrelay.com", "error":"RAW_BACKEND_FAILURE"})
}
fn sign_in_requests(core: &Fake) -> Vec<&Value> {
    core.calls
        .iter()
        .filter(|(method, _)| *method == "account.sign_in")
        .map(|(_, params)| params)
        .collect()
}
const KEY_FILE: &str = "/run/keys/SECRET_ENROLLMENT_KEY_FILE";
#[test]
fn an_enrollment_key_signs_in_without_waiting_for_approval() {
    let mut core = Fake {
        account: json!({"state":"signed_out"}),
        sign_in: exchanging(),
        statuses: VecDeque::from([signed_out(), exchanging(), connecting(), ready()]),
        ..Fake::default()
    };
    let mut ui = Console::default();
    let options = options(&["--json", "--enrollment-key-file", KEY_FILE]);
    assert_eq!(setup(&mut core, &mut ui, &options).unwrap(), 0);
    let requests = sign_in_requests(&core);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["flow"], "enrollment_key");
    assert_eq!(requests[0]["enrollment_key_file"], KEY_FILE);
    assert_eq!(requests[0]["sharing"], "selected");
    assert!(ui.events.iter().any(|e| e["event"] == "authenticated"));
    assert!(!ui.events.iter().any(|e| e["event"] == "approval_required"));
    ui.assert_private();
}
#[test]
fn a_site_without_enrollment_keys_falls_back_to_device_approval() {
    let mut core = Fake {
        account: json!({"state":"signed_out"}),
        sign_ins: VecDeque::from([exchanging()]),
        statuses: VecDeque::from([signed_out(), key_ended("enrollment_key_unsupported")]),
        ..Fake::default()
    };
    let mut ui = Console::default();
    let options = options(&["--json", "--enrollment-key-file", KEY_FILE]);
    assert_eq!(setup(&mut core, &mut ui, &options).unwrap(), 2);
    let requests = sign_in_requests(&core);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["flow"], "enrollment_key");
    assert_eq!(requests[1]["flow"], "device");
    assert!(requests[1].get("enrollment_key_file").is_none());
    assert!(ui
        .events
        .iter()
        .any(|e| e["event"] == "enrollment_key_unsupported"));
    assert_eq!(ui.result()["code"], "device_approval_required");
    assert_eq!(ui.result()["user_code"], "ABCD-EFGH");
    ui.assert_private();
}
#[test]
fn the_device_fallback_after_an_enrollment_key_does_not_wait_for_approval() {
    for (interactive, args) in [
        (
            false,
            &["--json", "--wait", "--enrollment-key-file", KEY_FILE][..],
        ),
        (true, &["--enrollment-key-file", KEY_FILE][..]),
    ] {
        let mut core = Fake {
            account: json!({"state":"signed_out"}),
            sign_ins: VecDeque::from([exchanging()]),
            statuses: VecDeque::from([signed_out(), key_ended("enrollment_key_unsupported")]),
            ..Fake::default()
        };
        let mut ui = Console {
            interactive,
            ..Console::default()
        };
        assert_eq!(setup(&mut core, &mut ui, &options(args)).unwrap(), 2);
        let requests = sign_in_requests(&core);
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1]["flow"], "device");
        // Nothing waits after the device sign-in starts: no pause, no poll.
        let restarted = core
            .calls
            .iter()
            .rposition(|(method, _)| *method == "account.sign_in")
            .unwrap();
        assert!(core.calls[restarted..]
            .iter()
            .all(|(method, _)| *method != "account.status"));
        assert_eq!(core.elapsed, Duration::from_secs(1), "only the exchange");
        assert!(ui.events.iter().any(|e| e["event"] == "approval_required"));
        assert_eq!(ui.result()["code"], "device_approval_required");
        assert_eq!(ui.result()["user_code"], "ABCD-EFGH");
        ui.assert_private();
    }
}
#[test]
fn a_rejected_or_busy_enrollment_key_fails_in_the_same_words_every_time() {
    for (phase, code) in [
        ("enrollment_key_rejected", "enrollment_key_rejected"),
        ("enrollment_key_busy", "enrollment_key_busy"),
    ] {
        let mut core = Fake {
            account: json!({"state":"signed_out"}),
            sign_in: exchanging(),
            statuses: VecDeque::from([signed_out(), key_ended(phase)]),
            ..Fake::default()
        };
        let mut ui = Console::default();
        let options = options(&["--json", "--enrollment-key-file", KEY_FILE]);
        let failure = setup(&mut core, &mut ui, &options).unwrap_err();
        assert_eq!(failure.code, code);
        assert!(!failure.message.contains("RAW_BACKEND_FAILURE"));
        assert_eq!(sign_in_requests(&core).len(), 1);
        ui.assert_private();
    }
}
#[test]
fn a_signed_in_computer_leaves_the_enrollment_key_unused() {
    let mut core = Fake::default();
    let mut ui = Console::default();
    let options = options(&["--json", "--enrollment-key-file", KEY_FILE]);
    assert_eq!(setup(&mut core, &mut ui, &options).unwrap(), 0);
    assert!(sign_in_requests(&core).is_empty());
    assert!(ui
        .events
        .iter()
        .any(|e| e["event"] == "enrollment_key_unused"));

    // Re-approval of a signed-in computer is device approval.
    let mut core = Fake {
        account: json!({"state":"signed_in", "needs_sign_in":true}),
        ..Fake::default()
    };
    let mut ui = Console::default();
    assert_eq!(setup(&mut core, &mut ui, &options).unwrap(), 2);
    assert_eq!(sign_in_requests(&core)[0]["flow"], "device");
    assert!(ui
        .events
        .iter()
        .any(|e| e["event"] == "enrollment_key_unused"));
}
#[test]
fn the_enrollment_key_option_is_documented_and_takes_a_path() {
    let help = <Options as clap::CommandFactory>::command()
        .render_long_help()
        .to_string();
    assert!(help.contains("--enrollment-key-file <PATH|->"));
    assert!(help.contains("device approval"));
    let options = options(&["--enrollment-key-file", "-"]);
    assert_eq!(
        options.enrollment_key_file.as_deref(),
        Some(std::path::Path::new("-"))
    );
}
/// Notes at each call whether the key file exists.
struct Watching {
    core: Fake,
    file: std::path::PathBuf,
    seen: Vec<(&'static str, bool)>,
}
impl Backend for Watching {
    fn call(&mut self, method: &'static str, params: Value) -> Result<Value, ()> {
        self.seen.push((method, self.file.exists()));
        self.core.call(method, params)
    }
    fn pause(&mut self, duration: Duration) {
        self.core.pause(duration);
    }
    fn elapsed(&self) -> Duration {
        self.core.elapsed()
    }
    fn start_service(&mut self) -> bool {
        self.core.start_service()
    }
}
fn watching(file: &std::path::Path, failed: Option<&'static str>) -> Watching {
    Watching {
        core: Fake {
            account: signed_out(),
            sign_in: exchanging(),
            statuses: VecDeque::from([signed_out(), exchanging(), connecting(), ready()]),
            failed,
            ..Fake::default()
        },
        file: file.to_path_buf(),
        seen: Vec::new(),
    }
}
#[test]
fn the_stdin_copy_of_a_key_is_deleted_once_the_core_has_read_it() {
    for failed in [None, Some("account.sign_in")] {
        let mut options = options(&["--json", "--enrollment-key-file", "-"]);
        let copy = auth::prepare_enrollment_key_from(&mut options, || &b"sh_ek_synthetic\n"[..])
            .unwrap()
            .expect("a temporary file");
        let mut core = watching(copy.path(), failed);
        let mut ui = Console::default();
        let exit = setup(&mut core, &mut ui, &options);
        assert_eq!(exit.is_ok(), failed.is_none());
        let first = core
            .seen
            .iter()
            .position(|(method, _)| *method == "account.sign_in")
            .unwrap();
        assert!(core.seen[first].1, "the core reads it during the call");
        assert!(
            core.seen[first + 1..].iter().all(|(_, exists)| !exists),
            "gone once the call returns"
        );
        assert!(!copy.path().exists());
        drop(copy);
        ui.assert_private();
    }
}
#[test]
fn a_key_file_the_person_named_is_left_for_the_core() {
    let named = tempfile::NamedTempFile::new().unwrap();
    let path = named.path().to_str().unwrap();
    let mut options = options(&["--json", "--enrollment-key-file", path]);
    assert!(auth::prepare_enrollment_key(&mut options)
        .unwrap()
        .is_none());
    let mut core = watching(named.path(), None);
    let mut ui = Console::default();
    assert_eq!(setup(&mut core, &mut ui, &options).unwrap(), 0);
    assert!(core.seen.iter().all(|(_, exists)| *exists));
    assert!(named.path().exists());
}

/// A computer that is signed out and whose `account.sign_in` call fails,
/// leaving `status` as the account's status.
fn sign_in_fails_with(status: Value) -> Fake {
    Fake {
        account: json!({"state":"signed_out"}),
        statuses: VecDeque::from([json!({"state":"signed_out"}), status]),
        failed: Some("account.sign_in"),
        ..Fake::default()
    }
}
#[test]
fn a_failed_core_call_names_its_step_and_keeps_its_code_and_message() {
    let mut core = Fake {
        failed: Some("tools.status"),
        ..Fake::default()
    };
    let mut ui = Console::default();
    let failure = setup(&mut core, &mut ui, &options(&["--json"])).unwrap_err();
    let result = failure.result();
    assert_eq!(
        result,
        json!({"status":"error", "code":"core_request_failed", "step":"tools.status",
               "message":"Agent Relay could not complete this setup step. Check the running core and retry setup."})
    );
    assert_eq!(
        failure_detail_line(&result).as_deref(),
        Some("Failed step: tools.status.")
    );
    // A failure that is not a core call adds nothing.
    let choice = Failure::choice().result();
    assert_eq!(choice.as_object().unwrap().len(), 3);
    assert_eq!(failure_detail_line(&choice), None);
}
#[test]
fn a_failed_sign_in_repeats_the_cores_own_reason() {
    let reason = "Agent Relay Cloud did not start a safe device login.";
    for args in [
        &["--json"][..],
        &["--json", "--enrollment-key-file", KEY_FILE],
    ] {
        let mut core = sign_in_fails_with(json!({"state":"error", "error":reason}));
        let mut ui = Console::default();
        let failure = setup(&mut core, &mut ui, &options(args)).unwrap_err();
        let result = failure.result();
        assert_eq!(result["code"], "core_request_failed", "{args:?}");
        assert_eq!(result["message"], Failure::step().message);
        assert_eq!(result["step"], "account.sign_in");
        assert_eq!(result["detail"], reason);
        assert_eq!(
            failure_detail_line(&result).unwrap(),
            format!("Failed step: account.sign_in. Reason: {reason}")
        );
    }
    // A sign-in that ends in error while setup waits says why as well.
    let mut core = Fake {
        account: json!({"state":"signed_out"}),
        sign_in: json!({"state":"error", "error":"Could not reach Agent Relay Cloud."}),
        ..Fake::default()
    };
    let mut ui = Console::default();
    let result = setup(&mut core, &mut ui, &options(&["--json", "--wait"]))
        .unwrap_err()
        .result();
    assert_eq!(result["code"], "sign_in_failed");
    assert_eq!(result.get("step"), None);
    assert_eq!(result["detail"], "Could not reach Agent Relay Cloud.");
    assert_eq!(
        failure_detail_line(&result).unwrap(),
        "Reason: Could not reach Agent Relay Cloud."
    );
}
#[test]
fn a_failed_sign_in_never_repeats_text_the_core_did_not_write() {
    for status in [
        // Cloud's own text, as a workspace connection failure carries it.
        json!({"state":"error", "error":"RAW_BACKEND_FAILURE SECRET_ACCESS_TOKEN"}),
        // A known reason with anything added is not that reason.
        json!({"state":"error", "error":"Agent Relay Cloud did not start a safe device login. SECRET_ACCESS_TOKEN"}),
        // A known reason outside an ended sign-in is not repeated.
        json!({"state":"signed_out", "error":"Could not reach Agent Relay Cloud."}),
        json!({"state":"error", "error":{"message":"SECRET_ACCESS_TOKEN"}}),
        json!({"state":"error"}),
    ] {
        let mut core = sign_in_fails_with(status.clone());
        let mut ui = Console::default();
        let failure = setup(&mut core, &mut ui, &options(&["--json"])).unwrap_err();
        let result = failure.result();
        assert_eq!(result["code"], "core_request_failed", "{status}");
        assert_eq!(result["step"], "account.sign_in", "{status}");
        assert_eq!(result.get("detail"), None, "{status}");
        ui.event("result", result);
        ui.assert_private();
    }
    let mut core = Fake {
        account: json!({"state":"signed_out"}),
        sign_in: json!({"state":"error", "error":"RAW_BACKEND_FAILURE"}),
        ..Fake::default()
    };
    let mut ui = Console::default();
    let result = setup(&mut core, &mut ui, &options(&["--json", "--wait"]))
        .unwrap_err()
        .result();
    assert_eq!(result["code"], "sign_in_failed");
    assert_eq!(result.get("detail"), None);
    // A refused certificate override is reported as before, with nothing added.
    let mut core = sign_in_fails_with(
        json!({"state":"error", "phase":"tls_roots_refused", "error":"Could not reach Agent Relay Cloud."}),
    );
    let mut ui = Console::default();
    let result = setup(&mut core, &mut ui, &options(&["--json"]))
        .unwrap_err()
        .result();
    assert_eq!(
        result,
        json!({"status":"error", "code":"tls_roots_refused",
               "message":crate::account::login_start::TLS_ROOTS_REFUSED_MESSAGE})
    );
}

mod web_session;
