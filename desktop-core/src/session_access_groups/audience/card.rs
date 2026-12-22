//! The control plane's access card for one session, and the audience view of
//! it. Pure: no I/O, so every rule here is tested with literal answers.
//!
//! The card (`SessionAccessPolicy` in the control plane's `openapi.yaml`) is
//! `{version, mode, gid, groups: [{gid, perm}], members: [{userId, email?,
//! name?, perm, member}]}`. `mode` is three octal digits (owner, group,
//! other); a group or other digit with its read bit lets the installation's
//! policy readers in. A `perm` of `r` or `rw` reads.

use crate::contract::session_access_groups::{AudiencePerson, SessionAudience};
use serde_json::Value;
use std::collections::BTreeMap;

/// One per-person grant on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Grant {
    pub user_id: String,
    pub email: Option<String>,
    pub name: Option<String>,
    pub perm: String,
    pub member: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Card {
    pub version: u64,
    pub mode: String,
    pub groups: Vec<(i64, String)>,
    pub members: Vec<Grant>,
}

/// A directory group the session's group answer names, by gid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NamedGroup {
    pub name: String,
    pub active: bool,
}

/// What a read gathered besides the card. Each part is optional: the card
/// alone still gives a correct, if less named, view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Context {
    pub named: BTreeMap<i64, NamedGroup>,
    pub team_sync: Option<bool>,
}

pub(super) fn reads(perm: &str) -> bool {
    perm == "r" || perm == "rw"
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn grant(value: &Value) -> Option<Grant> {
    Some(Grant {
        user_id: text(&value["userId"])?,
        email: text(&value["email"]),
        name: text(&value["name"]),
        perm: text(&value["perm"])?,
        member: value["member"].as_bool()?,
    })
}

/// The card inside an answer's `access`; `None` when it is not one.
pub(super) fn parse_card(body: &Value) -> Option<Card> {
    let access = &body["access"];
    let mode = text(&access["mode"]).filter(|mode| mode.len() == 3)?;
    let groups = access["groups"]
        .as_array()?
        .iter()
        .map(|entry| Some((entry["gid"].as_i64()?, text(&entry["perm"])?)))
        .collect::<Option<Vec<_>>>()?;
    let members = access["members"]
        .as_array()?
        .iter()
        .map(grant)
        .collect::<Option<Vec<_>>>()?;
    Some(Card {
        version: access["version"].as_u64()?,
        mode,
        groups,
        members,
    })
}

/// The directory groups on the session's access list (`GET
/// .../access/groups`'s `groups`), by gid.
pub(super) fn parse_named(body: &Value) -> BTreeMap<i64, NamedGroup> {
    let entries = body["groups"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .filter_map(|entry| {
            let group = NamedGroup {
                name: text(&entry["display_name"])?,
                active: entry["state"].as_str() == Some("active"),
            };
            Some((entry["gid"].as_i64()?, group))
        })
        .collect()
}

fn digit_reads(mode: &str, index: usize) -> bool {
    mode.as_bytes()
        .get(index)
        .and_then(|digit| (*digit as char).to_digit(8))
        .is_some_and(|digit| digit & 4 != 0)
}

fn person(grant: &Grant) -> AudiencePerson {
    let label = grant
        .name
        .clone()
        .or_else(|| grant.email.clone())
        .unwrap_or_else(|| "Former member".into());
    AudiencePerson {
        user_id: grant.user_id.clone(),
        label,
        email: grant.email.clone(),
        member: grant.member,
    }
}

/// "a", "a and b", "a, b and c".
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

pub(super) const PRIVATE_SUMMARY: &str = "Private: only you and your agents can read this session.";
pub(super) const PRIVATE_LABEL: &str = "Private";
pub(super) const POLICY_LABEL: &str = "Shared by workspace policy";
const POLICY_READERS: &str = "others your workspace's policy allows";

/// A grant that can't be sent back: the control plane takes people by
/// email, and a former member's write grant would be lost.
fn people_locked(card: &Card) -> bool {
    card.members
        .iter()
        .any(|grant| !grant.member && grant.perm != "r")
}

/// Who reads the session, by name: its active directory groups, then its
/// current members; and whether policy readers read it too.
fn readers(card: &Card, context: &Context) -> (Vec<String>, Vec<AudiencePerson>, bool) {
    let mut policy = digit_reads(&card.mode, 1) || digit_reads(&card.mode, 2);
    let mut names = Vec::new();
    for (gid, _) in card.groups.iter().filter(|(_, perm)| reads(perm)) {
        match context.named.get(gid) {
            Some(named) if named.active => names.push(named.name.clone()),
            // A retired group's entry grants no read.
            Some(_) => {}
            None => policy = true,
        }
    }
    let people: Vec<AudiencePerson> = card
        .members
        .iter()
        .filter(|grant| reads(&grant.perm))
        .map(person)
        .collect();
    names.extend(
        people
            .iter()
            .filter(|person| person.member)
            .map(|person| person.label.clone()),
    );
    (names, people, policy)
}

/// The short label a session's row and header show: "Private", "Shared with
/// Design", "Shared with Design +2", or "Shared by workspace policy".
pub(super) fn label(names: &[String], policy: bool) -> String {
    let Some((first, rest)) = names.split_first() else {
        return if policy { POLICY_LABEL } else { PRIVATE_LABEL }.into();
    };
    match rest.len() + usize::from(policy) {
        0 => format!("Shared with {first}"),
        more => format!("Shared with {first} +{more}"),
    }
}

pub(super) fn view(card: &Card, context: &Context) -> SessionAudience {
    let (names, people, policy_readers) = readers(card, context);
    let label = label(&names, policy_readers);
    let mut listed_names = names;
    if policy_readers {
        listed_names.push(POLICY_READERS.into());
    }
    let shared = !listed_names.is_empty();
    SessionAudience {
        version: card.version,
        private: !shared,
        can_make_private: shared,
        summary: if shared {
            format!("Shared with {}.", listed(&listed_names))
        } else {
            PRIVATE_SUMMARY.into()
        },
        label,
        team_sync: context.team_sync,
        can_share_workspace: context.team_sync == Some(true),
        can_edit_people: !people_locked(card),
        people,
        policy_readers,
    }
}

/// The `members` list a PATCH sends: every grant the card holds by email,
/// changed by `edit`. Former members, who have no email, are dropped; no
/// change is offered while one of them holds more than a read.
pub(super) fn members_after(
    card: &Card,
    edit: impl Fn(&Grant) -> Option<String>,
) -> Vec<(String, String)> {
    card.members
        .iter()
        .filter_map(|grant| Some((grant.email.clone()?, edit(grant)?)))
        .collect()
}
