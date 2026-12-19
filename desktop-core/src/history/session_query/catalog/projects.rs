use super::*;
const TTL: std::time::Duration = std::time::Duration::from_secs(300);
const BATCH: usize = 32;
impl CatalogIndex {
    pub fn needed_projects(&mut self) -> Vec<String> {
        self.needed_projects_at(std::time::Instant::now())
    }
    pub(in crate::history::session_query) fn needed_projects_at(
        &mut self,
        now: std::time::Instant,
    ) -> Vec<String> {
        for _ in 0..BATCH {
            let Some(std::cmp::Reverse((deadline, _))) = self.project_expiry.peek() else {
                break;
            };
            if *deadline > now {
                break;
            }
            let Some(std::cmp::Reverse((deadline, cwd))) = self.project_expiry.pop() else {
                break;
            };
            if self
                .project_resolved_at
                .get(&cwd)
                .is_some_and(|at| *at + TTL == deadline)
                && self.pending_projects.insert(cwd.clone())
            {
                self.project_queue.push_back(cwd);
            }
        }
        for cwd in std::mem::take(&mut self.project_in_flight)
            .into_iter()
            .rev()
        {
            self.project_queue.push_front(cwd);
        }
        let limit = if self.projects_seeded {
            BATCH
        } else {
            self.project_queue.len()
        };
        self.projects_seeded = true;
        let requested = self
            .project_queue
            .drain(..self.project_queue.len().min(limit))
            .collect::<Vec<_>>();
        self.project_in_flight = requested.clone();
        requested
    }
    pub fn resolve_projects(
        &mut self,
        projects: HashMap<String, Option<String>>,
    ) -> Result<(), RpcError> {
        if projects.is_empty() {
            return self.apply_projects(projects);
        }
        self.batch_projection(|catalog| catalog.apply_projects(projects))
    }

    fn apply_projects(
        &mut self,
        projects: HashMap<String, Option<String>>,
    ) -> Result<(), RpcError> {
        for cwd in std::mem::take(&mut self.project_in_flight) {
            if !projects.contains_key(&cwd) {
                self.project_queue.push_back(cwd);
            }
        }
        for (cwd, project) in projects {
            self.pending_projects.remove(&cwd);
            let now = std::time::Instant::now();
            self.project_resolved_at.insert(cwd.clone(), now);
            self.project_expiry
                .push(std::cmp::Reverse((now + TTL, cwd.clone())));
            let previous = self.projects.insert(cwd.clone(), project.clone());
            // The seed already represents an unresolved directory with an
            // empty project. A negative first lookup needs no row reads.
            if previous.unwrap_or_default() == project {
                continue;
            }
            self.update_project(&cwd, project)?;
        }
        Ok(())
    }
    fn update_project(&mut self, cwd: &str, project: Option<String>) -> Result<(), RpcError> {
        let keys = self.by_cwd.get(cwd).cloned().unwrap_or_default();
        for key in keys {
            if let Some(mut row) = self.index.get(&key)? {
                if let Some(upload) = row
                    .upload
                    .as_mut()
                    .filter(|u| u.cwd.as_deref() == Some(cwd))
                {
                    upload.project = Some(project.clone().unwrap_or_default());
                }
                self.index.put(row)?;
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "manual timing for a large shared project"]
fn bench_project_refresh() {
    let mut f = crate::history::session_query::test_catalog::fixture();
    let c = &mut f.catalog;
    let template = c.index.get("codex:rw_000000").unwrap().unwrap();
    c.index.db.execute_batch("BEGIN").unwrap();
    for n in 3..3000 {
        let mut r = template.clone();
        r.upload.as_mut().unwrap().session_id = format!("rw_{n:06}");
        c.by_cwd
            .entry("/work/relay".into())
            .or_default()
            .insert(r.key());
        c.index.put(r).unwrap();
    }
    c.index.db.execute_batch("COMMIT").unwrap();
    for name in ["one", "two", "three"] {
        let before = c.index.revision;
        let start = std::time::Instant::now();
        c.resolve_projects(HashMap::from([("/work/relay".into(), Some(name.into()))]))
            .unwrap();
        eprintln!("3000 rows {:?}", start.elapsed());
        assert_eq!(c.index.revision - before, 3000);
    }
}
