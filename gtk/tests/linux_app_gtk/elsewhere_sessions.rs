//! The list of the person's sessions from their other computers.

use super::pages::named;
use super::*;
use agent_relay_app::models::{ELSEWHERE_ACTION, ELSEWHERE_TITLE};
use agent_relay_desktop_core::contract::session_continue::SessionContinueParams;

fn session(id: &str, title: Option<&str>) -> Value {
    json!({"session_id": id, "source": "claude", "title": title, "project": "github.com/acme/web"})
}

fn open_list(case: &Case) -> gtk::Window {
    case.sign_in();
    case.app.show_window();
    case.settle();
    let shell = case.app.shell().unwrap();
    let open: gtk::Button = named(&shell.header_search, "elsewhere-sessions").remove(0);
    case.pump(|_| open.is_visible());
    open.emit_clicked();
    case.settle();
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::Window>().ok())
        .find(|window| {
            window.widget_name() == "elsewhere-sessions-window" && window.is_visible()
        })
        .expect("the button opens the list")
}

fn a_session_from_another_computer_is_copied_and_opened(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, |core| {
        core.answer(
            "sessions.elsewhere",
            Answer::with(|params| async move {
                Ok(if params["cursor"].is_null() {
                    json!({"sessions": [session("far", Some("Fix login"))], "next_cursor": "older"})
                } else {
                    json!({"sessions": [session("far", Some("Fix login")), session("old", None)]})
                })
            }),
        );
        core.answer(
            "sessions.continue_here",
            json!({"session_id": "copy", "restored": 4, "omitted": 0, "unfinished_calls": 0,
                   "command": {"executable": "claude", "args": ["--resume", "copy"], "cwd": "/w/web"}}),
        );
    });
    let window = open_list(&case);
    assert_eq!(window.title().as_deref(), Some(ELSEWHERE_TITLE));
    assert!(labels(&window).iter().any(|label| label == "Fix login"));

    buttons(&window, "Show older sessions").remove(0).emit_clicked();
    case.pump(|_| labels(&window).iter().any(|label| label == "Untitled session"));
    assert_eq!(
        buttons(&window, ELSEWHERE_ACTION).len(),
        2,
        "a session on two pages is listed once"
    );

    let action: gtk::Button = named(&window, "elsewhere-continue").remove(0);
    let note: gtk::Label = named(&window, "elsewhere-note").remove(0);
    let params = SessionContinueParams {
        session_id: "far".into(),
        source: "claude".into(),
        directory: "/w/web".into(),
    };
    let working = Rc::default();
    case.app
        .continue_session_here(params.clone(), &working, &action, &note);
    case.app
        .continue_session_here(params, &working, &action, &note);
    case.pump(|case| !case.desktop.opened.borrow().is_empty());
    case.settle();
    assert_eq!(
        case.called("sessions.continue_here"),
        [json!({"session_id": "far", "source": "claude", "directory": "/w/web"})],
        "a second press does not make a second copy"
    );
    assert_eq!(
        *case.desktop.opened.borrow(),
        ["cd -- '/w/web' && claude --resume 'copy'"]
    );
    assert_eq!(
        note.text(),
        "Copied to this computer. If it did not open, run claude --resume copy in /w/web."
    );
    assert!(!action.is_visible());
    window.close();
}

fn a_list_the_server_refuses_says_why_and_can_be_tried_again(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, |core| {
        core.answer(
            "sessions.elsewhere",
            Answer::with(|_| async move {
                Err(RpcError::new(ErrorKind::Conflict, "Not served yet."))
            }),
        );
    });
    let window = open_list(&case);
    assert!(labels(&window).iter().any(|label| label == "Not served yet."));
    buttons(&window, "Try again").remove(0).emit_clicked();
    case.pump(|case| case.called("sessions.elsewhere").len() == 2);
    window.close();
}

pub(super) const TESTS: &[(&str, Test)] = &[
    (
        "a_session_from_another_computer_is_copied_and_opened",
        a_session_from_another_computer_is_copied_and_opened,
    ),
    (
        "a_list_the_server_refuses_says_why_and_can_be_tried_again",
        a_list_the_server_refuses_says_why_and_can_be_tried_again,
    ),
];
