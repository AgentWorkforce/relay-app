//! A direct-only site: Control hands out upload credentials and the
//! receiver has no batch route (it answers a batch POST 404). A batch must
//! then never be failed as evidence the receiver does not take: the 404
//! leaves it for a retry, a retry after an earlier verdict sends what is
//! left of it as an object, and a send that cannot go direct now waits for
//! a later pass instead of posting again.
use super::*;
use agent_relay_desktop_core::history::delivery::PreparedPayload;
use worker::ReceiverContext;

/// Control from `control`, admission from `admitted`, every PUT stored, and
/// a 404 for the batch route (and anything else).
fn direct_only(control: Route, admitted: Route) -> FakeS3 {
    let mut routes = [control, stored(), admitted];
    let mut counts = [0; 3];
    FakeS3::serve(move |base, request| {
        let route = match (request.method.as_str(), request.path()) {
            ("POST", CREDENTIALS) => 0,
            ("PUT", _) => 1,
            ("GET", "/v1/delivery/admission") => 2,
            _ => return error(404, "not_found"),
        };
        counts[route] += 1;
        routes[route](base, counts[route] - 1, request)
    })
}

/// The batch a stored object carries.
fn put_batch(put: &Request) -> HistoryExportBatch {
    let body = zstd::bulk::decompress(&put.body, 16 << 20).unwrap();
    let request: Value = serde_json::from_slice(&body).unwrap();
    serde_json::from_value(request["batch"].clone()).unwrap()
}

fn ids(batch: &HistoryExportBatch, at: &[usize]) -> Vec<String> {
    at.iter()
        .map(|&index| batch.records[index].revision_id.clone())
        .collect()
}

/// The batch route's 404 is not the batch's verdict on a site that hands
/// out credentials: the send is left for a retry, and the retry, which
/// carries the earlier verdict, puts only the revisions still undecided,
/// as the child batch the batch route would have posted. The earlier
/// accepted revision stays accepted and the provisional rejection is
/// suppressed, as a batch-route retry merges them.
#[test]
fn a_retry_after_a_partial_verdict_sends_what_is_left_as_an_object() {
    isolated(
        "direct_s3::direct_only::a_retry_after_a_partial_verdict_sends_what_is_left_as_an_object",
        |home| {
            let batch = batch();
            let prepared = prepare(batch.clone()).unwrap();
            let fake = direct_only(grants(), admits());
            auth(home, &fake.base, "org-fixture");
            let receiver = direct(&fake.base);
            let accepted = ids(&batch, &[0]);
            let rejected = ids(&batch, &[1]);
            let context = ReceiverContext {
                accepted_revision_ids: &accepted,
                rejected_revision_ids: &rejected,
                ..context(&batch)
            };
            let waiting = receiver.send(&prepared, &batch, &context).unwrap_err();
            assert_eq!(waiting.failure, DeliveryFailure::Transient);
            assert_eq!(waiting.upload, None);

            let ack = receiver.send(&prepared, &batch, &context).unwrap();
            assert_eq!(ack.batch_id, batch.batch_id);
            assert_eq!(ack.acceptance_level, AcceptanceLevel::Queued);
            assert_eq!(ack.accepted_revision_ids, ids(&batch, &[0, 2]));
            assert_eq!(ack.suppressed_revision_ids, rejected);
            assert!(ack.rejected_revision_ids.is_empty());
            assert!(ack.isolation_frontier.is_empty());

            let requests = fake.join();
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
            let puts: Vec<_> = requests.iter().filter(|r| r.method == "PUT").collect();
            assert_eq!(puts.len(), 1);
            let sent = put_batch(puts[0]);
            let child = super::super::isolation_child(&batch, &batch.records[2..]);
            assert_eq!(sent.batch_id, child.batch_id);
            assert_eq!(sent.records, child.records);
            // The remainder goes under the child batch's own key.
            assert_eq!(
                puts[0].target.replace("%3D", "="),
                format!(
                    "/fixture-bucket/{PREFIX}{}",
                    relative_key(&batch.origin_id, &child.batch_id, &puts[0].body)
                )
            );
        },
    );
}

/// Revisions on the isolation frontier are still undecided: they go in the
/// remainder object with the rest, and the frontier is cleared.
#[test]
fn a_retry_with_an_isolation_frontier_puts_the_frontier_too() {
    isolated(
        "direct_s3::direct_only::a_retry_with_an_isolation_frontier_puts_the_frontier_too",
        |home| {
            let batch = batch();
            let prepared = prepare(batch.clone()).unwrap();
            let fake = direct_only(grants(), admits());
            auth(home, &fake.base, "org-fixture");
            let receiver = direct(&fake.base);
            let accepted = ids(&batch, &[0]);
            let frontier = [delivery::IsolationTask {
                revision_ids: ids(&batch, &[1, 2]),
                rejected: true,
            }];
            let context = ReceiverContext {
                accepted_revision_ids: &accepted,
                isolation_frontier: &frontier,
                ..context(&batch)
            };
            // The frontier's posted half answers 404: the split it made is
            // kept, nothing more is accepted, and the route is noted absent.
            let split = receiver.send(&prepared, &batch, &context).unwrap();
            assert_eq!(split.accepted_revision_ids, accepted);
            assert_eq!(split.isolation_frontier.len(), 2);
            let ack = receiver.send(&prepared, &batch, &context).unwrap();
            assert_eq!(ack.accepted_revision_ids, ids(&batch, &[0, 1, 2]));
            assert!(ack.isolation_frontier.is_empty());
            let requests = fake.join();
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
            let put = requests.iter().find(|r| r.method == "PUT").unwrap();
            assert_eq!(put_batch(put).records, batch.records[1..]);
        },
    );
}

/// Every revision decided already: nothing is put or posted, and the
/// batch is settled from the earlier verdict alone.
#[test]
fn a_retry_with_nothing_left_settles_without_a_request() {
    isolated(
        "direct_s3::direct_only::a_retry_with_nothing_left_settles_without_a_request",
        |home| {
            let batch = batch();
            let prepared = prepare(batch.clone()).unwrap();
            let fake = direct_only(grants(), admits());
            auth(home, &fake.base, "org-fixture");
            let receiver = direct(&fake.base);
            // Learn the site is direct-only from a first send's fallback.
            let partial = ids(&batch, &[0]);
            let learning = ReceiverContext {
                accepted_revision_ids: &partial,
                ..context(&batch)
            };
            receiver.send(&prepared, &batch, &learning).unwrap_err();
            let accepted = ids(&batch, &[0, 1]);
            let suppressed = ids(&batch, &[2]);
            let context = ReceiverContext {
                accepted_revision_ids: &accepted,
                suppressed_revision_ids: &suppressed,
                ..context(&batch)
            };
            let ack = receiver.send(&prepared, &batch, &context).unwrap();
            assert_eq!(ack.accepted_revision_ids, accepted);
            assert_eq!(ack.suppressed_revision_ids, suppressed);
            let requests = fake.join();
            assert_eq!(count(&requests, "PUT", "/"), 0);
            assert_eq!(count(&requests, "POST", CREDENTIALS), 0);
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
        },
    );
}

/// A remainder object still pending keeps its key; the pass that finds it
/// admitted acknowledges the remainder merged with the earlier verdict.
#[test]
fn a_pending_remainder_is_acknowledged_with_the_earlier_verdict() {
    isolated(
        "direct_s3::direct_only::a_pending_remainder_is_acknowledged_with_the_earlier_verdict",
        |home| {
            let batch = batch();
            let prepared = prepare(batch.clone()).unwrap();
            let fake = direct_only(
                grants(),
                Box::new(|_, at, request| {
                    admission(request, if at < 3 { "pending" } else { "admitted" }, None)
                }),
            );
            auth(home, &fake.base, "org-fixture");
            let receiver = direct(&fake.base);
            let accepted = ids(&batch, &[0]);
            let context = ReceiverContext {
                accepted_revision_ids: &accepted,
                ..context(&batch)
            };
            receiver.send(&prepared, &batch, &context).unwrap_err();
            let pending = receiver.send(&prepared, &batch, &context).unwrap_err();
            assert_eq!(pending.failure, DeliveryFailure::Transient);
            let Some(StoredUpload::Pending(key)) = pending.upload else {
                panic!("no key kept: {:?}", pending.upload);
            };
            let resumed = ReceiverContext {
                upload_key: Some(&key),
                ..context
            };
            let ack = receiver.send(&prepared, &batch, &resumed).unwrap();
            assert_eq!(ack.batch_id, batch.batch_id);
            assert_eq!(ack.accepted_revision_ids, ids(&batch, &[0, 1, 2]));
            assert_eq!(ack.acceptance_level, AcceptanceLevel::Queued);
            let requests = fake.join();
            assert_eq!(count(&requests, "PUT", "/"), 1);
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
        },
    );
}

/// Every way a send declines to go direct (Control off, busy, rate
/// limiting, or answering what this build cannot use) leaves the batch for
/// a later pass on a direct-only site, and never posts it again. A first
/// send learns the site is direct-only the same way.
#[test]
fn a_send_that_cannot_go_direct_waits_instead_of_posting() {
    isolated(
        "direct_s3::direct_only::a_send_that_cannot_go_direct_waits_instead_of_posting",
        |home| {
            let batch = batch();
            let prepared = prepare(batch.clone()).unwrap();
            for reply in [
                error(404, "history_upload_direct_off"),
                error(503, "upload_credentials_unavailable"),
                error(429, "rate_limited").with("Retry-After", "120"),
                Reply::json(200, json!({"contract":CONTRACT,"kind":"presigned"})),
            ] {
                let fake = direct_only(Box::new(move |_, _, _| reply.clone()), unreached());
                auth(home, &fake.base, "org-fixture");
                let receiver = direct(&fake.base);
                for _ in 0..3 {
                    let result = receiver.send(&prepared, &batch, &context(&batch));
                    assert_eq!(failure(result), DeliveryFailure::Transient);
                }
                let requests = fake.join();
                assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
                assert_eq!(count(&requests, "PUT", "/"), 0);
            }
        },
    );
}

/// Once Control hands out credentials again, the batch that waited goes
/// direct.
#[test]
fn a_batch_that_waited_goes_direct_once_control_grants() {
    isolated(
        "direct_s3::direct_only::a_batch_that_waited_goes_direct_once_control_grants",
        |home| {
            let batch = batch();
            let prepared = prepare(batch.clone()).unwrap();
            let fake = direct_only(
                Box::new(|base, at, _| match at {
                    0 => error(503, "upload_credentials_unavailable"),
                    _ => Reply::json(200, sts(base, "fixture-session-token")),
                }),
                admits(),
            );
            auth(home, &fake.base, "org-fixture");
            let receiver = direct(&fake.base);
            let waiting = receiver.send(&prepared, &batch, &context(&batch));
            assert_eq!(failure(waiting), DeliveryFailure::Transient);
            let ack = receiver.send(&prepared, &batch, &context(&batch)).unwrap();
            assert_eq!(ack.acceptance_level, AcceptanceLevel::Queued);
            assert_eq!(ack.accepted_revision_ids, ids(&batch, &[0, 1, 2]));
            let requests = fake.join();
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
            assert_eq!(count(&requests, "PUT", "/"), 1);
        },
    );
}

/// On a site with a batch route, a retry after a partial verdict still
/// resumes on the batch route, as before.
#[test]
fn a_site_with_a_batch_route_still_resumes_a_retry_there() {
    isolated(
        "direct_s3::direct_only::a_site_with_a_batch_route_still_resumes_a_retry_there",
        |home| {
            let batch = batch();
            let prepared = prepare(batch.clone()).unwrap();
            let fake = serve(unreached(), unreached(), unreached());
            auth(home, &fake.base, "org-fixture");
            let accepted = ids(&batch, &[0]);
            let context = ReceiverContext {
                accepted_revision_ids: &accepted,
                ..context(&batch)
            };
            let ack = direct(&fake.base)
                .send(&prepared, &batch, &context)
                .unwrap();
            assert_eq!(ack.acceptance_level, AcceptanceLevel::Durable);
            let requests = fake.join();
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
        },
    );
}

/// A drain of pending batches after the site showed it has no batch route:
/// the retry that learned it, the fresh batches queued behind it, and a
/// later retry after a partial verdict all go as objects, each under its
/// own batch with exactly its own records. The batch route is asked once,
/// by the send that learned it is absent, and never again.
#[test]
fn a_pending_batch_drain_after_the_404_puts_every_batch_and_posts_none() {
    isolated(
        "direct_s3::direct_only::a_pending_batch_drain_after_the_404_puts_every_batch_and_posts_none",
        |home| {
            let batch = batch();
            let records = &batch.records;
            let fresh = [
                super::super::isolation_child(&batch, &records[..2]),
                super::super::isolation_child(&batch, &[records[0].clone(), records[2].clone()]),
            ];
            let fake = direct_only(grants(), admits());
            auth(home, &fake.base, "org-fixture");
            let receiver = direct(&fake.base);
            let accepted = ids(&batch, &[0]);
            let retry = ReceiverContext {
                accepted_revision_ids: &accepted,
                ..context(&batch)
            };
            let prepared = prepare(batch.clone()).unwrap();
            let waiting = receiver.send(&prepared, &batch, &retry);
            assert_eq!(failure(waiting), DeliveryFailure::Transient);

            let ack = receiver.send(&prepared, &batch, &retry).unwrap();
            assert_eq!(ack.accepted_revision_ids, ids(&batch, &[0, 1, 2]));
            for pending in &fresh {
                let prepared = prepare(pending.clone()).unwrap();
                let ack = receiver.send(&prepared, pending, &context(pending)).unwrap();
                assert_eq!(ack.batch_id, pending.batch_id);
                assert_eq!(ack.acceptance_level, AcceptanceLevel::Queued);
                assert_eq!(ack.accepted_revision_ids, ids(pending, &[0, 1]));
            }
            let later = &fresh[1];
            let accepted = ids(later, &[0]);
            let partial = ReceiverContext {
                accepted_revision_ids: &accepted,
                ..context(later)
            };
            let prepared = prepare(later.clone()).unwrap();
            let ack = receiver.send(&prepared, later, &partial).unwrap();
            assert_eq!(ack.accepted_revision_ids, ids(later, &[0, 1]));

            let requests = fake.join();
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
            let puts: Vec<_> = requests.iter().filter(|r| r.method == "PUT").collect();
            let expected = [
                super::super::isolation_child(&batch, &records[1..]),
                fresh[0].clone(),
                fresh[1].clone(),
                super::super::isolation_child(later, &later.records[1..]),
            ];
            assert_eq!(puts.len(), expected.len());
            for (put, expected) in puts.iter().zip(&expected) {
                let sent = put_batch(put);
                assert_eq!(sent.batch_id, expected.batch_id);
                assert_eq!(sent.records, expected.records);
            }
        },
    );
}

/// A Retry re-tests the provisional rejections a remainder object was
/// stored after, so that object no longer holds what is left: its key goes
/// with them and the next pass stores the whole batch afresh. Admission of
/// the old object never acknowledges a revision it does not hold.
#[test]
fn a_retry_stores_what_is_left_afresh_instead_of_settling_the_older_remainder() {
    isolated(
        "direct_s3::direct_only::a_retry_stores_what_is_left_afresh_instead_of_settling_the_older_remainder",
        |home| {
            let (_directory, path, conn, job_id) = queue();
            let fake = direct_only(
                Box::new(|base, at, _| match at {
                    0 => error(503, "upload_credentials_unavailable"),
                    _ => Reply::json(200, sts(base, "fixture-session-token")),
                }),
                Box::new(|_, at, request| match at {
                    0..=2 => admission(request, "pending", None),
                    _ => admission(request, "admitted", None),
                }),
            );
            auth(home, &fake.base, "org-fixture");
            let receiver = direct(&fake.base);
            drain_at(&path, &receiver, 0);
            let (batch_id, payload): (String, String) = conn
                .query_row(
                    "SELECT id,payload FROM delivery_batches WHERE job_id=?",
                    [&job_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            let batch: HistoryExportBatch = serde_json::from_str(&payload).unwrap();
            // An earlier verdict provisionally rejected the first revision.
            conn.execute(
                "UPDATE delivery_batches SET rejected_revision_ids=? WHERE id=?",
                params![serde_json::to_string(&ids(&batch, &[0])).unwrap(), batch_id],
            )
            .unwrap();
            drain_at(&path, &receiver, DAY_MS);
            let kept = batches(&conn, &job_id);
            assert!(kept[0].1.is_some(), "the remainder object is pending");

            let now = worker::system_clock() + DAY_MS;
            assert!(delivery::retry_requested(&conn, &job_id, now).unwrap());
            let (rejected, key): (String, Option<String>) = conn
                .query_row(
                    "SELECT rejected_revision_ids,upload_key FROM delivery_batches WHERE id=?",
                    [&batch_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!(rejected, "[]");
            assert_eq!(key, None, "the remainder's key goes with the verdict");

            drain_at(&path, &receiver, DAY_MS);
            let status = delivery::status(&conn, &job_id).unwrap();
            assert_eq!(status.acknowledged_records, 3);
            drop(conn);
            let requests = fake.join();
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
            let puts: Vec<_> = requests.iter().filter(|r| r.method == "PUT").collect();
            assert_eq!(puts.len(), 2);
            assert_eq!(put_batch(puts[0]).records, batch.records[1..]);
            assert_eq!(put_batch(puts[1]).records, batch.records, "the retry puts all");
        },
    );
}

/// The object a key names is settled only for the revisions it holds: a
/// pending remainder whose earlier verdict has since been reset is
/// forgotten, unasked, and the batch waits for a pass that stores what is
/// left now.
#[test]
fn a_pending_remainder_whose_verdict_was_reset_is_forgotten_not_settled() {
    isolated(
        "direct_s3::direct_only::a_pending_remainder_whose_verdict_was_reset_is_forgotten_not_settled",
        |home| {
            let batch = batch();
            let prepared = prepare(batch.clone()).unwrap();
            let fake = direct_only(unreached(), unreached());
            auth(home, &fake.base, "org-fixture");
            let child = super::super::isolation_child(&batch, &batch.records[1..]);
            let key = format!(
                "{PREFIX}{}",
                relative_key(&batch.origin_id, &child.batch_id, b"remainder")
            );
            let context = ReceiverContext {
                upload_key: Some(&key),
                ..context(&batch)
            };
            let forgotten = direct(&fake.base)
                .send(&prepared, &batch, &context)
                .unwrap_err();
            assert_eq!(forgotten.failure, DeliveryFailure::Transient);
            assert_eq!(forgotten.upload, Some(StoredUpload::Forgotten));
            assert!(fake.join().is_empty());
        },
    );
}

/// What is left of a batch presents only its own sessions' grants: once the
/// session a grant was for is decided, the remainder goes as an object. A
/// remainder that still needs a grant cannot go as one, and on a site with
/// no batch route it is set aside instead of posted to a route not there.
#[test]
fn a_remainder_goes_direct_unless_it_still_needs_a_grant() {
    isolated(
        "direct_s3::direct_only::a_remainder_goes_direct_unless_it_still_needs_a_grant",
        |home| {
            let batch = batch();
            let mut body: Value =
                serde_json::from_str(&prepare(batch.clone()).unwrap().body).unwrap();
            let session = batch.records[0].session_id.clone().unwrap();
            body["acquisition"] = json!([{"source": batch.records[0].source, "sessionId": session,
                "grantId": "00000000-0000-4000-8000-000000000001", "ownerEpoch": "1",
                "grant": format!("rhg_{}", "00000001".repeat(8))}]);
            let body = body.to_string();
            let prepared = PreparedPayload {
                sha256: format!("{:x}", Sha256::digest(body.as_bytes())),
                body,
                ..prepare(batch.clone()).unwrap()
            };
            let fake = direct_only(grants(), admits());
            auth(home, &fake.base, "org-fixture");
            let receiver = direct(&fake.base);
            let granted_decided = ids(&batch, &[0]);
            let retry = ReceiverContext {
                accepted_revision_ids: &granted_decided,
                ..context(&batch)
            };
            let waiting = receiver.send(&prepared, &batch, &retry);
            assert_eq!(failure(waiting), DeliveryFailure::Transient);
            let ack = receiver.send(&prepared, &batch, &retry).unwrap();
            assert_eq!(ack.accepted_revision_ids, ids(&batch, &[0, 1, 2]));

            let other_decided = ids(&batch, &[1]);
            let needs_grant = ReceiverContext {
                accepted_revision_ids: &other_decided,
                ..context(&batch)
            };
            let aside = receiver.send(&prepared, &batch, &needs_grant);
            assert_eq!(failure(aside), DeliveryFailure::UnsupportedEvidence);

            let requests = fake.join();
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
            let puts: Vec<_> = requests.iter().filter(|r| r.method == "PUT").collect();
            assert_eq!(puts.len(), 1);
            assert_eq!(put_batch(puts[0]).records, batch.records[1..]);
        },
    );
}

/// With no batch route to fall back on, a session that cannot be read is
/// the reconnect it is: the send says so instead of waiting.
#[test]
fn a_direct_only_send_without_a_session_asks_for_sign_in() {
    isolated(
        "direct_s3::direct_only::a_direct_only_send_without_a_session_asks_for_sign_in",
        |home| {
            let batch = batch();
            let prepared = prepare(batch.clone()).unwrap();
            let fake = direct_only(
                Box::new(|_, _, _| error(503, "upload_credentials_unavailable")),
                unreached(),
            );
            auth(home, &fake.base, "org-fixture");
            let receiver = direct(&fake.base);
            let waiting = receiver.send(&prepared, &batch, &context(&batch));
            assert_eq!(failure(waiting), DeliveryFailure::Transient);
            std::fs::remove_dir_all(home.join("stages")).unwrap();
            let signed_out = receiver.send(&prepared, &batch, &context(&batch));
            assert_eq!(failure(signed_out), DeliveryFailure::AuthenticationRequired);
            let requests = fake.join();
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
            assert_eq!(count(&requests, "POST", CREDENTIALS), 1);
        },
    );
}

/// A batch route that disappears while a rejected batch is being isolated
/// keeps what the isolation already settled: the siblings accepted before
/// the 404 stay accepted, and only the rest is left for a direct pass.
#[test]
fn an_isolation_cut_short_by_the_404_keeps_its_progress() {
    isolated(
        "direct_s3::direct_only::an_isolation_cut_short_by_the_404_keeps_its_progress",
        |home| {
            let batch = batch();
            let prepared = prepare(batch.clone()).unwrap();
            let mut posts = 0;
            let fake =
                FakeS3::serve(
                    move |_, request| match (request.method.as_str(), request.path()) {
                        ("POST", CREDENTIALS) => error(404, "history_upload_direct_off"),
                        ("POST", "/v1/delivery/batches") => {
                            posts += 1;
                            let sent: HistoryExportBatch =
                                serde_json::from_value(request.json()["batch"].clone()).unwrap();
                            match posts {
                                1 => error(422, "invalid_record"),
                                2 => Reply::json(200, accepted(&sent)),
                                _ => error(404, "not_found"),
                            }
                        }
                        _ => error(404, "not_found"),
                    },
                );
            auth(home, &fake.base, "org-fixture");
            let ack = direct(&fake.base)
                .send(&prepared, &batch, &context(&batch))
                .unwrap();
            assert_eq!(ack.accepted_revision_ids, ids(&batch, &[0]));
            assert_eq!(ack.isolation_frontier.len(), 1);
            assert_eq!(ack.isolation_frontier[0].revision_ids, ids(&batch, &[1, 2]));
            let requests = fake.join();
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 3);
        },
    );
}

/// Saved progress that is only an isolation frontier (nothing accepted or
/// rejected yet) sends the whole batch as a remainder object under its
/// child batch. While its admission is still pending, later passes ask
/// about that object: they neither forget it nor store another, even after
/// a restart (a new receiver, its session and grants dropped) when a new
/// grant would name a newer witness.
#[test]
fn a_frontier_only_remainder_is_asked_about_until_admitted_never_stored_again() {
    isolated(
        "direct_s3::direct_only::a_frontier_only_remainder_is_asked_about_until_admitted_never_stored_again",
        |home| {
            let (_directory, path, conn, job_id) = queue();
            let fake = direct_only(
                Box::new(|base, at, _| match at {
                    0 => error(503, "upload_credentials_unavailable"),
                    _ => {
                        let mut grant = sts(base, "fixture-session-token");
                        grant["witnessSeq"] = json!(7 + at);
                        Reply::json(200, grant)
                    }
                }),
                Box::new(|_, at, request| match at {
                    0..=5 => admission(request, "pending", None),
                    _ => admission(request, "admitted", None),
                }),
            );
            auth(home, &fake.base, "org-fixture");
            let receiver = direct(&fake.base);
            drain_at(&path, &receiver, 0);
            let (batch_id, payload): (String, String) = conn
                .query_row(
                    "SELECT id,payload FROM delivery_batches WHERE job_id=?",
                    [&job_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            let batch: HistoryExportBatch = serde_json::from_str(&payload).unwrap();
            // An isolation cut short before any child was decided.
            let frontier = json!([{"revision_ids": ids(&batch, &[0, 1, 2]), "rejected": false}]);
            conn.execute(
                "UPDATE delivery_batches SET isolation_frontier=? WHERE id=?",
                params![frontier.to_string(), batch_id],
            )
            .unwrap();
            drain_at(&path, &receiver, DAY_MS);
            let stored = batches(&conn, &job_id)[0].1.clone().expect("pending object");
            // Each later pass is a restart: a grant asked now would name a
            // newer witness, so a second object would go under another key.
            drop(receiver);
            drain_at(&path, &direct(&fake.base), 2 * DAY_MS);
            assert_eq!(batches(&conn, &job_id)[0].1.as_ref(), Some(&stored), "still asked about");
            drain_at(&path, &direct(&fake.base), 3 * DAY_MS);
            let status = delivery::status(&conn, &job_id).unwrap();
            assert_eq!(status.acknowledged_records, 3);
            drop(conn);
            let requests = fake.join();
            let puts: Vec<_> = requests.iter().filter(|r| r.method == "PUT").collect();
            assert_eq!(puts.len(), 1, "one object, never stored again");
            let sent = put_batch(puts[0]);
            assert_eq!(sent.batch_id, super::super::isolation_child(&batch, &batch.records).batch_id);
            assert_eq!(sent.records, batch.records);
            assert_eq!(
                puts[0].target.replace("%3D", "="),
                format!("/fixture-bucket/{stored}"),
                "the object put is the one the batch keeps"
            );
            assert_eq!(count(&requests, "POST", CREDENTIALS), 2);
            let polled: Vec<_> = requests
                .iter()
                .filter(|r| r.method == "GET" && r.path() == "/v1/delivery/admission")
                .map(|r| r.query("uploadKey").unwrap())
                .collect();
            assert_eq!(polled, vec![stored.clone(); 7], "every poll asks about that object");
            assert_eq!(count(&requests, "POST", "/v1/delivery/batches"), 1);
        },
    );
}

/// Only a key's own tail, as an object key is written, names the object:
/// a served prefix that happens to hold this batch's segment, a key cut
/// short of its origin, one under another origin, or one whose leaf is not
/// an object's name does not settle this batch.
#[test]
fn a_key_whose_own_tail_does_not_name_the_batch_is_forgotten() {
    isolated(
        "direct_s3::direct_only::a_key_whose_own_tail_does_not_name_the_batch_is_forgotten",
        |home| {
            let batch = batch();
            let prepared = prepare(batch.clone()).unwrap();
            let fake = direct_only(unreached(), unreached());
            auth(home, &fake.base, "org-fixture");
            let own = relative_key(&batch.origin_id, &batch.batch_id, b"object");
            let (_, tail) = own.split_once('/').unwrap();
            let (segment, leaf) = tail.split_once('/').unwrap();
            let other = super::super::isolation_child(&batch, &batch.records[1..]);
            let receiver = direct(&fake.base);
            for key in [
                format!(
                    "{PREFIX}{segment}/{}",
                    relative_key(&batch.origin_id, &other.batch_id, b"stale")
                ),
                format!("{segment}/{leaf}"),
                format!("{PREFIX}o=another-origin/{segment}/{leaf}"),
                format!("{PREFIX}o={}/{segment}/d=not-an-object", batch.origin_id),
            ] {
                let context = ReceiverContext {
                    upload_key: Some(&key),
                    ..context(&batch)
                };
                let forgotten = receiver.send(&prepared, &batch, &context).unwrap_err();
                assert_eq!(forgotten.failure, DeliveryFailure::Transient, "{key}");
                assert_eq!(forgotten.upload, Some(StoredUpload::Forgotten), "{key}");
            }
            assert!(fake.join().is_empty());
        },
    );
}
