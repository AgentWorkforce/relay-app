//! How what Skip may know of a Cloud session is put before the page: the
//! conversation keeps its order, and no answer is told as the session
//! being absent or hidden.

use super::tests::turns;
use super::*;
use crate::contract::cloud_transcript::{Generation, Visibility};

const ANSWERS: [CloudAnswer; 4] = [
    CloudAnswer::Events,
    CloudAnswer::Empty,
    CloudAnswer::Refused,
    CloudAnswer::Unavailable,
];

#[test]
fn the_note_opens_the_page_turn_and_the_conversation_keeps_its_order() {
    for answer in ANSWERS {
        let told = with_cloud(&turns(), &CloudSessionContext::unknown(answer));
        assert_eq!(told.len(), turns().len());
        assert!(told[0].1.starts_with("Cloud session context: "));
        assert!(told[0].1.ends_with(&turns()[0].1));
        assert_eq!(told[1..], turns()[1..]);
        let note = told[0].1.lines().next().unwrap();
        assert!(note.contains("Upload generation: unknown. Publication: unknown."));
        assert!(note.ends_with(CLOUD_WITHHELD));
    }
}

#[test]
fn without_a_page_turn_the_note_is_the_person_s_first() {
    let context = CloudSessionContext::unknown(CloudAnswer::Refused);
    let told = with_cloud(&[], &context);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, "user");
    let after_answer = with_cloud(&[("assistant".into(), "Hi.".into())], &context);
    assert_eq!(after_answer[0].0, "user");
    assert_eq!(
        after_answer[1],
        ("assistant".to_string(), "Hi.".to_string())
    );
}

#[test]
fn errors_and_empty_pages_are_never_told_as_absent_or_hidden() {
    for answer in ANSWERS {
        let told = with_cloud(&[], &CloudSessionContext::unknown(answer));
        let lead = told[0]
            .1
            .split(CLOUD_WITHHELD)
            .next()
            .unwrap()
            .to_lowercase();
        for claim in [
            "missing",
            "absent",
            "hidden",
            "does not exist",
            "not found",
            "deleted",
        ] {
            assert!(!lead.contains(claim), "{answer:?} says {claim}: {lead}");
        }
    }
}

#[test]
fn known_facts_are_named_known_and_still_bring_nothing_of_the_session() {
    let context = CloudSessionContext {
        answer: CloudAnswer::Events,
        generation: Fact::Known(Generation::Stale),
        visibility: Fact::Known(Visibility::Published),
    };
    let told = with_cloud(&turns(), &context);
    assert!(told[0]
        .1
        .contains("Upload generation: known. Publication: known."));
    assert!(told[0].1.contains(CLOUD_WITHHELD));
}
