//! When Claude Code's Keychain item last changed, read from its attributes.

/// When the item last changed (ms since the epoch), by its attributes
/// only: never reads the secret, so it never prompts. `None` when there is
/// no item or its date cannot be read.
#[cfg(target_os = "macos")]
pub fn modified_ms() -> Option<i64> {
    use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
    let account = super::account()?;
    let found = ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service(super::SERVICE)
        .account(&account)
        .load_attributes(true)
        .limit(Limit::Max(1))
        .search()
        .ok()?;
    let date = found.first()?.simplify_dict()?.remove("mdat")?;
    chrono::DateTime::parse_from_str(&date, "%Y-%m-%d %H:%M:%S %z")
        .ok()
        .map(|date| date.timestamp_millis())
}

/// No Keychain here: Claude Code keeps its login in its file.
#[cfg(not(target_os = "macos"))]
pub fn modified_ms() -> Option<i64> {
    None
}
