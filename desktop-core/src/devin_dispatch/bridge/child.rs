use super::*;
impl Bridge {
    pub fn child(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        if self.closed {
            return Err(Invalid::Closed);
        }
        if frame["jsonrpc"] != "2.0" {
            return Err(Invalid::Frame);
        }
        if frame.get("method").is_none() {
            self.child_response(frame)
        } else {
            self.child_event(frame)
        }
    }
    fn child_response(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        let Some(wire) = frame["id"]
            .as_str()
            .filter(|id| self.pending.contains_key(*id))
        else {
            return self.child_completed(frame);
        };
        if frame.get("result").is_some() == frame.get("error").is_some() {
            return Err(Invalid::Frame);
        }
        let pending = self.pending.remove(wire).ok_or(Invalid::Unmatched)?;
        self.requests
            .response(&frame["id"])
            .map_err(|_| Invalid::Unmatched)?;
        if let Some(err) = frame.get("error") {
            if pending.method == "initialize" {
                self.initializing = false;
            }
            return Ok(vec![Effect::Client(
                json!({"jsonrpc":"2.0","id":pending.original,"error":err}),
            )]);
        }
        let result = &frame["result"];
        match pending.method.as_str() {
            "initialize" => self.initialized(pending.original, result),
            "session/new" => self.created_session(pending, result),
            "session/set_mode" | "session/set_config_option" => {
                self.configured_session(pending, result)
            }
            _ => Err(Invalid::Unmatched),
        }
    }
    fn child_completed(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        // One native chat per child invocation. Uncorrelated replies cannot
        // settle its turn or close the child.
        for live in self.sessions.values_mut() {
            if let Ok(mut out) = live.actor.completed(frame) {
                if live.closing.is_some() {
                    out.push(Effect::TerminateChild);
                }
                return Ok(out);
            }
        }
        Err(Invalid::Unmatched)
    }
    fn replay_early(&mut self, mut out: Vec<Effect>) -> Result<Vec<Effect>, Invalid> {
        let early = std::mem::take(&mut self.early);
        self.early_bytes = 0;
        for event in early {
            out.extend(self.child(&event)?);
        }
        Ok(out)
    }
    fn initialized(&mut self, original: Value, result: &Value) -> Result<Vec<Effect>, Invalid> {
        let mapped = wire::initialize_response(result).map_err(|_| Invalid::Frame)?;
        self.ready = true;
        self.initializing = false;
        self.replay_early(vec![response(&original, mapped)])
    }
    fn created_session(
        &mut self,
        pending: Pending,
        result: &Value,
    ) -> Result<Vec<Effect>, Invalid> {
        let sid = result["sessionId"]
            .as_str()
            .filter(|sid| valid_session(sid))
            .ok_or(Invalid::Session)?;
        if self.sessions.contains_key(sid) {
            return Err(Invalid::Session);
        }
        let options = new_options(result)?;
        let commands = if result["availableCommands"].is_null() {
            json!([])
        } else {
            wire::commands(&result["availableCommands"]).map_err(|_| Invalid::Frame)?
        };
        let mapped = json!({"sessionId":sid,"configOptions":options,"availableCommands":commands});
        self.created = true;
        self.sessions.insert(
            sid.into(),
            Live {
                actor: Session::new(sid)?,
                params: pending.params,
                options,
                commands,
                closing: None,
            },
        );
        self.replay_early(vec![response(&pending.original, mapped)])
    }
    fn configured_session(
        &mut self,
        pending: Pending,
        result: &Value,
    ) -> Result<Vec<Effect>, Invalid> {
        let live = pending.params["sessionId"]
            .as_str()
            .and_then(|sid| self.sessions.get_mut(sid))
            .ok_or(Invalid::Session)?;
        if result["configOptions"].is_array() {
            live.options =
                wire::config_options(&result["configOptions"]).map_err(|_| Invalid::Frame)?;
        } else if pending.method == "session/set_mode" {
            live.mode(&pending.params["value"])?;
        }
        Ok(vec![response(
            &pending.original,
            json!({"configOptions":live.options}),
        )])
    }
    fn retain_early(&mut self, frame: &Value) -> Result<(), Invalid> {
        let bytes = frame.to_string().len();
        if self.early.len() >= MAX_EARLY || self.early_bytes.saturating_add(bytes) > MAX_EARLY_BYTES
        {
            return Err(Invalid::Frame);
        }
        self.early.push(frame.clone());
        self.early_bytes += bytes;
        Ok(())
    }
    fn private_event(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        if !self.ready {
            self.retain_early(frame)?;
            return Ok(vec![]);
        }
        if frame["params"]["sessionId"].is_null()
            || frame["params"]["sessionId"]
                .as_str()
                .is_some_and(|sid| self.sessions.contains_key(sid))
        {
            return Ok(vec![Effect::Client(frame.clone())]);
        }
        Ok(vec![])
    }
    fn child_event(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        let method = frame["method"].as_str().ok_or(Invalid::Frame)?;
        if method == "session/update" && frame.get("id").is_some() {
            return Err(Invalid::Frame);
        }
        if method.starts_with('_') && frame.get("id").is_none() {
            return self.private_event(frame);
        }
        if frame["params"]["sessionId"].is_null() {
            return Ok(refuse_request(
                frame,
                -32601,
                "Client method not negotiated.",
            ));
        }
        let sid = frame["params"]["sessionId"]
            .as_str()
            .ok_or(Invalid::Session)?;
        let Some(live) = self.sessions.get_mut(sid) else {
            if self.pending.values().any(|p| p.method == "session/new") {
                self.retain_early(frame)?;
            }
            return Ok(refuse_request(frame, -32002, "Unknown owned session."));
        };
        if method == "session/update" {
            live.update(frame)
        } else {
            live.actor.child_request(frame)
        }
    }
}
fn refuse_request(frame: &Value, code: i32, message: &str) -> Vec<Effect> {
    if frame.get("id").is_some() {
        vec![Effect::Child(
            json!({"jsonrpc":"2.0","id":frame["id"],"error":{"code":code,"message":message}}),
        )]
    } else {
        vec![]
    }
}
fn new_options(result: &Value) -> Result<Value, Invalid> {
    let mut options = if result["configOptions"].is_null() {
        json!([])
    } else {
        wire::config_options(&result["configOptions"]).map_err(|_| Invalid::Frame)?
    };
    if let Some(modes) = result["modes"].as_object() {
        let options = options.as_array_mut().ok_or(Invalid::Frame)?;
        if !options.iter().any(|o| o["configId"] == "mode") {
            let available = modes
                .get("availableModes")
                .and_then(Value::as_array)
                .ok_or(Invalid::Frame)?;
            let choices: Vec<_> = available
                .iter()
                .map(|m| json!({"value":m["id"],"name":m["name"]}))
                .collect();
            options.push(json!({"configId":"mode","name":"Mode","type":"select","currentValue":modes.get("currentModeId"),"options":choices}));
        }
    }
    Ok(options)
}
impl Live {
    fn mode(&mut self, value: &Value) -> Result<(), Invalid> {
        for option in self.options.as_array_mut().ok_or(Invalid::Frame)? {
            if option["configId"] == "mode" {
                option["currentValue"] = value.clone();
            }
        }
        Ok(())
    }
    fn update(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        let kind = frame["params"]["update"]["sessionUpdate"]
            .as_str()
            .ok_or(Invalid::Frame)?;
        let mut frame = frame.clone();
        if kind == "current_mode_update" {
            self.mode(&frame["params"]["update"]["currentModeId"])?;
            frame["params"]["update"] =
                json!({"sessionUpdate":"config_option_update","configOptions":self.options});
        }
        let out = self.actor.child_update(&frame)?;
        self.remember_updates(&out);
        Ok(out)
    }
    fn remember_updates(&mut self, out: &[Effect]) {
        for effect in out {
            if let Effect::Client(frame) = effect {
                let update = &frame["params"]["update"];
                match update["sessionUpdate"].as_str() {
                    Some("config_option_update") => self.options = update["configOptions"].clone(),
                    Some("available_commands_update") => {
                        self.commands = update["availableCommands"].clone()
                    }
                    _ => {}
                }
            }
        }
    }
}
