//! What a sharing change checks and catalogs before it records a baseline:
//! the refusals a session reset imposes, and the full catalog sweep a switch
//! to `new` runs first.
use super::*;

/// Refuses what a session reset rules out: a switch to `all` or `new` while
/// the reset's baseline stands, and sharing a session the reset removed.
pub(super) fn refuse_after_reset(
    requested: Option<SharingMode>,
    keys: &[String],
    include: bool,
) -> Result<()> {
    ensure!(
        !matches!(requested, Some(SharingMode::All | SharingMode::New))
            || super::super::session_reset::baseline()?.is_empty(),
        user_error(crate::history::history_access::RESET_LIMITS_SHARING)
    );
    if include && requested.is_none() {
        let forgotten = super::super::session_reset::baseline()?;
        for key in keys {
            ensure!(
                !forgotten.contains(&parse_key(key)?),
                user_error(
                    "This session was removed by a reset. Start a new session to share again."
                )
            );
        }
    }
    Ok(())
}
/// Before a switch to `new` stops the collector: the long first part of
/// the full catalog sweep, run while the collector still captures and
/// without collector.lock, so the sweep under the lock
/// ([`recovered_config`]) only reads what changed since. Best effort: the
/// sweep under the lock still catalogs everything, and its failure is the
/// one that refuses the switch.
pub(super) fn catalog_ahead(directory: &Path, requested: Option<SharingMode>) {
    let db = directory.join("history.db");
    if requested == Some(SharingMode::New) && db.exists() {
        let _ = discover_all(&db);
    }
}
/// Under collector.lock, the configuration a sharing change plans from:
/// replays any interrupted change, catalogs every local session when the
/// change is a switch to `new`, then reads the configuration, in that order.
pub(super) fn recovered_config(directory: &Path, requested: Option<SharingMode>) -> Result<Config> {
    recover(directory)?;
    catalog_before_new_baseline(directory, requested)?;
    read_config(directory)
}
/// Catalogs every local session before a switch to `new` records its
/// baseline; any other request catalogs nothing. The baseline withholds the
/// sessions the store knows, and the store may not know them all yet:
/// selected mode catalogs the newest sessions first and the rest over later
/// passes, and a broad mode's first capture sweep of a large history takes
/// minutes. A session the baseline missed would otherwise upload as new once
/// capture reached it. Setup does the same by capturing before its baseline.
/// After [`catalog_ahead`] this pass reads only what changed since. A
/// failure refuses the switch, which leaves the install as it was.
fn catalog_before_new_baseline(directory: &Path, requested: Option<SharingMode>) -> Result<()> {
    if requested != Some(SharingMode::New) {
        return Ok(());
    }
    discover_all(&directory.join("history.db"))
        .context("could not list this computer's sessions before sharing only new ones")?;
    Ok(())
}
/// One full catalog sweep of every local provider.
fn discover_all(db: &Path) -> Result<usize> {
    #[cfg(test)]
    if tests::DISCOVERY_FAILS.with(std::cell::Cell::get) {
        anyhow::bail!("discovery failed");
    }
    super::super::history::discover(db, None, || false)
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;

    thread_local! {
        /// Every catalog sweep of a sharing change fails while set.
        pub(super) static DISCOVERY_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// A catalog sweep that fails refuses the switch to `new`: the install
    /// keeps its mode rather than record a baseline that missed sessions.
    #[test]
    fn a_failed_catalog_sweep_refuses_the_switch_to_new() {
        let Some(_home) = crate::history::probe::live::tests::isolated_home(
            "history::probe::bridge::new_baseline::tests::a_failed_catalog_sweep_refuses_the_switch_to_new",
        ) else {
            return;
        };
        let (dir, _) = fixture(SharingMode::Selected);
        DISCOVERY_FAILS.with(|fails| fails.set(true));
        let refused = change(dir.path(), Some(SharingMode::New), &[], true);
        DISCOVERY_FAILS.with(|fails| fails.set(false));

        let error = refused.expect_err("the switch is refused");
        assert!(
            format!("{error:#}").contains("before sharing only new ones"),
            "{error:#}"
        );
        assert_eq!(
            mode(&read_config(dir.path()).unwrap()),
            SharingMode::Selected
        );
        assert!(!dir.path().join("sharing-change.json").exists());
    }

    /// Switching to `new` (the person's choice, or an organization policy
    /// enforcing it over a selected install) withholds every session already
    /// on the computer, not only those the install's catalog had reached.
    /// Selected mode catalogs the newest sessions first and the rest later,
    /// so a session the switch did not see would upload as new as soon as
    /// capture read it.
    #[test]
    fn switching_to_new_withholds_existing_sessions_the_catalog_had_not_reached() {
        let Some(home) = crate::history::probe::live::tests::isolated_home(
            "history::probe::bridge::new_baseline::tests::switching_to_new_withholds_existing_sessions_the_catalog_had_not_reached",
        ) else {
            return;
        };
        let project = home.join(".claude/projects/existing");
        fs::create_dir_all(&project).unwrap();
        crate::history::probe::live::tests::append(
            &project.join("uncatalogued.jsonl"),
            &crate::history::probe::live::tests::transcript_line("uncatalogued", "one"),
        );
        let (dir, _) = fixture(SharingMode::Selected);
        let existing = SessionIdentity {
            source: "claude".into(),
            session_id: "uncatalogued".into(),
        };
        let conn = db(dir.path()).unwrap();
        assert!(
            !delivery::has_session(&conn, &existing).unwrap(),
            "the selected catalog has not reached it yet"
        );

        change(dir.path(), Some(SharingMode::New), &[], true).unwrap();
        // The new-mode collector then captures every session in full.
        super::super::super::history::sync(
            &dir.path().join("history.db"),
            Duration::ZERO,
            false,
            |_| {},
            || false,
        )
        .unwrap();

        assert!(delivery::has_session(&conn, &existing).unwrap());
        assert!(
            delivery::is_explicitly_excluded(&conn, &existing).unwrap(),
            "a session that predates the switch to new is withheld"
        );
        // A session started after the switch still uploads.
        crate::history::probe::live::tests::append(
            &project.join("later.jsonl"),
            &crate::history::probe::live::tests::transcript_line("later", "two"),
        );
        super::super::super::history::sync(
            &dir.path().join("history.db"),
            Duration::ZERO,
            false,
            |_| {},
            || false,
        )
        .unwrap();
        let later = SessionIdentity {
            source: "claude".into(),
            session_id: "later".into(),
        };
        assert!(delivery::has_session(&conn, &later).unwrap());
        assert!(!delivery::is_explicitly_excluded(&conn, &later).unwrap());
    }
}
