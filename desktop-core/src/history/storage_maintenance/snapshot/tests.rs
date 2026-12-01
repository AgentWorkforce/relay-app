use super::*;

#[test]
fn snapshot_budgets_and_scope_are_explicit_not_install_defaults() {
    assert!(Command::try_parse_from(["storage", "snapshot-copy"]).is_err());
    assert!(Command::try_parse_from(["storage", "restore"]).is_err());
}

#[cfg(unix)]
mod unix;
