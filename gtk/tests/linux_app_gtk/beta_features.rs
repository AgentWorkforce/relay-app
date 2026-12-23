//! Beta features on a stable build (`beta_features.rs`,
//! `docs/beta-features.md`): the header's Agents tab is never shown. The
//! test runs as a stable build with `StableForTests`. The Mac's
//! `WorkspaceShell` hides its Chat and Agents tabs the same way.

use super::*;
use agent_relay_app::beta_features::StableForTests;

/// Redraws the header, as moving between sections does.
fn redraw(case: &Case) {
    case.app.go(Page::Settings(Pane::General));
    case.app.go(Page::Sessions);
}

fn a_stable_build_never_shows_the_agents_tab(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let shell = case.app.shell().unwrap();
    assert!(
        shell.agents_tab.get_visible(),
        "a development build shows the tab"
    );

    let stable = StableForTests::start();
    redraw(&case);
    assert_eq!(case.app.page(), Page::Sessions);
    assert!(!shell.agents_tab.get_visible(), "a stable build hides it");
    case.app.go(Page::Settings(Pane::General));
    assert!(!shell.agents_tab.get_visible(), "and in Settings");

    drop(stable);
    redraw(&case);
    assert!(shell.agents_tab.get_visible());
}

pub const TESTS: &[(&str, Test)] = &[(
    "a_stable_build_never_shows_the_agents_tab",
    a_stable_build_never_shows_the_agents_tab,
)];
