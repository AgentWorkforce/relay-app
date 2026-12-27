//! A direct-only site: Control hands out upload credentials and the
//! receiver has no batch route (it answers a batch POST 404). A batch must
//! then never be failed as evidence the receiver does not take: the 404
//! leaves it for a retry, a retry after an earlier verdict sends what is
//! left of it as an object, and a send that cannot go direct now waits for
//! a later pass instead of posting again.
use super::*;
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
            receiver.send(&prepared, &batch, &context).unwrap_err();
            let ack = receiver.send(&prepared, &batch, &context).unwrap();
            assert_eq!(ack.accepted_revision_ids, ids(&batch, &[0, 1, 2]));
            assert!(ack.isolation_frontier.is_empty());
            let requests = fake.join();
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
/// later retry after a partial verdict all go as objects. The batch route
/// is asked once, by the send that learned it is absent, and never again.
#[test]
fn a_pending_batch_drain_after_the_404_puts_every_batch_and_posts_none() {
    isolated(
        "direct_s3::direct_only::a_pending_batch_drain_after_the_404_puts_every_batch_and_posts_none",
        |home| {
            let batch = batch();
            let fresh = [
                super::super::isolation_child(&batch, &batch.records[..2]),
                super::super::isolation_child(&batch, &batch.records[1..]),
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
            assert_eq!(puts.len(), 4);
            let sent: Vec<_> = puts.iter().map(|put| put_batch(put).batch_id).collect();
            assert_eq!(sent[1], fresh[0].batch_id);
            assert_eq!(sent[2], fresh[1].batch_id);
            assert_eq!(
                put_batch(puts[3]).records,
                later.records[1..],
                "the later retry puts only what is left"
            );
        },
    );
}
