use super::*;
impl Bridge {
    pub fn frontend(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        if self.closed {
            return Err(Invalid::Closed);
        }
        if frame["jsonrpc"] != "2.0" {
            return Err(Invalid::Frame);
        }
        let Some(method) = frame["method"].as_str() else {
            return self
                .sessions
                .values_mut()
                .next()
                .ok_or(Invalid::Unmatched)?
                .actor
                .answer(frame);
        };
        let params = &frame["params"];
        if method == "$/cancel_request" {
            let Ok(mapped) = self.requests.cancellation(&params["requestId"]) else {
                return Ok(vec![]);
            };
            return Ok(vec![Effect::Child(
                json!({"jsonrpc":"2.0","method":"$/cancel_request","params":{"requestId":mapped}}),
            )]);
        }
        if method == "session/cancel" {
            let Some(live) = params["sessionId"]
                .as_str()
                .and_then(|sid| self.sessions.get_mut(sid))
            else {
                return Ok(vec![]);
            };
            return Ok(live.actor.cancel());
        }
        if !Requests::valid_id(&frame["id"]) {
            return Err(Invalid::Frame);
        }
        if method == "initialize" {
            return self.initialize(frame);
        }
        if !self.ready {
            return Ok(vec![error(&frame["id"], -32000, "Initialize first.")]);
        }
        match method {
            "session/new" => self.new_session(frame),
            "session/list" => self.list_sessions(frame),
            _ => self.owned_request(frame, method),
        }
    }
    fn initialize(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        let id = &frame["id"];
        if self.ready || self.initializing {
            return Ok(vec![error(id, -32600, "Already initialized.")]);
        }
        let mapped = match wire::initialize_request(&frame["params"]) {
            Ok(v) => v,
            Err(_) => {
                return Ok(vec![error(
                    id,
                    -32022,
                    "This Relay adapter requires ACP v2.",
                )])
            }
        };
        let out = self.forward(frame, "initialize", mapped)?;
        self.initializing = true;
        Ok(out)
    }
    fn new_session(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        let id = &frame["id"];
        let params = &frame["params"];
        if self.created
            || self.sessions.len() >= MAX_SESSIONS
            || self.pending.values().any(|p| p.method == "session/new")
        {
            return Ok(vec![error(id, -32000, "Open-session limit reached.")]);
        }
        if !params["cwd"]
            .as_str()
            .is_some_and(|cwd| std::path::Path::new(cwd).is_absolute())
        {
            return Ok(vec![error(
                id,
                -32602,
                "An absolute working directory is required.",
            )]);
        }
        self.forward(frame, "session/new", params.clone())
    }
    fn list_sessions(&self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        let params = &frame["params"];
        if !params["cursor"].is_null() {
            return Ok(vec![error(
                &frame["id"],
                -32602,
                "No continuation cursor was issued.",
            )]);
        }
        let rows: Vec<_> = self.sessions.iter().filter(|(_,s)| s.closing.is_none() && (params["cwd"].is_null() || s.params["cwd"] == params["cwd"]))
            .map(|(sid,s)| json!({"sessionId":sid,"cwd":s.params["cwd"],"additionalDirectories":array(&s.params["additionalDirectories"])})).collect();
        Ok(vec![response(&frame["id"], json!({"sessions":rows}))])
    }
    fn owned_request(&mut self, frame: &Value, method: &str) -> Result<Vec<Effect>, Invalid> {
        let id = &frame["id"];
        let params = &frame["params"];
        let Some(sid) = params["sessionId"].as_str() else {
            return Ok(vec![error(id, -32602, "A session ID is required.")]);
        };
        if matches!(
            method,
            "session/prompt" | "session/set_config_option" | "session/resume"
        ) && self
            .pending
            .values()
            .any(|p| p.params["sessionId"].as_str() == Some(sid))
        {
            return Ok(vec![error(
                id,
                -32602,
                "Wait for this session's configuration request to finish.",
            )]);
        }
        let Some(live) = self.sessions.get_mut(sid) else {
            return Ok(vec![if method == "session/close" {
                response(id, json!({}))
            } else {
                error(id, -32002, "This invocation does not own that session.")
            }]);
        };
        if live.closing.is_some() {
            return Ok(vec![error(id, -32002, "Session is closing.")]);
        }
        match method {
            "session/prompt" => live.actor.prompt(frame),
            "session/resume" => resume(live, frame, sid),
            "session/close" => {
                live.closing = Some(id.clone());
                if live.actor.foreground() == Foreground::Idle {
                    return Ok(vec![Effect::TerminateChild]);
                }
                Ok(live.actor.cancel())
            }
            "session/set_config_option" => self.configure(frame, sid),
            _ => Ok(vec![error(id, -32601, "Unsupported method.")]),
        }
    }
    fn configure(&mut self, frame: &Value, sid: &str) -> Result<Vec<Effect>, Invalid> {
        let live = self.sessions.get(sid).ok_or(Invalid::Session)?;
        let id = &frame["id"];
        let params = &frame["params"];
        if live.actor.foreground() != Foreground::Idle {
            return Ok(vec![error(
                id,
                -32602,
                "Wait for the current turn before changing configuration.",
            )]);
        }
        if params["type"] != "id" || !params["value"].is_string() {
            return Ok(vec![error(id, -32602, "Unsupported configuration value.")]);
        }
        let option = live
            .options
            .as_array()
            .and_then(|os| os.iter().find(|o| o["configId"] == params["configId"]));
        if !option.is_some_and(|o| {
            o["options"]
                .as_array()
                .is_some_and(|os| config_choice(os, &params["value"]))
        }) {
            return Ok(vec![error(id, -32602, "Unknown configuration choice.")]);
        }
        if params["configId"] == "mode" {
            self.forward(
                frame,
                "session/set_mode",
                json!({"sessionId":sid,"modeId":params["value"]}),
            )
        } else {
            let mut mapped = params.clone();
            mapped.as_object_mut().ok_or(Invalid::Frame)?.remove("type");
            self.forward(frame, "session/set_config_option", mapped)
        }
    }
}
fn resume(live: &Live, frame: &Value, sid: &str) -> Result<Vec<Effect>, Invalid> {
    let id = &frame["id"];
    let params = &frame["params"];
    if !same_setup(&live.params, params) {
        return Ok(vec![error(
            id,
            -32602,
            "Resume requires the same directory and MCP configuration.",
        )]);
    }
    let mut out = vec![];
    if !params["replayFrom"].is_null() {
        if params["replayFrom"] != json!({"type":"start"}) {
            return Ok(vec![error(id, -32602, "Unsupported replay cursor.")]);
        }
        out = match live.actor.replay() {
            Ok(out) => out,
            Err(_) => {
                return Ok(vec![error(
                    id,
                    -32002,
                    "Conversation replay is no longer retained.",
                )])
            }
        };
        out.push(Effect::Client(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":"replay_complete"}}})));
    }
    let state = match live.actor.foreground() {
        Foreground::Idle => "idle",
        Foreground::RequiresAction => "requires_action",
        _ => "running",
    };
    out.push(Effect::Client(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":"state_update","state":state}}})));
    out.push(response(
        id,
        json!({"configOptions":live.options,"availableCommands":live.commands}),
    ));
    Ok(out)
}

fn config_choice(options: &[Value], value: &Value) -> bool {
    options.iter().any(|option| {
        option.get("value").is_some_and(|v| v == value)
            || option["options"]
                .as_array()
                .is_some_and(|group| config_choice(group, value))
    })
}
