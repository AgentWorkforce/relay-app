use super::*;

impl CatalogIndex {
    /// Keep FTS5 from flushing a segment for each individual session. Only
    /// the private, in-memory projection is in this transaction. Callers
    /// must discard the catalog on error since its Rust state also changes.
    pub(super) fn batch_projection(
        &mut self,
        write: impl FnOnce(&mut Self) -> Result<(), RpcError>,
    ) -> Result<(), RpcError> {
        self.index.db.execute_batch("BEGIN").map_err(|_| failed())?;
        let result =
            write(self).and_then(|()| self.index.db.execute_batch("COMMIT").map_err(|_| failed()));
        if result.is_err() {
            let _ = self.index.db.execute_batch("ROLLBACK");
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::session_query::test_catalog::fixture;

    #[test]
    fn failed_project_batch_leaves_no_partial_sql_changes() {
        let mut f = fixture();
        let catalog = &mut f.catalog;
        assert_eq!(catalog.needed_projects(), ["/work/relay"]);
        // Fail on the second replacement, independent of hash iteration order.
        catalog
            .index
            .db
            .execute_batch(
                "CREATE TRIGGER fail_second BEFORE INSERT ON rows
             WHEN (SELECT count(*) FROM rows WHERE valid_to IS NOT NULL) = 2
             BEGIN SELECT RAISE(ABORT, 'second project row'); END;",
            )
            .unwrap();
        let result = catalog.resolve_projects(HashMap::from([(
            "/work/relay".into(),
            Some("renamed".into()),
        )]));
        assert!(result.is_err());
        assert!(catalog.index.db.is_autocommit());
        let retired: i64 = catalog
            .index
            .db
            .query_row(
                "SELECT count(*) FROM rows WHERE valid_to IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(retired, 0);
        for id in 0..3 {
            let row = catalog
                .index
                .get(&format!("codex:rw_{id:06}"))
                .unwrap()
                .unwrap();
            assert_eq!(row.upload.unwrap().project.as_deref(), Some(""));
        }
    }

    #[test]
    fn project_changes_preserve_search_and_negative_lookups() {
        let mut f = fixture();
        let c = &mut f.catalog;
        let mut resolve = |name: Option<&str>, delta: u64| {
            let before = c.index.revision;
            c.resolve_projects(HashMap::from([(
                "/work/relay".into(),
                name.map(String::from),
            )]))
            .unwrap();
            assert!(c.index.db.is_autocommit());
            assert_eq!(c.index.revision - before, delta);
            let count: i64 = c
                .index
                .db
                .query_row(
                    "SELECT count(*) FROM search JOIN rows ON rows.rowid=search.rowid
                 WHERE search MATCH 'renamed' AND valid_to IS NULL",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, if name.is_some() { 3 } else { 0 });
        };
        resolve(None, 0);
        resolve(Some("renamed"), 3);
        resolve(Some("renamed"), 0);
        resolve(None, 3);
    }
}
