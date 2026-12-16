use super::*;

#[test]
fn definite_join_refusals_clear_pending_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pending.json");
    for code in [
        "connect_full",
        "connect_gone",
        "invalid_request",
        "access_refused",
    ] {
        fs::write(&path, "pending").unwrap();
        discard_definite_join(&path, code).unwrap();
        assert!(!path.exists(), "{code}");
    }
    for code in ["connect_unavailable", "rate_limited"] {
        fs::write(&path, "pending").unwrap();
        discard_definite_join(&path, code).unwrap();
        assert!(path.exists(), "{code}");
    }
    discard_definite_join(&path, "connect_full").unwrap();
    save_state(
        &path,
        &State {
            site: "https://next.example".into(),
            room: "next-room".into(),
            link: "https://next.example/connect/next-room".into(),
            role: "guest".into(),
            token: None,
            join_key: Some("new-key".into()),
            create_key: None,
            create_body: None,
            claim_secret: None,
            expires_at: None,
        },
    )
    .unwrap();
    assert_eq!(
        read_state(&path).unwrap().unwrap().join_key.as_deref(),
        Some("new-key")
    );
}
#[test]
fn uncertain_create_refusals_keep_the_recovery_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pending.json");
    for code in ["invalid_request", "connect_gone", "create_key_conflict"] {
        fs::write(&path, "pending").unwrap();
        discard_definite_create(&path, code).unwrap();
        assert!(!path.exists(), "{code}");
    }
    for code in [
        "connect_unavailable",
        "rate_limited",
        "connect_off",
        "access_refused",
        "account_changed",
    ] {
        fs::write(&path, "pending").unwrap();
        discard_definite_create(&path, code).unwrap();
        assert!(path.exists(), "{code}");
    }
    discard_definite_create(&path, "connect_off").unwrap();
    save_state(
        &path,
        &State {
            site: "https://next.example".into(),
            room: String::new(),
            link: String::new(),
            role: "host".into(),
            token: None,
            join_key: None,
            create_key: Some("new-create-key".into()),
            create_body: Some(json!({"task":"new"})),
            claim_secret: None,
            expires_at: None,
        },
    )
    .unwrap();
    assert_eq!(
        read_state(&path).unwrap().unwrap().create_key.as_deref(),
        Some("new-create-key")
    );
}
#[test]
fn discard_requires_force_and_never_erases_an_active_seat() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pending.json");
    let mut state = State {
        site: "https://site.example".into(),
        room: String::new(),
        link: String::new(),
        role: "host".into(),
        token: None,
        join_key: None,
        create_key: Some("recovery-key".into()),
        create_body: None,
        claim_secret: None,
        expires_at: None,
    };
    save_state(&path, &state).unwrap();
    assert_eq!(
        discard_pending(&path, Some(&state), false)
            .unwrap_err()
            .code,
        "discard_requires_force"
    );
    assert!(path.exists());
    state.token = Some("seat-token".into());
    assert_eq!(
        discard_pending(&path, Some(&state), true).unwrap_err().code,
        "room_active"
    );
    assert!(path.exists());
    state.token = None;
    assert_eq!(
        discard_pending(&path, Some(&state), true).unwrap()["pending"],
        "create"
    );
    assert!(!path.exists());
}
#[test]
fn updating_the_same_session_uses_one_private_cross_process_lock() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("session.json");
    let first = session_lock(&state).unwrap();
    assert_eq!(session_lock(&state).unwrap_err().code, "connect_busy");
    let meta = fs::metadata(state.with_extension("lock")).unwrap();
    assert!(platform::fs::private_to_owner(&meta, 0o077));
    drop(first);
    session_lock(&state).unwrap();
}
#[test]
fn terminal_refusal_cannot_erase_a_replaced_room() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seat.json");
    let state = State {
        site: "https://site.example".into(),
        room: "00000000-0000-0000-0000-000000000002".into(),
        link: String::new(),
        role: "guest".into(),
        token: Some("new-seat".into()),
        join_key: None,
        create_key: None,
        create_body: None,
        claim_secret: None,
        expires_at: None,
    };
    save_state(&path, &state).unwrap();
    let previous = seat_fingerprint(&state.site, &state.room, "old-seat");
    assert!(!clear_matching_seat_at(&path, previous));
    assert!(path.exists());
    let current = seat_fingerprint(&state.site, &state.room, "new-seat");
    assert!(clear_matching_seat_at(&path, current));
    assert!(!path.exists());
}
#[test]
fn claims_with_the_same_room_id_stay_separate_by_site() {
    let dir = tempfile::tempdir().unwrap();
    platform::fs::set_mode(dir.path(), 0o700).unwrap();
    let room = "00000000-0000-0000-0000-000000000001";
    let one = ClaimState {
        site: "https://one.example".into(),
        room: room.into(),
        link: Some(format!("https://one.example/connect/{room}")),
        secret: "one-secret".into(),
        expires_at: None,
    };
    let two = ClaimState {
        site: "https://two.example".into(),
        room: room.into(),
        link: Some(format!("https://two.example/connect/{room}")),
        secret: "two-secret".into(),
        expires_at: None,
    };
    let one_path = claim_path_at(dir.path(), &one.site, room);
    let two_path = claim_path_at(dir.path(), &two.site, room);
    assert_ne!(one_path, two_path);
    save_claim_at(&one_path, &one).unwrap();
    save_claim_at(&two_path, &two).unwrap();
    let found = read_claims_at(dir.path(), room).unwrap();
    assert_eq!(
        select_claim(found.clone(), Some(&one.site), None)
            .unwrap()
            .unwrap()
            .secret,
        "one-secret"
    );
    assert_eq!(
        select_claim(found.clone(), None, two.link.as_deref())
            .unwrap()
            .unwrap()
            .secret,
        "two-secret"
    );
    assert!(select_claim(
        found.clone(),
        None,
        Some("https://wrong.example/connect/00000000-0000-0000-0000-000000000001")
    )
    .unwrap()
    .is_none());
    assert_eq!(
        select_claim(found, None, None).err().unwrap().code,
        "claim_ambiguous"
    );
}
#[test]
fn earlier_room_only_claim_file_remains_readable() {
    let dir = tempfile::tempdir().unwrap();
    platform::fs::set_mode(dir.path(), 0o700).unwrap();
    let room = "00000000-0000-0000-0000-000000000001";
    let path = dir
        .path()
        .join(format!("{:x}.json", Sha256::digest(room.as_bytes())));
    save_claim_at(
        &path,
        &ClaimState {
            site: "https://old.example".into(),
            room: room.into(),
            link: None,
            secret: "old-secret".into(),
            expires_at: None,
        },
    )
    .unwrap();
    let claims = read_claims_at(dir.path(), room).unwrap();
    assert_eq!(
        select_claim(
            claims,
            None,
            Some(&format!("https://old.example/connect/{room}"))
        )
        .unwrap()
        .unwrap()
        .secret,
        "old-secret"
    );
}
#[test]
fn rate_limit_message_does_not_guess_the_cause() {
    let error = rate_limited();
    assert_eq!(error.code, "rate_limited");
    assert_eq!(
        error.message,
        "Connect is temporarily rate limited. Retry later."
    );
}
#[test]
fn opt_out_uses_the_link_rooms_saved_claim_site() {
    let active = State {
        site: "https://active.example".into(),
        room: "active".into(),
        link: String::new(),
        role: "guest".into(),
        token: Some("seat".into()),
        join_key: None,
        create_key: None,
        create_body: None,
        claim_secret: None,
        expires_at: None,
    };
    let claim = ClaimState {
        site: "https://other.example".into(),
        room: "other".into(),
        link: None,
        secret: "claim".into(),
        expires_at: None,
    };
    assert_eq!(
        optout_site(Some(&active), "other", Some(&claim)).unwrap(),
        "https://other.example"
    );
    assert_eq!(
        optout_site(Some(&active), "active", Some(&claim)).unwrap(),
        "https://active.example"
    );
}
#[test]
fn piped_older_links_get_a_secret_free_refusal_for_every_link_command() {
    let secret_link = "https://old.example/connect/secret-room";
    for command in [
        vec!["join", "-", "--name", "guest"],
        vec!["claim", "-"],
        vec!["opt-out", "-"],
    ] {
        for json in [false, true] {
            let mut arguments: Vec<String> = command.iter().map(|part| (*part).into()).collect();
            if json {
                arguments.insert(0, "--json".into());
            }
            let mut expanded = arguments.clone();
            let link_position = expanded.iter().position(|part| part == "-").unwrap();
            expanded[link_position] = secret_link.into();
            let ProbeConnectRoute::RefusePipedLegacy {
                code,
                json: emitted_json,
                message: output,
            } = route_after_expansion(&arguments, &expanded, false)
            else {
                panic!("piped older link must be refused");
            };
            assert_eq!(code, 5);
            assert_eq!(emitted_json, json);
            assert!(!output.contains(secret_link));
            if json {
                let parsed: Value = serde_json::from_str(&output).unwrap();
                assert_eq!(parsed["error"]["code"], "legacy_link");
            } else {
                assert!(output.starts_with("legacy_link: "));
            }
            assert!(matches!(
                route_after_expansion(&arguments, &expanded, true),
                ProbeConnectRoute::Control
            ));
        }
    }
    let argument_link = vec![
        "join".into(),
        secret_link.into(),
        "--name".into(),
        "guest".into(),
    ];
    assert!(matches!(
        route_after_expansion(&argument_link, &argument_link, false),
        ProbeConnectRoute::Legacy
    ));
}
