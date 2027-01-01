use super::*;
use serde_json::json;

fn page() -> Value {
    json!({"data":[
        {"payload":{"type":"control_request","request_id":"request-a","request":{
            "subtype":"remote_tool_call","name":"agent-relay-aws__send_relay_message",
            "input":{"to":"peer","text":"synthetic"},"tool_use_id":"tool-a",
            "device_call":{"session_id":"cse_thread_a"},
            "envelope":{"call_id":"call-a","caller":{"kind":"ccr_container"}}
        }}},
        {"payload":{"type":"control_response","response":{"request_id":"request-a","subtype":"success",
            "response":{"result":{"isError":false,"structuredContent":{"anthropic/remoteToolExecution":{
                "v":1,"call_id":"call-a","outcome":"completed","disposition":"ran","is_error":false,
                "output":{"mcp_structured_content":json!({"agent_relay_native_call":{
                    "v":1,"state":"pending","receipt":"fresh-server-receipt-a"
                }}).to_string()}
            }}}}
        }}}
    ]})
}

fn check(page: &Value) -> Result<Option<Witness>, Refusal> {
    inspect(
        &serde_json::to_vec(page).unwrap(),
        &Expected {
            session: "cse_thread_a",
            native_tool: "agent-relay-aws__send_relay_message",
            arguments: &json!({"to":"peer","text":"synthetic"}),
            receipt_digest: Sha256::digest(b"fresh-server-receipt-a").into(),
        },
    )
}

#[test]
fn provider_execution_receipt_identifies_the_actual_thread() {
    assert_eq!(
        check(&page()),
        Ok(Some(Witness {
            session: "cse_thread_a".into(),
            tool_use_id: "tool-a".into(),
            request_id: "request-a".into(),
            call_id: "call-a".into(),
        }))
    );
}

#[test]
fn completed_receipt_is_order_independent_but_missing_response_waits() {
    let mut p = page();
    p["data"].as_array_mut().unwrap().reverse();
    assert!(check(&p).unwrap().is_some());
    p["data"].as_array_mut().unwrap().remove(0);
    assert_eq!(check(&p), Ok(None));
}

#[test]
fn text_copies_and_model_inputs_do_not_establish_identity() {
    let mut p = page();
    let copied = p["data"][1]["payload"]["response"]["response"]["result"].clone();
    p["data"][1] = json!({"payload":{"type":"assistant","message":{"content":copied}}});
    p["data"][0]["payload"]["request"]["input"]["receipt"] = "fresh-server-receipt-a".into();
    assert_eq!(check(&p), Ok(None));
}

#[test]
fn exact_source_tool_arguments_and_call_binding_are_required() {
    for (pointer,value) in [
        ("/data/0/payload/request/device_call/session_id",json!("cse_thread_b")),
        ("/data/0/payload/request/name",json!("another-server__send_relay_message")),
        ("/data/0/payload/request/input/to",json!("different-peer")),
        ("/data/0/payload/request/tool_use_id",json!("")),
        ("/data/0/payload/request/envelope/caller/kind",json!("unknown")),
        ("/data/0/payload/request/subtype",json!("unknown")),
        ("/data/1/payload/response/request_id",json!("different-request")),
        ("/data/1/payload/response/response/result/structuredContent/anthropic~1remoteToolExecution/call_id",json!("other-call")),
    ] {
        let mut p=page(); *p.pointer_mut(pointer).unwrap()=value;
        assert_eq!(check(&p),Err(Refusal::ReceiptMismatch),"{pointer}");
    }
}

#[test]
fn failed_cancelled_or_unknown_native_execution_is_refused() {
    for (pointer,value) in [
        ("/data/1/payload/response/subtype",json!("error")),
        ("/data/1/payload/response/response/result/isError",json!(true)),
        ("/data/1/payload/response/response/result/structuredContent/anthropic~1remoteToolExecution/v",json!(2)),
        ("/data/1/payload/response/response/result/structuredContent/anthropic~1remoteToolExecution/outcome",json!("cancelled")),
        ("/data/1/payload/response/response/result/structuredContent/anthropic~1remoteToolExecution/disposition",json!("skipped")),
        ("/data/1/payload/response/response/result/structuredContent/anthropic~1remoteToolExecution/is_error",json!(true)),
    ] {
        let mut p=page(); *p.pointer_mut(pointer).unwrap()=value;
        assert_eq!(check(&p),Err(Refusal::ReceiptMismatch),"{pointer}");
    }
}

#[test]
fn duplicate_native_requests_or_receipts_are_ambiguous() {
    for index in [0, 1] {
        let mut p = page();
        let copy = p["data"][index].clone();
        p["data"].as_array_mut().unwrap().push(copy);
        assert_eq!(check(&p), Err(Refusal::AmbiguousReceipt));
    }
}

#[test]
fn invalid_or_oversized_evidence_is_explicit() {
    let args = json!({});
    let expected = Expected {
        session: "cse_a",
        native_tool: "mcp__tool",
        arguments: &args,
        receipt_digest: [0; 32],
    };
    assert_eq!(
        inspect(b"invalid", &expected),
        Err(Refusal::InvalidEvidence)
    );
    assert_eq!(inspect(br#"{}"#, &expected), Err(Refusal::InvalidEvidence));
    assert_eq!(
        inspect(&vec![b' '; MAX_BYTES + 1], &expected),
        Err(Refusal::EvidenceLimit)
    );
}
