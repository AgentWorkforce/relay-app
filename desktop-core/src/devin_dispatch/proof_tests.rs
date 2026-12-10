use super::*;
use std::collections::BTreeMap;
struct Table {
    processes: BTreeMap<i32, Process>,
    images: BTreeMap<i32, PathBuf>,
    args: BTreeMap<i32, Vec<String>>,
    trusted: bool,
    native: bool,
    runtime: bool,
    held: bool,
}
impl Evidence for Table {
    fn process(&self, p: i32) -> Option<Process> {
        self.processes.get(&p).cloned()
    }
    fn executable(&self, p: i32) -> Option<PathBuf> {
        self.images.get(&p).cloned()
    }
    fn arguments(&self, p: i32) -> Vec<String> {
        self.args.get(&p).cloned().unwrap_or_default()
    }
    fn trusted_relay_helper(&self, _: i32, _: &Path) -> bool {
        self.trusted
    }
    fn signed_native(&self, _: i32) -> bool {
        self.native
    }
    fn signed_runtime(&self, _: i32) -> bool {
        self.runtime
    }
    fn holds_session(&self, _: i32, s: &str) -> bool {
        self.held && s == "owned-chat"
    }
    fn same_file(&self, a: &Path, b: &Path) -> bool {
        a == b
    }
}
fn table() -> Table {
    Table {
        processes: [
            Process {
                pid: 10,
                uid: 501,
                parent: 0,
                start: 1,
            },
            Process {
                pid: 20,
                uid: 501,
                parent: 0,
                start: 2,
            },
            Process {
                pid: 30,
                uid: 501,
                parent: 20,
                start: 3,
            },
            Process {
                pid: 40,
                uid: 501,
                parent: 30,
                start: 4,
            },
        ]
        .into_iter()
        .map(|p| (p.pid, p))
        .collect(),
        images: [(20, "/native"), (30, "/relay"), (40, "/devin")]
            .into_iter()
            .map(|(p, s)| (p, PathBuf::from(s)))
            .collect(),
        args: [
            (30, vec!["relay", "devin-acp", "--workspace", "one"]),
            (40, vec!["devin", "acp", "--process-model", "in-process"]),
        ]
        .into_iter()
        .map(|(p, a)| (p, a.into_iter().map(Into::into).collect()))
        .collect(),
        trusted: true,
        native: true,
        runtime: true,
        held: true,
    }
}
fn verify_table(t: &Table) -> Option<Verified> {
    let args = vec!["devin-acp".into(), "--workspace".into(), "one".into()];
    verify(
        t,
        &Expected {
            helper: Path::new("/relay"),
            arguments: &args,
            native: Path::new("/native"),
            runtime: Path::new("/devin"),
        },
        501,
        30,
        40,
        "owned-chat",
        Process {
            pid: 10,
            uid: 501,
            parent: 0,
            start: 1,
        },
    )
}
#[test]
fn exact_signed_native_ancestry_and_owned_held_child_are_required() {
    assert!(verify_table(&table()).is_some());
    for item in 0..8 {
        let mut t = table();
        match item {
            0 => t.trusted = false,
            1 => t.native = false,
            2 => t.runtime = false,
            3 => t.held = false,
            4 => t.processes.get_mut(&40).unwrap().parent = 20,
            5 => t.processes.get_mut(&30).unwrap().uid = 502,
            6 => t
                .images
                .insert(40, PathBuf::from("/other-devin"))
                .map(|_| ())
                .unwrap(),
            _ => {
                t.args
                    .get_mut(&30)
                    .unwrap()
                    .push("--other-workspace".into());
            }
        }
        assert!(verify_table(&t).is_none(), "mutation {item}");
    }
}
#[test]
fn basename_arguments_and_a_claimed_session_cannot_replace_signature_or_hold_proof() {
    let mut t = table();
    t.native = false;
    assert!(verify_table(&t).is_none());
    t.native = true;
    t.held = false;
    assert!(verify_table(&t).is_none());
    t.held = true;
    t.args.get_mut(&40).unwrap().push("--dangerous".into());
    assert!(verify_table(&t).is_none());
}
#[test]
fn missing_or_replaced_controller_birth_cannot_redeem_a_claim() {
    let mut t = table();
    t.processes.remove(&10);
    assert!(verify_table(&t).is_none());
    let mut t = table();
    t.processes.get_mut(&10).unwrap().start = 999;
    assert!(verify_table(&t).is_none());
}
