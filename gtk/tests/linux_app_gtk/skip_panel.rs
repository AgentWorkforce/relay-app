//! The Skip panel (`ui/skip_panel.rs`): off unless the core says it is on;
//! on, it summarizes the page shown, offers and runs Skip's navigation,
//! answers questions, collapses, and has its switch in Settings › Messages.
//! The Mac's `SkipPanelModel` behaves the same.

use super::*;
use agent_relay_app::models::{
    SkipPanelLayout, SKIP_NO_PAGE, SKIP_SETTING_TITLE, SKIP_TITLE,
};

const SUMMARY: &str = "Two sessions; fix-ci looks stuck.";
const ANSWER: &str = "Searching for fix-ci.";

fn on(core: &FakeCore, enabled: bool) {
    core.answer(
        "skip_panel.state",
        json!({"enabled": enabled, "enabled_by_environment": false}),
    );
}

fn answers(core: &FakeCore) {
    on(core, true);
    core.answer(
        "skip_panel.ask",
        Answer::with(|params: Value| async move {
            let action = |kind: &str, extra: Value| {
                let mut action = json!({"kind": kind, "label": null, "session_id": null,
                    "query": null, "pane": null, "show": null, "layout": null});
                for (key, value) in extra.as_object().unwrap() {
                    action[key] = value.clone();
                }
                action
            };
            Ok(if params["question"].is_null() {
                json!({"message": SUMMARY, "suggestions": ["Why is fix-ci stuck?"],
                    "actions": [action("open_settings", json!({"pane": "relay"}))]})
            } else {
                json!({"message": ANSWER, "suggestions": [],
                    "actions": [action("search_sessions", json!({"query": "fix-ci"}))]})
            })
        }),
    );
    core.answer(
        "skip_panel.set_enabled",
        json!({"enabled": false, "enabled_by_environment": false}),
    );
}

/// Whether `widget` is set to show, whether or not the window is.
fn shown(widget: &impl IsA<gtk::Widget>) -> bool {
    widget.property::<bool>("visible")
}

fn panel_labels(case: &Case) -> Vec<String> {
    labels(&case.app.shell().unwrap().skip.root)
}

fn says(case: &Case, line: &str) -> bool {
    panel_labels(case).iter().any(|label| label.contains(line))
}

/// A core without the panel, or with it off, shows none.
fn the_skip_panel_is_hidden_until_turned_on(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.settle();
    assert!(!shown(&case.app.shell().unwrap().skip.root));
    let case = Case::with(runtime, |core| on(core, false));
    case.sign_in();
    case.pump(|case| case.app.with_state(|state| state.skip.state.is_some()));
    case.settle();
    assert!(!shown(&case.app.shell().unwrap().skip.root));
    assert!(case.called("skip_panel.ask").is_empty());
}

fn the_skip_panel_summarizes_answers_and_navigates(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, answers);
    case.sign_in();
    case.pump(|case| shown(&case.app.shell().unwrap().skip.root));
    assert!(panel_labels(&case).contains(&SKIP_TITLE.to_string()));

    // The page is summarized once it rests; a summary only offers to go
    // somewhere.
    case.pump(|case| says(case, SUMMARY));
    let asked = case.called("skip_panel.ask");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["page"]["title"], "Sessions");
    assert!(asked[0]["question"].is_null());
    assert!(asked[0]["page"]["text"]
        .as_str()
        .unwrap()
        .starts_with("Sessions on this computer"));
    assert_eq!(case.app.page(), Page::Sessions);
    let skip = case.app.shell().unwrap().skip.root.clone();
    let offered = buttons(&skip, "Open Settings › Messages");
    assert_eq!(offered.len(), 1);
    assert_eq!(buttons(&skip, "Why is fix-ci stuck?").len(), 1);

    // A click goes there, and the switch is in that pane.
    offered[0].emit_clicked();
    case.pump(|case| case.app.page() == Page::Settings(Pane::Relay));
    assert!(case.settings_labels().contains(&SKIP_SETTING_TITLE.to_string()));
    case.pump(|case| case.called("skip_panel.ask").len() == 2);
    assert_eq!(
        case.called("skip_panel.ask")[1]["page"]["title"],
        "Settings › Messages"
    );

    // A question's actions run at once and are noted.
    case.pump(|case| case.app.with_state(|state| !state.skip.asking()));
    let entry = case.app.shell().unwrap().skip.entry.clone();
    entry.set_text("Find fix-ci");
    entry.emit_activate();
    case.pump(|case| case.app.page() == Page::Sessions);
    let question = case.called("skip_panel.ask").into_iter().find(|ask| !ask["question"].is_null());
    let question = question.expect("the question was asked");
    assert_eq!(question["question"], "Find fix-ci");
    assert_eq!(question["turns"][0]["role"], "assistant");
    assert!(case.app.with_state(|state| state.session_search == "fix-ci"));
    assert!(entry.text().is_empty());

    // Collapsed, it is a rail that opens it again, and stays collapsed.
    case.app.set_skip_layout(SkipPanelLayout::Collapsed);
    let shell = case.app.shell().unwrap();
    assert!(!shown(&shell.skip.column));
    assert_eq!(case.app.skip_layout(), SkipPanelLayout::Collapsed);
    case.app.set_skip_layout(SkipPanelLayout::FullWindow);
    assert!(!shown(&shell.root), "the panel fills the window");
    case.app.set_skip_layout(SkipPanelLayout::Expanded);
    assert!(shown(&shell.root) && shown(&shell.skip.column));
    assert!(!panel_labels(&case).contains(&SKIP_NO_PAGE.to_string()));
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "the_skip_panel_is_hidden_until_turned_on",
        the_skip_panel_is_hidden_until_turned_on,
    ),
    (
        "the_skip_panel_summarizes_answers_and_navigates",
        the_skip_panel_summarizes_answers_and_navigates,
    ),
];
