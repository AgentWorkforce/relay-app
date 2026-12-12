use super::poll::Backoff;
use super::*;
const TICKET: &str = "1_00000000-0000-4000-8000-000000000001";
fn client() -> Client {
    let (foreground, _) = watch::channel(None);
    Client {
        args: Arguments {
            binding: Binding {
                site_url: "https://agentrelay.com".into(),
                workspace_id: "workspace".into(),
                account_id: "person".into(),
            },
            generation: "generation".into(),
            runtime: "/runtime".into(),
            socket: "/no-such-relay-fixture.sock".into(),
        },
        child: 42,
        child_identity: None,
        server: Arc::new(socket::Server::current().unwrap()),
        foreground,
        tickets: Default::default(),
        settled: Default::default(),
        receipts: Default::default(),
        stopped: Default::default(),
        sequence: Default::default(),
    }
}
#[test]
fn native_stop_suspends_wake_until_the_person_starts_another_turn() {
    let client = client();
    client.observe(Some(("exact-chat".into(), true, 1)));
    assert_eq!(
        *client.foreground.borrow(),
        Some(("exact-chat".into(), true, 1))
    );
    client.native_input("session/cancel");
    client.observe(Some(("exact-chat".into(), true, 1)));
    assert!(client.foreground.borrow().is_none());
    client.native_input("session/request_permission");
    client.observe(Some(("exact-chat".into(), true, 1)));
    assert!(client.foreground.borrow().is_none());
    client.native_input("session/prompt");
    client.observe(Some(("exact-chat".into(), true, 1)));
    assert!(
        client.foreground.borrow().is_none(),
        "a rejected prompt cannot resume wake-up"
    );
    client.native_prompt_accepted();
    client.observe(Some(("exact-chat".into(), false, 1)));
    assert_eq!(
        *client.foreground.borrow(),
        Some(("exact-chat".into(), false, 1))
    );
    client.observe(Some(("exact-chat".into(), true, 1)));
    assert_eq!(
        *client.foreground.borrow(),
        Some(("exact-chat".into(), true, 1))
    );
}
#[tokio::test]
async fn a_saved_ticket_cannot_authorize_another_chat_message_or_body() {
    let client = client();
    client.tickets.lock().unwrap().insert(
        TICKET.into(),
        Ticket {
            session: "exact-chat".into(),
            delivery: "delivery".into(),
            digest: digest("original"),
            message: "original-message".into(),
            finished: None,
            foreground_generation: 1,
        },
    );
    assert!(client
        .ticket(&Relay {
            session: "exact-chat".into(),
            ticket: TICKET.into(),
            message: "original-message".into(),
            text: "original".into(),
            foreground_generation: 1,
        })
        .is_some());
    for (sid, message, text) in [
        ("other-chat", "original-message", "original"),
        ("exact-chat", "other-message", "original"),
        ("exact-chat", "original-message", "changed"),
    ] {
        assert!(client
            .ticket(&Relay {
                session: sid.into(),
                ticket: TICKET.into(),
                message: message.into(),
                text: text.into(),
                foreground_generation: 1,
            })
            .is_none());
        assert!(
            !client
                .submit(&Relay {
                    session: sid.into(),
                    ticket: TICKET.into(),
                    message: message.into(),
                    text: text.into(),
                    foreground_generation: 1,
                })
                .await
        );
    }
    assert!(client.receipts.lock().unwrap().is_empty());
}
#[tokio::test]
async fn completed_deliveries_release_resources_beyond_the_old_lifetime_cap() {
    let client = client();
    for index in 0..600 {
        let ticket = client.next_ticket().unwrap();
        assert!(ticket.starts_with(&format!("{}_", index + 1)));
        client.tickets.lock().unwrap().insert(
            ticket.clone(),
            Ticket {
                session: "exact-chat".into(),
                delivery: format!("delivery-{index}"),
                digest: digest("original"),
                message: format!("message-{index}"),
                finished: None,
                foreground_generation: 1,
            },
        );
        // Exercise the same receipt completion/removal path as polling.
        client.complete(&ticket, Delivery::Inserted, true);
        assert_eq!(
            client.outcome(&ticket).await,
            Some((Delivery::Inserted, true))
        );
        assert!(client.tickets.lock().unwrap().is_empty());
        let task = tokio::spawn(async {});
        while !task.is_finished() {
            tokio::task::yield_now().await;
        }
        client.track_receipt(task);
        assert!(client.receipts.lock().unwrap().len() <= 1);
    }
}
#[tokio::test]
async fn stale_receipt_notification_does_not_drop_an_unfinished_ticket() {
    let client = client();
    client.tickets.lock().unwrap().insert(
        TICKET.into(),
        Ticket {
            session: "exact-chat".into(),
            delivery: "delivery".into(),
            digest: digest("text"),
            message: "message".into(),
            finished: None,
            foreground_generation: 1,
        },
    );
    client.settled.notify_one();
    assert!(
        tokio::time::timeout(Duration::from_millis(20), client.outcome(TICKET))
            .await
            .is_err()
    );
    assert_eq!(client.tickets.lock().unwrap().len(), 1);
    client.complete(TICKET, Delivery::NotSubmitted, true);
    assert_eq!(
        client.outcome(TICKET).await,
        Some((Delivery::NotSubmitted, true))
    );
}
#[test]
fn unavailable_polling_uses_a_bounded_backoff_and_resets_after_delivery() {
    let mut retry = Backoff::default();
    let seconds: Vec<_> = (0..8).map(|_| retry.next().as_secs()).collect();
    assert_eq!(seconds, [1, 2, 4, 8, 16, 30, 30, 30]);
    retry.reset();
    assert_eq!(retry.next(), Duration::from_secs(1));
}
#[test]
fn ticket_sequences_are_shared_by_clones_start_at_one_and_never_reuse_numbers() {
    let client = client();
    let mut jobs = Vec::new();
    for _ in 0..32 {
        let client = client.clone();
        jobs.push(std::thread::spawn(move || client.next_ticket().unwrap()));
    }
    let mut sequences = jobs
        .into_iter()
        .map(|job| {
            let ticket = job.join().unwrap();
            let (sequence, random) = ticket.split_once('_').unwrap();
            assert_eq!(random.len(), 36);
            sequence.parse::<u64>().unwrap()
        })
        .collect::<Vec<_>>();
    sequences.sort_unstable();
    assert_eq!(sequences, (1..=32).collect::<Vec<_>>());
    assert!(client.next_ticket().unwrap().starts_with("33_"));
}
#[test]
fn ticket_sequence_exhaustion_fails_closed_without_wrapping_or_resetting() {
    let client = client();
    client.sequence.store(u64::MAX - 1, Ordering::Release);
    assert!(client
        .next_ticket()
        .unwrap()
        .starts_with(&format!("{}_", u64::MAX)));
    assert!(client.next_ticket().is_none());
    assert!(client.clone().next_ticket().is_none());
    assert_eq!(client.sequence.load(Ordering::Acquire), u64::MAX);
}
#[test]
fn managed_arguments_refuse_duplicates_missing_and_nonabsolute_paths() {
    let args: Vec<String> = [
        "--site",
        "https://agentrelay.com",
        "--workspace",
        "workspace",
        "--account",
        "person",
        "--generation",
        "generation",
        "--runtime",
        "/Applications/Devin.app/bin/devin",
        "--socket",
        "/private/session.sock",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert!(arguments(&args).is_some());
    assert!(arguments(&args[..10]).is_none());
    let mut bad = args.clone();
    bad[10] = "--runtime".into();
    assert!(arguments(&bad).is_none());
    let mut bad = args;
    bad[11] = "relative.sock".into();
    assert!(arguments(&bad).is_none());
}

#[tokio::test]
async fn a_poll_response_from_before_same_session_human_idle_aba_is_discarded() {
    let client = client();
    client.observe(Some(("exact-chat".into(), true, 1)));
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
    let pending = {
        let client = client.clone();
        tokio::spawn(async move {
            client
                .current_poll("exact-chat", 1, async {
                    entered_tx.send(()).unwrap();
                    reply_rx.await.unwrap()
                })
                .await
        })
    };
    entered_rx.await.unwrap();
    client.native_input("session/cancel");
    client.native_prompt_accepted();
    client.observe(Some(("exact-chat".into(), false, 2)));
    client.observe(Some(("exact-chat".into(), true, 3)));
    reply_tx
        .send(Some(
            json!({"offers":[{"delivery_id":"old","message_id":"old","text":"peer"}]}),
        ))
        .unwrap();
    assert!(pending.await.unwrap().is_none());
    assert!(client.tickets.lock().unwrap().is_empty());
    let fresh = Some(json!({"offers":[]}));
    assert_eq!(
        client
            .current_poll("exact-chat", 3, std::future::ready(fresh.clone()))
            .await,
        Some(fresh)
    );
}

#[test]
fn a_ticket_cannot_be_relabelled_with_a_new_foreground_generation() {
    let client = client();
    client.observe(Some(("exact-chat".into(), true, 3)));
    client.tickets.lock().unwrap().insert(
        TICKET.into(),
        Ticket {
            session: "exact-chat".into(),
            delivery: "delivery".into(),
            digest: digest("original"),
            message: "message".into(),
            finished: None,
            foreground_generation: 1,
        },
    );
    let mut work = Relay {
        session: "exact-chat".into(),
        ticket: TICKET.into(),
        message: "message".into(),
        text: "original".into(),
        foreground_generation: 1,
    };
    assert!(!client.foreground_current(&work));
    assert!(client.ticket(&work).is_some());
    work.foreground_generation = 3;
    assert!(client.foreground_current(&work));
    assert!(client.ticket(&work).is_none());
}
