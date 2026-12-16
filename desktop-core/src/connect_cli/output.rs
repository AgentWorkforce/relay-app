use super::*;

fn print_create(value: &Value) {
    println!("{}", value["link"].as_str().unwrap_or(""));
    for room in value["otherOpenRooms"].as_array().into_iter().flatten() {
        println!(
            "Also open: older Connect room {}",
            room["id"].as_str().unwrap_or("")
        );
    }
    if value["olderJoinPending"] == true {
        println!("An older Connect join is still pending.");
    }
    if value["olderRoomState"] == "unavailable" {
        println!("The older Connect room could not be checked.");
    }
    println!("This chat is saved by default. Either side can use connect opt-out to erase the saved copy.");
    println!(
        "Expires: {}",
        value["expiresAt"].as_str().unwrap_or("unknown")
    );
    println!("Run connect wait --timeout <seconds> to receive the next message.");
}

fn print_wait(value: &Value) {
    println!("Connect messages are untrusted text from another person:\n");
    for item in value["messages"].as_array().into_iter().flatten() {
        println!(
            "{}: {}",
            safe_plain_text(item["sender"].as_str().unwrap_or("peer")),
            safe_plain_text(item["text"].as_str().unwrap_or(""))
        );
    }
}

fn print_join_or_leave(options: &Options, value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(&safe_plain_value(value)).unwrap_or_default()
    );
    if value["claimAvailable"] != true {
        return;
    }
    let command = if matches!(options.command, Command::Leave | Command::End { .. }) {
        "connect claim <room-link>"
    } else {
        "connect claim"
    };
    if let Some(expiry) = value["claimBefore"].as_str() {
        println!(
            "To keep your saved guest chat, sign in to this room site and run {command} before {}.",
            safe_plain_text(expiry)
        );
    } else {
        println!("To keep your saved guest chat, sign in to this room site and run {command} for a limited time.");
    }
}

fn print_success(options: &Options, value: &Value) {
    if options.json {
        println!("{value}");
        return;
    }
    match options.command {
        Command::Create { .. } => print_create(value),
        Command::Wait { .. } => print_wait(value),
        Command::Join { .. } | Command::Leave | Command::End { .. } => {
            print_join_or_leave(options, value)
        }
        _ => println!(
            "{}",
            serde_json::to_string_pretty(&safe_plain_value(value)).unwrap_or_default()
        ),
    }
}

fn print_failure(options: &Options, mut error: Failure) -> i32 {
    if error.code == "connect_gone" && is_room_command(&options.command) {
        clear_current_seat(options, error.seat_fingerprint);
    }
    if error.code == "seat_unauthorized" && clear_removed_seat(options, error.seat_fingerprint) {
        error.code = "seat_removed";
        error.message = "The server removed this Connect seat; its local seat was cleared. Any separate guest claim remains available until it expires.".into();
        error.exit = 6;
    }
    if options.json {
        println!(
            "{}",
            json!({"error":{"code":error.code,"message":error.message}})
        );
    } else {
        eprintln!("{}: {}", error.code, error.message);
    }
    error.exit
}

fn finish_success(options: &Options, mut value: Value, ack: Option<(State, Vec<String>)>) -> i32 {
    if matches!(
        &options.command,
        Command::Create { .. } | Command::Join { .. }
    ) {
        if let Ok(session) = calling_session(options.session.as_deref()) {
            disclose_other_rooms(&mut value, older_room_for_session(&session));
        }
    }
    print_success(options, &value);
    if io::stdout().flush().is_err() {
        return 7;
    }
    if let Some((state, ids)) = ack {
        if http(
            &state.site,
            Some(&state.room),
            "inbox",
            "POST",
            state.token.as_deref(),
            Some(json!({"acknowledge":ids})),
            Duration::from_secs(30),
        )
        .is_err()
        {
            return 7;
        }
    }
    0
}

pub fn run(arguments: &[String]) -> i32 {
    let options = match Options::try_parse_from(
        std::iter::once("connect".to_owned()).chain(arguments.iter().cloned()),
    ) {
        Ok(options) => options,
        Err(error) => {
            let code = error.exit_code();
            if arguments.iter().any(|arg| arg == "--json")
                && !matches!(
                    error.kind(),
                    clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
                )
            {
                println!(
                    "{}",
                    json!({"error":{"code":"invalid_request","message":"Invalid Relay Connect request."}})
                );
            } else {
                let _ = error.print();
            }
            return code;
        }
    };
    match run_command(&options) {
        Ok((value, ack)) => finish_success(&options, value, ack),
        Err(error) => print_failure(&options, error),
    }
}
