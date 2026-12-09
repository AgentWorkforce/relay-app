//! What a resumed batch does when the receiver cannot speak for the object
//! an earlier pass stored: 404 `upload_unknown` (the inbox let the object
//! expire unread, or the receiver no longer takes direct uploads from this
//! tenant) or 501 (a receiver without the admission route). Control is
//! asked afresh whether it still offers direct upload to this session;
//! credentials kept from before that answer never stand in for it.
//!
//! Still offered: an unknown object is stored again on the next pass (its
//! batch forgets the key), and an object without a route stays queued, as
//! before. Not offered (Control's "off", no route, or no direct source
//! configured any more): the batch is posted now, the same request with
//! the same batch id and digest, and nothing is put. An ask that settles
//! nothing (Control busy or unreachable, an answer this build cannot use)
//! puts and posts nothing: an unknown object's batch keeps its key and
//! waits, so a later pass asks admission, and then Control, again; an
//! object without a route stays queued, as before.
use super::super::{
    tls::verdict, DeliveryAcknowledgment, DeliveryFailure, PreparedPayload, ReceiverFailure,
    Result, StoredUpload,
};
use super::{ask::Asked, credentials::Kind, Call, Sent, Upload};
use chrono::Utc;

/// Whether Control offers direct upload to this session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Offer {
    Offered,
    Withdrawn,
}

/// The receiver does not know the object an earlier pass stored at `key`:
/// store it again (a transient failure that forgets the key) while direct
/// upload is offered, post the batch (`None`) once it is not, and keep the
/// key for a later pass when Control's answer settles neither.
pub(super) fn unknown(
    call: &Call<'_>,
    payload: Option<&PreparedPayload>,
    key: &str,
) -> Sent<Option<DeliveryAcknowledgment>> {
    let (failure, upload) = match offer(call, payload) {
        Ok(Some(Offer::Offered)) => {
            eprintln!("upload inbox no longer knows a batch's object; storing it again");
            (DeliveryFailure::Transient.into(), StoredUpload::Forgotten)
        }
        Ok(Some(Offer::Withdrawn)) => {
            eprintln!("upload inbox no longer knows a batch's object; posting the batch");
            return Ok(None);
        }
        Ok(None) => (
            DeliveryFailure::Transient.into(),
            StoredUpload::Pending(key.to_owned()),
        ),
        Err(error) => (verdict(&error), StoredUpload::Pending(key.to_owned())),
    };
    Err(Box::new(ReceiverFailure {
        upload: Some(upload),
        ..failure
    }))
}

/// Whether a fresh ask says Control no longer offers direct upload, for an
/// object a receiver without the admission route cannot speak for.
pub(super) fn withdrawn(call: &Call<'_>, payload: Option<&PreparedPayload>) -> bool {
    let withdrawn = matches!(offer(call, payload), Ok(Some(Offer::Withdrawn)));
    if withdrawn {
        eprintln!("upload inbox has no admission route; posting the batch");
    }
    withdrawn
}

/// Control's answer now, or `None` when it settles nothing. An "off" that
/// still stands for this session token is Control's own answer within the
/// time it gave; a wait it asked for settles nothing. No kept credentials
/// are consulted: every other case asks.
fn offer(call: &Call<'_>, payload: Option<&PreparedPayload>) -> Result<Option<Offer>> {
    let Some(upload) = payload.and_then(Upload::of) else {
        return Ok(Some(Offer::Withdrawn));
    };
    let now = Utc::now().timestamp_millis();
    let (off, busy) = call.remember(|entry| {
        (
            entry
                .off
                .as_ref()
                .is_some_and(|off| off.stands(&call.token, now)),
            entry.not_before_ms.is_some_and(|at| at > now),
        )
    });
    if off {
        return Ok(Some(Offer::Withdrawn));
    }
    if busy {
        return Ok(None);
    }
    Ok(match call.ask(&upload, Kind::Sts, 0)? {
        Asked::Kept(_) | Asked::PresignedOnly => Some(Offer::Offered),
        Asked::Off => Some(Offer::Withdrawn),
        Asked::Post => None,
    })
}
