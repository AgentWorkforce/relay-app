use super::*;

#[test]
fn two_saved_room_protocols_require_an_explicit_recipient() {
    assert!(socket_is_same_session(
        &json!({"ok":true,"data":{"session_id":"session"}}),
        "session"
    ));
    assert!(!socket_is_same_session(
        &json!({"ok":true,"data":{"session_id":"another"}}),
        "session"
    ));
    let empty_session = format!("room-selector-test-{}", std::process::id());
    assert!(!handles(&[
        "--session".into(),
        empty_session,
        "status".into()
    ]));
    let state = Some(State {
        site: "https://rooms.example".into(),
        room: "00000000-0000-0000-0000-000000000001".into(),
        link: "https://rooms.example/connect/00000000-0000-0000-0000-000000000001".into(),
        role: "guest".into(),
        token: Some("private".into()),
        join_key: None,
        create_key: None,
        create_body: None,
        claim_secret: None,
        expires_at: None,
    });
    let old_id = "a".repeat(43);
    let old = OlderRooms {
        ids: vec![old_id.clone()],
        pending: false,
    };
    let ordinary = Options::try_parse_from(["connect", "send"]).unwrap();
    let error = require_room_selection_with(&ordinary, "session", &state, |_| {
        Ok(OlderRooms {
            ids: vec![old_id.clone()],
            pending: false,
        })
    })
    .unwrap_err();
    assert_eq!(error.code, "ambiguous_room");
    assert!(error.message.contains(&state.as_ref().unwrap().room));
    assert!(error.message.contains(&old_id));
    assert!(error.message.contains("--room"));
    let extended =
        Options::try_parse_from(["connect", "--session", "plain", "extend", "--minutes", "7"])
            .unwrap();
    let repeat = choose_room(state.as_ref(), &old, None, &room_action(&extended)).unwrap_err();
    assert!(repeat.message.contains("agent-relay-probe connect --room 00000000-0000-0000-0000-000000000001 --session plain extend --minutes 7"));
    require_room_selection_with(&ordinary, "session", &state, |_| Ok(OlderRooms::default()))
        .unwrap();
    let control = Options::try_parse_from([
        "connect",
        "--room",
        state.as_ref().unwrap().room.as_str(),
        "send",
    ])
    .unwrap();
    require_room_selection_with(&control, "session", &state, |_| {
        Ok(OlderRooms {
            ids: vec![old_id.clone()],
            pending: false,
        })
    })
    .unwrap();
    assert_eq!(
        choose_room(state.as_ref(), &old, Some(&old_id), "send").unwrap(),
        RoomRoute::Legacy
    );
    assert_eq!(
        choose_room(state.as_ref(), &old, Some("wrong"), "send")
            .unwrap_err()
            .code,
        "unknown_room"
    );
    let keyed = Options::try_parse_from([
        "connect",
        "send",
        "--idempotency-key",
        "relay-connect-request:0123456789abcdef0123456789abcdef0123456789abcdef",
    ])
    .unwrap();
    assert_eq!(
        require_room_selection_with(&keyed, "session", &state, |_| Ok(old.clone()))
            .unwrap_err()
            .code,
        "ambiguous_room"
    );
    let two_old = OlderRooms {
        ids: vec![old_id.clone(), "b".repeat(43)],
        pending: false,
    };
    assert_eq!(
        choose_room(state.as_ref(), &two_old, Some(&old_id), "send")
            .unwrap_err()
            .code,
        "old_room_ambiguous"
    );
    assert_eq!(
        choose_room(None, &old, Some(&old_id), "send").unwrap(),
        RoomRoute::Legacy
    );
    assert_eq!(
        choose_room(None, &old, Some("wrong"), "send")
            .unwrap_err()
            .code,
        "unknown_room"
    );
    assert_eq!(
        legacy_arguments(&["--room".into(), old_id.clone(), "send".into()]),
        ["send"]
    );
    require_room_selection_with(&ordinary, "session", &None, |_| {
        panic!("no Control seat must not inspect old state")
    })
    .unwrap();
    assert_eq!(
        require_room_selection_with(
            &ordinary,
            "session",
            &state,
            |_| Err(old_state_unreadable())
        )
        .unwrap_err()
        .code,
        "old_room_unreadable"
    );
    let status = Options::try_parse_from(["connect", "status"]).unwrap();
    require_room_selection_with(&status, "session", &state, |_| Err(old_state_unreadable()))
        .unwrap();
    let known = status_with_known_room(state.as_ref().unwrap(), true, Err(unavailable())).unwrap();
    assert_eq!(known["connectId"], state.as_ref().unwrap().room);
    assert_eq!(known["olderRoom"]["state"], "unavailable");
    let mut created = json!({"link":"https://rooms.example/connect/new"});
    disclose_other_rooms(
        &mut created,
        Ok(OlderRooms {
            ids: vec![old_id.clone()],
            pending: false,
        }),
    );
    assert_eq!(created["otherOpenRooms"][0]["id"], old_id);
    assert!(seat_could_use_command(
        &Command::Send {
            to: None,
            idempotency_key: None,
        },
        "guest"
    ));
    assert!(seat_could_use_command(
        &Command::End { force: false },
        "host"
    ));
    assert!(!seat_could_use_command(
        &Command::End { force: false },
        "guest"
    ));
    assert!(!seat_could_use_command(&Command::Leave, "host"));
    for args in [
        vec!["connect", "send"],
        vec!["connect", "leave"],
        vec!["connect", "end"],
        vec!["connect", "extend", "--minutes", "1"],
    ] {
        let options = Options::try_parse_from(args).unwrap();
        assert_eq!(
            require_room_selection_with(&options, "session", &state, |_| Err(
                old_state_unreadable()
            ))
            .unwrap_err()
            .code,
            "old_room_unreadable"
        );
    }
}

#[test]
fn finds_only_this_sessions_membership_in_the_private_older_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connect-sessions.json");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 1024];
        let _ = stream.read(&mut request).unwrap();
        let body = "{}";
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let id = "a".repeat(43);
    platform::fs::write_private(
        &path,
        &serde_json::to_vec(&json!({
            "version":1,
            "sessions":[{"target":{"id":"this-session"},"connect_id":id,"expires_at":"2099-01-01T00:00:00Z","cloud_site":site}],
            "join_attempts":{"codex:this-session":{"expires_at_ms":chrono::Utc::now().timestamp_millis()+60_000},
                "codex:other-session":{"expires_at_ms":0}}
        }))
        .unwrap(),
    )
    .unwrap();
    let found = older_room_in(dir.path(), "this-session").unwrap();
    assert_eq!(found.ids, vec![id]);
    assert!(found.pending);
    assert!(older_room_in(dir.path(), "other-session")
        .unwrap()
        .is_empty());
    worker.join().unwrap();
}

#[test]
fn extended_older_room_remains_possible_after_its_saved_expiry() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let id = "e".repeat(43);
    let expected = id.clone();
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 1024];
        let _ = stream.read(&mut request).unwrap();
        let body = json!({"connect_id":expected,"status":"active"}).to_string();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    platform::fs::write_private(
        &dir.path().join("connect-sessions.json"),
        &serde_json::to_vec(&json!({
            "version":1,
            "sessions":[{"target":{"id":"session"},"connect_id":id,"expires_at":"2000-01-01T00:00:00Z","cloud_site":site}]
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(older_room_in(dir.path(), "session").unwrap().ids, vec![id]);
    worker.join().unwrap();
}
#[test]
fn ended_older_room_is_ignored_and_unreadable_state_is_refused() {
    let missing = tempfile::tempdir().unwrap();
    assert!(
        older_room_on_socket(&missing.path().join("absent.sock"), "session")
            .unwrap()
            .is_none()
    );
    #[cfg(not(windows))]
    {
        let unreadable_socket = missing.path().join("unreadable.sock");
        fs::write(&unreadable_socket, b"not a socket").unwrap();
        assert_eq!(
            older_room_on_socket(&unreadable_socket, "session")
                .unwrap_err()
                .code,
            "old_room_unreadable"
        );
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 1024];
        let _ = stream.read(&mut request).unwrap();
        let body = r#"{"error":{"code":"connect_ended"}}"#;
        write!(
            stream,
            "HTTP/1.1 410 Gone\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connect-sessions.json");
    platform::fs::write_private(&path, &serde_json::to_vec(&json!({
        "version":1,
        "sessions":[{"target":{"id":"session"},"connect_id":"a".repeat(43),"expires_at":"2000-01-01T00:00:00Z","cloud_site":site}]
    })).unwrap()).unwrap();
    assert!(older_room_in(dir.path(), "session").unwrap().is_empty());
    worker.join().unwrap();
    platform::fs::write_private(&path, b"not-json").unwrap();
    assert_eq!(
        older_room_in(dir.path(), "session").unwrap_err().code,
        "old_room_unreadable"
    );
}
#[test]
fn confirmed_ended_room_drops_only_its_seat() {
    let dir = tempfile::tempdir().unwrap();
    let seat = dir.path().join("seat.json");
    let claim = dir.path().join("claim.json");
    save_state(
        &seat,
        &State {
            site: "https://rooms.example".into(),
            room: "00000000-0000-0000-0000-000000000001".into(),
            link: "https://rooms.example/connect/00000000-0000-0000-0000-000000000001".into(),
            role: "guest".into(),
            token: Some("private".into()),
            join_key: None,
            create_key: None,
            create_body: None,
            claim_secret: None,
            expires_at: None,
        },
    )
    .unwrap();
    save_claim_at(
        &claim,
        &ClaimState {
            site: "https://rooms.example".into(),
            room: "00000000-0000-0000-0000-000000000001".into(),
            link: None,
            secret: "private-claim".into(),
            expires_at: None,
        },
    )
    .unwrap();
    clear_ended_state_at(&seat).unwrap();
    assert!(!seat.exists());
    assert!(claim.exists());
}
#[test]
fn accepts_guest_link_without_a_local_account() {
    let id = "00000000-0000-0000-0000-000000000001";
    let (parsed, site) = room_link(&format!("https://foreign.example/connect/{id}")).unwrap();
    assert_eq!(parsed, id);
    assert_eq!(site, "https://foreign.example");
}
#[test]
fn older_invite_token_and_invalid_link_do_not_force_control_routing() {
    for size in [32, 43, 64] {
        let id = "a".repeat(size);
        let old = format!("https://example.invalid/connect/{id}");
        assert!(legacy_link_or_id(&id));
        assert!(legacy_link_or_id(&old));
        assert!(legacy_link_or_id(&format!("{old}/join")));
        assert!(!handles_link(&id));
        assert!(!handles_link(&old));
        assert!(!handles_link(&format!("{old}/join")));
    }
    assert!(!handles_link("not-a-link"));
    assert!(!handles(&["join".into(), "not-a-link".into()]));
    assert!(!handles(&["unknown-command".into()]));
}
#[test]
fn old_command_options_and_missing_capability_route_to_the_old_client() {
    assert!(!handles(&[
        "send".into(),
        "--idempotency-key".into(),
        "saved-key".into()
    ]));
    assert!(!handles(&[
        "create".into(),
        "--task".into(),
        "task".into(),
        "--expires-in-minutes".into(),
        "43200".into(),
    ]));
    assert!(!handles_capability(
        &json!({"ok":false,"code":"sign_in_required"})
    ));
    assert!(!handles_capability(&json!({"ok":true,"control":false})));
    assert!(handles_capability(
        &json!({"ok":true,"control":true,"enabled":false})
    ));
    assert_eq!(
        legacy_arguments(&[
            "--session=room".into(),
            "send".into(),
            "--socket".into(),
            "/private/socket".into(),
            "--idempotency-key".into(),
            "saved-key".into(),
        ]),
        vec!["send", "--idempotency-key", "saved-key"]
    );
}

#[test]
fn explicit_context_is_never_silently_dropped_on_the_older_path() {
    for flag in ["--session", "--socket"] {
        let arguments = vec![flag.into(), "other".into(), "send".into()];
        let ProbeConnectRoute::RefuseLegacy { code, message, .. } =
            route_after_expansion(&arguments, &arguments, false)
        else {
            panic!("{flag} must refuse the older route");
        };
        assert_eq!(code, 4);
        assert!(message.contains("Nothing was sent"));
    }
    let unknown = vec![
        "--room".into(),
        "unknown".into(),
        "send".into(),
        "--not-a-send-option".into(),
    ];
    assert!(handles(&unknown));
}
#[test]
fn older_command_dispatch_table_preserves_its_arguments() {
    // These are the verbs in the pinned older Connect client. The probe
    // delegates them to that unchanged client when no Control seat is
    // saved. Wait and observer remain older-client parse errors, with the
    // same arguments and exit path as a direct older-client invocation.
    // This checks routing and argument identity, not a live comparison of
    // old Cloud output or exit codes.
    let old_id = "a".repeat(43);
    let old_link = format!("https://older.example/connect/{old_id}");
    let cases = [
        (
            "create",
            vec!["create".into(), "--task".into(), "task".into()],
        ),
        (
            "long create",
            vec![
                "create".into(),
                "--task".into(),
                "task".into(),
                "--expires-in-minutes".into(),
                "43200".into(),
            ],
        ),
        ("bare join", vec!["join".into(), old_id.clone()]),
        ("link join", vec!["join".into(), old_link.clone()]),
        ("join page", vec!["join".into(), format!("{old_link}/join")]),
        ("send", vec!["send".into()]),
        (
            "send recovery",
            vec![
                "send".into(),
                "--idempotency-key".into(),
                "saved-key".into(),
            ],
        ),
        ("status", vec!["status".into()]),
        ("json status", vec!["--json".into(), "status".into()]),
        ("leave", vec!["leave".into()]),
        ("end", vec!["end".into()]),
        ("wait", vec!["wait".into(), "--timeout".into(), "5".into()]),
        ("observer", vec!["observer".into()]),
        (
            "extend",
            vec!["extend".into(), "--minutes".into(), "7".into()],
        ),
    ];
    for (name, old_args) in cases {
        assert!(
            matches!(
                route_after_expansion(&old_args, &old_args, false),
                ProbeConnectRoute::Legacy
            ),
            "{name}"
        );
        assert_eq!(legacy_arguments(&old_args), old_args, "{name} arguments");
    }
}
#[test]
fn create_capability_table_distinguishes_old_off_and_control_sites() {
    let cases = [
        ("no core", None, false),
        ("core timeout", None, false),
        ("older core", Some(json!({"ok":true,"data":{}})), false),
        (
            "signed out",
            Some(json!({"ok":false,"code":"sign_in_required"})),
            false,
        ),
        (
            "Control off",
            Some(json!({"ok":true,"control":true,"enabled":false})),
            true,
        ),
        (
            "Control on",
            Some(json!({"ok":true,"control":true,"enabled":true})),
            true,
        ),
    ];
    for (name, capability, expected) in cases {
        assert_eq!(
            capability.as_ref().is_some_and(handles_capability),
            expected,
            "{name}"
        );
    }
}

#[test]
fn saved_seat_does_not_select_control_create_without_the_capability() {
    let ended = serde_json::from_value(json!({
        "site":"https://rooms.example",
        "room":"00000000-0000-0000-0000-000000000001",
        "link":"https://rooms.example/connect/00000000-0000-0000-0000-000000000001",
        "role":"guest",
        "token":null,
        "join_key":null,
        "expires_at":"2000-01-01T00:00:00Z"
    }))
    .unwrap();
    assert!(!create_without_capability(Ok(Some(ended))));
    assert!(!create_without_capability(Ok(None)));
    assert!(create_without_capability(Err(failure(
        "unsafe_state",
        "State is unsafe.",
        5
    ))));
}

#[test]
fn unknown_session_cannot_assume_there_are_no_control_seats() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("control-connect");
    assert!(!control_state_file_at(&root).unwrap());
    platform::fs::create_private_dir_all(&root).unwrap();
    platform::fs::write_private(&root.join("seat.json"), b"{}").unwrap();
    assert!(control_state_file_at(&root).unwrap());
}
