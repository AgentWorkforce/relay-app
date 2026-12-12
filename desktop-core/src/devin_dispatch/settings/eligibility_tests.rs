use super::*;
use std::cell::Cell;

fn saved(preference: Option<bool>) -> setup::Choice {
    let scope = setup::Scope {
        site: "https://relay.example".into(),
        workspace: "workspace".into(),
        account: "account".into(),
    };
    let mut choice = setup::Choice::new(
        scope,
        "generation",
        setup::entry("agent-relay-devin-test", Path::new("/fixture/helper"), &[]),
    )
    .unwrap();
    choice.preference = preference;
    choice
}

#[test]
fn explicit_off_does_not_read_operating_system_eligibility() {
    let old = saved(Some(false));
    for (preference, previous) in [(Some(false), None), (None, Some(&old))] {
        let called = Cell::new(false);
        let result = check_launch_choice(preference, previous, || {
            called.set(true);
            Err(io::Error::new(io::ErrorKind::Unsupported, "not eligible"))
        });
        assert!(result.is_ok());
        assert!(!called.get());
    }
}

#[test]
fn default_on_and_explicit_on_require_eligibility_before_setup() {
    let off = saved(Some(false));
    for (preference, previous) in [(None, None), (Some(true), Some(&off))] {
        let calls = Cell::new(0);
        let result = check_launch_choice(preference, previous, || {
            calls.set(calls.get() + 1);
            Err(io::Error::new(io::ErrorKind::Unsupported, "not eligible"))
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Unsupported);
        assert_eq!(calls.get(), 1);
    }
}
