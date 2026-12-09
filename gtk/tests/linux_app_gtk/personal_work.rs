//! Skip's landing page has no work/suggestions section below its composer.
use super::*;
fn skip_keeps_the_landing_page_focused_on_the_conversation(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in_home();
    let home = case.app.shell().unwrap().home.root.clone();
    let shown = labels(&home);
    for removed in ["Your work", "Current work", "Suggestions"] {
        assert!(
            !shown.contains(&removed.to_string()),
            "{removed} in {shown:?}"
        );
    }
    assert_eq!(case.app.page(), Page::Sessions);
}
pub const TESTS: &[(&str, Test)] = &[(
    "skip_keeps_the_landing_page_focused_on_the_conversation",
    skip_keeps_the_landing_page_focused_on_the_conversation,
)];
