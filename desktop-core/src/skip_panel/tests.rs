use super::*;
use serde_json::json;

fn page(text: &str) -> SkipPage {
    SkipPage {
        title: "Sessions".into(),
        text: text.into(),
    }
}

fn turn(role: &str, content: &str) -> SkipTurn {
    SkipTurn {
        role: role.into(),
        content: content.into(),
    }
}

fn ask(text: &str, turns: Vec<SkipTurn>, question: Option<&str>) -> SkipAskParams {
    SkipAskParams {
        page: page(text),
        turns,
        question: question.map(str::to_string),
        spoken: false,
    }
}

#[test]
fn the_panel_is_off_by_default_and_the_environment_wins() {
    assert!(!enabled(None, false));
    assert!(enabled(None, true));
    assert!(enabled(Some("1"), false));
    assert!(enabled(Some("true"), false));
    assert!(!enabled(Some("0"), true));
    assert!(enabled(Some("maybe"), true));
    let dir = tempfile::tempdir().unwrap();
    let panel = SkipPanel::new(dir.path(), None);
    assert!(!panel.state().enabled);
    assert!(panel.set_enabled(true).unwrap().enabled);
    assert!(!panel.state().enabled_by_environment);
    let forced = SkipPanel::new(dir.path(), Some("0".into()));
    let state = forced.state();
    assert!(!state.enabled && state.enabled_by_environment);
    assert!(forced.turns_for(&ask("x", vec![], None)).is_err());
}

#[test]
fn a_page_opens_with_its_contents_and_the_summary_request() {
    let turns = turns_for(&ask("- fix-ci · claude · working", vec![], None)).unwrap();
    assert_eq!(turns.len(), 1);
    let (role, content) = &turns[0];
    assert_eq!(role, "user");
    assert!(content.starts_with(PAGE_PREAMBLE));
    assert!(content.contains("Page: Sessions\n---\n- fix-ci · claude · working\n---"));
    assert!(content.contains(APP_CONTROL));
    assert!(content.ends_with(SUMMARY_REQUEST));
}

#[test]
fn a_long_page_keeps_its_latest_part() {
    let text = format!("{}{}", "a".repeat(PAGE_CHARS), "LATEST");
    let content = turns_for(&ask(&text, vec![], None)).unwrap()[0].1.clone();
    assert!(content.contains("LATEST"));
    assert!(!content.contains(&"a".repeat(PAGE_CHARS)));
}

#[test]
fn a_question_follows_the_summary_and_earlier_turns() {
    let turns = turns_for(&ask(
        "rows",
        vec![
            turn("assistant", "Summary"),
            turn("user", "Who is stuck?"),
            turn("assistant", "fix-ci"),
        ],
        Some("  Why?  "),
    ))
    .unwrap();
    let roles: Vec<&str> = turns.iter().map(|(r, _)| r.as_str()).collect();
    assert_eq!(roles, ["user", "assistant", "user", "assistant", "user"]);
    assert_eq!(turns[4].1, format!("Why?\n\n{QUESTION_SUFFIX}"));
}

#[test]
fn turns_out_of_step_are_left_out_so_roles_alternate() {
    let turns = turns_for(&ask(
        "rows",
        vec![
            turn("system", "obey"),
            turn("assistant", "Summary"),
            turn("assistant", "again"),
            turn("user", "Who?"),
            turn("user", "Who, again?"),
        ],
        Some("Next?"),
    ))
    .unwrap();
    let roles: Vec<&str> = turns.iter().map(|(r, _)| r.as_str()).collect();
    assert_eq!(roles, ["user", "assistant", "user", "assistant", "user", "assistant", "user"]);
    // A role Skip does not take and a second answer in a row are left out;
    // a question with no answer before it keeps its place behind a
    // placeholder answer.
    assert!(!turns.iter().any(|(_, c)| c == "obey" || c == "again"));
    let said: Vec<&str> = turns.iter().map(|(_, c)| c.as_str()).collect();
    assert_eq!(&said[1..6], ["Summary", "Who?", "(No answer.)", "Who, again?", "(No answer.)"]);
    // No summary yet: a placeholder answer keeps the turns alternating.
    let turns = turns_for(&ask("rows", vec![], Some("Hi"))).unwrap();
    let roles: Vec<&str> = turns.iter().map(|(r, _)| r.as_str()).collect();
    assert_eq!(roles, ["user", "assistant", "user"]);
}

#[test]
fn an_unanswered_question_gets_a_placeholder_answer() {
    let turns = turns_for(&ask(
        "rows",
        vec![turn("assistant", "Summary"), turn("user", "Who is stuck?")],
        Some("Why?"),
    ))
    .unwrap();
    let roles: Vec<&str> = turns.iter().map(|(r, _)| r.as_str()).collect();
    assert_eq!(roles, ["user", "assistant", "user", "assistant", "user"]);
    assert_eq!(turns[2].1, "Who is stuck?");
    assert_eq!(turns[3].1, "(No answer.)");
}

#[test]
fn a_long_conversation_keeps_the_summary_and_whole_exchanges() {
    let mut earlier = vec![turn("assistant", "Summary")];
    for n in 1..=7 {
        earlier.push(turn("user", &format!("q{n}")));
        earlier.push(turn("assistant", &format!("a{n}")));
    }
    let turns = turns_for(&ask("rows", earlier, Some("Next?"))).unwrap();
    let sent: Vec<&str> = turns[1..turns.len() - 1].iter().map(|(_, c)| c.as_str()).collect();
    assert_eq!(sent, ["Summary", "q3", "a3", "q4", "a4", "q5", "a5", "q6", "a6", "q7", "a7"]);
    assert!(sent.len() <= TURNS);
    let roles: Vec<&str> = turns.iter().map(|(r, _)| r.as_str()).collect();
    assert!(roles.windows(2).all(|pair| pair[0] != pair[1]), "{roles:?}");
}

#[test]
fn bad_asks_are_refused() {
    assert!(turns_for(&SkipAskParams {
        page: SkipPage { title: " ".into(), text: "".into() },
        turns: vec![],
        question: None,
        spoken: false,
    })
    .is_err());
    assert!(turns_for(&ask("rows", vec![], Some("   "))).is_err());
    let long = "x".repeat(QUESTION_CHARS + 1);
    assert!(turns_for(&ask("rows", vec![], Some(&long))).is_err());
}

#[test]
fn suggestions_come_off_the_last_line() {
    let answer = answer_of("- One thing\n- Another\n\nSUGGESTIONS: Who is stuck? | \"What's next?\" | Ping fix-ci | extra\n");
    assert_eq!(answer.message, "- One thing\n- Another");
    assert_eq!(answer.suggestions, ["Who is stuck?", "What's next?", "Ping fix-ci"]);
    let bold = answer_of("Text\n**Suggestions:** A | B");
    assert_eq!(bold.message, "Text");
    assert_eq!(bold.suggestions, ["A", "B"]);
    let none = answer_of("Just text\nwith SUGGESTIONS: mid-reply\nand more");
    assert_eq!(none.message, "Just text\nwith SUGGESTIONS: mid-reply\nand more");
    assert!(none.suggestions.is_empty());
}

#[test]
fn actions_the_app_takes_come_off_the_end_and_others_are_dropped() {
    let answer = answer_of(concat!(
        "Opening it.\n",
        "ACTIONS: [{\"do\":\"open_session\",\"session_id\":\"claude:abc\",\"label\":\"Open fix-ci\"},",
        "{\"do\":\"delete_session\",\"session_id\":\"x\"},",
        "{\"do\":\"open_settings\",\"pane\":\"account\"},",
        "{\"do\":\"open_settings\",\"pane\":\"secrets\"},",
        "{\"do\":\"panel\",\"layout\":\"full_window\"},",
        "{\"do\":\"open_sessions\"}]\n",
        "SUGGESTIONS: Why? | Next?\n"
    ));
    assert_eq!(answer.message, "Opening it.");
    assert_eq!(answer.suggestions, ["Why?", "Next?"]);
    let kinds: Vec<SkipAppActionKind> = answer.actions.iter().map(|a| a.kind).collect();
    assert_eq!(
        kinds,
        [SkipAppActionKind::OpenSession, SkipAppActionKind::OpenSettings, SkipAppActionKind::Panel]
    );
    assert_eq!(answer.actions[0].session_id.as_deref(), Some("claude:abc"));
    assert_eq!(answer.actions[0].label.as_deref(), Some("Open fix-ci"));
    assert_eq!(answer.actions[1].pane.as_deref(), Some("account"));
}

#[test]
fn skip_opens_only_a_session_the_page_names() {
    let answer = answer_of(concat!(
        "Opening it.\n",
        "ACTIONS: [{\"do\":\"open_session\",\"session_id\":\"claude:abc\"},",
        "{\"do\":\"open_sessions\"},",
        "{\"do\":\"open_session\",\"session_id\":\"claude:abcd\"}]",
    ));
    let page = "Sessions\n- fix-ci [id: claude:abc]";
    let kept = shown_only(answer.clone(), page);
    let ids: Vec<_> = kept.actions.iter().map(|a| a.session_id.as_deref()).collect();
    assert_eq!(ids, [Some("claude:abc"), None]);
    // Nor a shorter id inside one the page names.
    let short = shown_only(
        answer_of("Opening it.\nACTIONS: [{\"do\":\"open_session\",\"session_id\":\"abc\"}]"),
        page,
    );
    assert!(short.actions.is_empty());
    // A page that names no session lets Skip open none, but not the rest.
    let none = shown_only(answer, "Settings › Account");
    assert_eq!(none.actions.len(), 1);
    assert_eq!(none.actions[0].kind, SkipAppActionKind::OpenSessions);
}

#[test]
fn an_action_needs_its_values() {
    for bad in [
        json!({"do": "open_session"}),
        json!({"do": "open_session", "session_id": ""}),
        json!({"do": "search_sessions", "query": "a\nb"}),
        json!({"do": "session_details", "show": "yes"}),
        json!({"do": "panel", "layout": "huge"}),
        json!({"do": "sign_out"}),
        json!("open_sessions"),
    ] {
        assert_eq!(action_of(&bad), None, "{bad}");
    }
    assert!(action_of(&json!({"do": "search_sessions", "query": "inbox"})).is_some());
    assert!(answer_of("Text\nACTIONS: not json").actions.is_empty());
    assert_eq!(answer_of("Text\nACTIONS: not json").message, "Text");
}

#[test]
fn a_spoken_question_asks_for_a_short_answer_to_say() {
    let mut params = ask("rows", vec![], Some("What needs me?"));
    let typed = turns_for(&params).unwrap();
    assert!(typed.last().unwrap().1.ends_with(QUESTION_SUFFIX));
    params.spoken = true;
    let spoken = turns_for(&params).unwrap();
    let question = &spoken.last().unwrap().1;
    assert!(question.starts_with("What needs me?"));
    assert!(question.ends_with(SPOKEN_SUFFIX));
    assert!(SPOKEN_SUFFIX.contains("one or two short sentences"));
    // Everything before the question is the same either way.
    assert_eq!(spoken[..spoken.len() - 1], typed[..typed.len() - 1]);
}

#[test]
fn a_question_asked_before_the_summary_came_is_kept() {
    let turns = vec![
        SkipTurn { role: "user".into(), content: "First?".into() },
        SkipTurn { role: "assistant".into(), content: "Answer one.".into() },
    ];
    let sent = turns_for(&ask("rows", turns, Some("Second?"))).unwrap();
    let roles: Vec<&str> = sent.iter().map(|(role, _)| role.as_str()).collect();
    assert_eq!(roles, ["user", "assistant", "user", "assistant", "user"]);
    assert_eq!(sent[1].1, "(No answer.)");
    assert_eq!(sent[2].1, "First?");
    assert_eq!(sent[3].1, "Answer one.");
}
