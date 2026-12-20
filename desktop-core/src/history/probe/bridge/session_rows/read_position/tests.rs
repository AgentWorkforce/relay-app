use super::super::super::tests::{acknowledge_everything, fixture};
use super::super::super::*;
use super::super::session_rows;
use std::{fs, io::Write};

fn stamp(path: &Path) -> String {
    let file = fs::metadata(path).unwrap();
    let modified = file.modified().unwrap();
    let modified = modified.duration_since(std::time::UNIX_EPOCH).unwrap();
    format!("{}:{}", modified.as_nanos(), file.len())
}

/// The listed status of `id` and whether its file was read to the end.
fn listed(dir: &Path, config: &Config, id: &str) -> (Value, Value) {
    let row = session_rows(dir, config, 500)
        .unwrap()
        .into_iter()
        .find(|row| row["session_id"] == id)
        .unwrap();
    (row["status"].clone(), row["read_to_end"].clone())
}

#[test]
fn uploaded_activity_is_told_apart_from_activity_still_in_the_file() {
    let (dir, config) = fixture(SharingMode::All);
    let conn = db(dir.path()).unwrap();
    let evidence = delivery::test_evidence(&conn);
    let uploaded = json!("uploaded");
    for (source, id) in [("claude", "old"), ("codex", "recent")] {
        let path = dir.path().join(format!("{id}.jsonl"));
        fs::write(&path, "{\"line\":1}\n").unwrap();
        // No transcript file is known yet.
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(
            listed(dir.path(), &config, id),
            (uploaded.clone(), Value::Null)
        );
        evidence
            .execute(
                "UPDATE sessions SET raw_path=?1 WHERE session_id=?2",
                [path.to_str().unwrap(), id],
            )
            .unwrap();
        // Nor has capture recorded a position in it.
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(
            listed(dir.path(), &config, id),
            (uploaded.clone(), Value::Null)
        );
        // Codex keeps its offset at an unfinished turn it did store.
        evidence
            .execute(
                "INSERT INTO session_hydration_checkpoints
                   (source,session_id,location,source_stamp,parser_version,updated_ms,committed_offset)
                 VALUES(?1,?2,'local',?3,1,1,3)",
                [source, id, &stamp(&path)],
            )
            .unwrap();
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(
            listed(dir.path(), &config, id),
            (uploaded.clone(), json!(true))
        );
        // A line capture has not read: what it did read is still uploaded.
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"{\"line\":2}\n")
            .unwrap();
        assert_eq!(
            listed(dir.path(), &config, id),
            (uploaded.clone(), json!(false))
        );
        // The inventory's own walk keeps its position under the file's path.
        evidence
            .execute(
                "INSERT INTO transcript_cursors(source,locator,committed_offset,updated_ms)
                 VALUES(?1,?2,?3,1)",
                rusqlite::params![
                    source,
                    path.to_str().unwrap(),
                    fs::metadata(&path).unwrap().len() as i64
                ],
            )
            .unwrap();
        assert_eq!(
            listed(dir.path(), &config, id),
            (uploaded.clone(), json!(true))
        );
        fs::remove_file(&path).unwrap();
        assert_eq!(
            listed(dir.path(), &config, id),
            (uploaded.clone(), Value::Null)
        );
    }
}

#[test]
fn positions_that_cannot_be_read_are_unknown() {
    let (dir, _config) = fixture(SharingMode::All);
    let conn = db(dir.path()).unwrap();
    let path = dir.path().join("old.jsonl");
    fs::write(&path, "{}\n").unwrap();
    let evidence = delivery::test_evidence(&conn);
    evidence
        .execute(
            "UPDATE sessions SET raw_path=?1 WHERE session_id='old'",
            [path.to_str().unwrap()],
        )
        .unwrap();
    evidence
        .execute(
            "INSERT INTO transcript_cursors(source,locator,committed_offset,updated_ms)
             VALUES('claude',?1,3,1)",
            [path.to_str().unwrap()],
        )
        .unwrap();
    let old = [SessionIdentity {
        source: "claude".into(),
        session_id: "old".into(),
    }];
    assert_eq!(super::read_to_end(&conn, &old), Some(true));
    // A column the history library renamed.
    evidence
        .execute(
            "ALTER TABLE transcript_cursors RENAME COLUMN committed_offset TO moved",
            [],
        )
        .unwrap();
    let conn = db(dir.path()).unwrap();
    assert_eq!(super::read_to_end(&conn, &old), None);
}
