//! The Inbox's times: how long ago a request was asked, when it expires,
//! and clocks in the person's zone.

use agent_relay_desktop_core::contract::owner_inbox::OwnerInboxItem;
use chrono::{DateTime, Utc};

/// "now", "4m", "1h", "2d" since it was asked.
pub fn owner_inbox_ago(item: &OwnerInboxItem, now: DateTime<Utc>) -> String {
    let Ok(at) = DateTime::parse_from_rfc3339(&item.created_at) else {
        return String::new();
    };
    let seconds = (now - at.with_timezone(&Utc)).num_seconds().max(0);
    match seconds {
        ..60 => "now".into(),
        ..3600 => format!("{}m", seconds / 60),
        ..86400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    }
}

/// Whole minutes until it expires, at least 1; `None` without an expiry.
pub fn owner_inbox_minutes_until(item: &OwnerInboxItem, now: DateTime<Utc>) -> Option<i64> {
    let at = DateTime::parse_from_rfc3339(item.expires_at.as_deref()?).ok()?;
    let seconds = (at.with_timezone(&Utc) - now).num_seconds();
    Some(((seconds + 59).div_euclid(60)).max(1))
}

/// The expiry as "HH:MM" in `zone`.
pub fn owner_inbox_expires_clock<Tz: chrono::TimeZone>(item: &OwnerInboxItem, zone: &Tz) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    let at = DateTime::parse_from_rfc3339(item.expires_at.as_deref()?).ok()?;
    Some(at.with_timezone(zone).format("%H:%M").to_string())
}

/// A time as "HH:MM" in `zone`.
pub fn owner_inbox_clock<Tz: chrono::TimeZone>(at: DateTime<Utc>, zone: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    at.with_timezone(zone).format("%H:%M").to_string()
}

/// Whether the item's own expiry has passed; `None` never expires.
pub fn owner_inbox_expired(item: &OwnerInboxItem, now: DateTime<Utc>) -> bool {
    item.expires_at
        .as_deref()
        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
        .is_some_and(|at| at <= now)
}

/// Local creation time for a question or approval, independent of expiry.
pub fn owner_inbox_requested_at<Tz: chrono::TimeZone>(
    item: &OwnerInboxItem,
    zone: &Tz,
) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    let at = DateTime::parse_from_rfc3339(&item.created_at).ok()?;
    super::super::time::dated_clock(Some(at.timestamp_millis()), zone)
}
