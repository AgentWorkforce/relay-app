use super::*;

#[test]
fn negotiation_does_not_claim_unsupported_client_filesystem_or_child_media() {
    let request=initialize_request(&json!({"protocolVersion":2,"info":{"name":"native"},"capabilities":{"elicitation":{"form":{}}}})).unwrap();
    assert_eq!(request["protocolVersion"], 1);
    assert_eq!(request["clientCapabilities"]["fs"]["writeTextFile"], false);
    assert_eq!(request["clientCapabilities"]["terminal"], false);
    let response=initialize_response(&json!({"protocolVersion":1,"agentInfo":{"name":"devin"},"agentCapabilities":{"promptCapabilities":{"image":true,"audio":false},"mcpCapabilities":{"http":true}}})).unwrap();
    assert_eq!(
        response["capabilities"]["session"]["prompt"],
        json!({"image":{}})
    );
    assert_eq!(
        response["capabilities"]["session"]["mcp"],
        json!({"stdio":{},"http":{}})
    );
    assert_eq!(response["authMethods"], json!([]));
    assert_eq!(
        initialize_request(&json!({"protocolVersion":1})),
        Err(Invalid::Protocol)
    );
    assert_eq!(
        initialize_response(&json!({"protocolVersion":2})),
        Err(Invalid::Protocol)
    );
}

#[test]
fn permission_choices_and_tool_context_reach_the_person_without_an_answer() {
    let input = json!({"sessionId":"native","toolCall":{"toolCallId":"call","title":"Write file","rawInput":{"path":"synthetic.txt"}},"options":[{"optionId":"yes","kind":"allow_once","name":"Allow"},{"optionId":"no","kind":"reject_once","name":"Reject"}],"_meta":{"opaque":"keep"}});
    let mapped = permission(&input, "native").unwrap();
    assert_eq!(mapped["options"], input["options"]);
    assert_eq!(mapped["subject"]["toolCall"], input["toolCall"]);
    assert_eq!(mapped["_meta"], input["_meta"]);
    assert_eq!(mapped["title"], "Write file");
    assert!(mapped.get("outcome").is_none());
    assert_eq!(permission(&input, "other-session"), Err(Invalid::Session));
}

#[test]
fn streaming_chunks_keep_correlated_message_ids_and_tool_updates() {
    let chunk = json!({"sessionId":"native","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hello"}}});
    let mapped = update(&chunk, "native", "stable-id").unwrap();
    assert_eq!(mapped["update"]["messageId"], "stable-id");
    assert_eq!(mapped["update"]["content"], chunk["update"]["content"]);
    assert_eq!(update(&chunk, "wrong", "stable-id"), Err(Invalid::Session));
    let tool = json!({"sessionId":"native","update":{"sessionUpdate":"tool_call","toolCallId":"call","status":"pending","rawInput":{"safe":"synthetic"}}});
    let mapped = update(&tool, "native", "").unwrap();
    assert_eq!(mapped["update"]["sessionUpdate"], "tool_call_update");
    assert_eq!(mapped["update"]["rawInput"], tool["update"]["rawInput"]);
}

#[test]
fn configuration_and_command_snapshots_preserve_the_current_choices() {
    let original = json!([{"id":"model","name":"Model","type":"select","currentValue":"current","options":[{"group":"g","name":"Models","options":[{"value":"current","name":"Current"}]}]}]);
    let mapped = config_options(&original).unwrap();
    assert_eq!(mapped[0]["configId"], "model");
    assert_eq!(mapped[0]["currentValue"], "current");
    assert_eq!(mapped[0]["options"][0]["groupId"], "g");
    assert_eq!(
        mapped[0]["options"][0]["options"],
        original[0]["options"][0]["options"]
    );
    let commands = commands(&json!([{"name":"test","input":{"hint":"argument"}}])).unwrap();
    assert_eq!(commands[0]["type"], "command");
    assert_eq!(
        commands[0]["input"],
        json!({"hint":"argument","type":"unstructured"})
    );
}

#[test]
fn unknown_or_malformed_events_cannot_announce_hidden_work() {
    for update_value in [
        json!({"sessionUpdate":"current_mode_update","currentModeId":"dangerous"}),
        json!({"sessionUpdate":"future_variant"}),
    ] {
        assert_eq!(
            update(
                &json!({"sessionId":"native","update":update_value}),
                "native",
                ""
            ),
            Err(Invalid::Unsupported)
        );
    }
    assert_eq!(
        permission(
            &json!({"sessionId":"native","toolCall":{},"options":[]}),
            "native"
        ),
        Err(Invalid::Shape)
    );
    assert_eq!(
        config_options(&json!([{"name":"missing ID"}])),
        Err(Invalid::Shape)
    );
}
