//! The full catalog sweep a switch to `new` runs before it records its
//! baseline.
use super::*;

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
/// A failure refuses the switch, which leaves the install as it was.
fn catalog_before_new_baseline(directory: &Path, requested: Option<SharingMode>) -> Result<()> {
    if requested != Some(SharingMode::New) {
        return Ok(());
    }
    super::super::history::discover(&directory.join("history.db"), None, || false)
        .context("could not list this computer's sessions before sharing only new ones")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;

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
