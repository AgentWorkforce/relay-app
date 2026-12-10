"""Development adapter for testing the public ACP v2 foreground lifecycle.

This is not the product transport. Sessions and replay are invocation-local;
there is no authenticated Relay endpoint, durable delivery or existing-session
migration. Unsupported client-side filesystem APIs are never advertised.
"""

import json


def config_options(options):
    result = []
    for option in options or []:
        item = dict(option)
        if "id" in item:
            item["configId"] = item.pop("id")
        if "options" in item:
            item["options"] = [
                {**{k: v for k, v in group.items() if k != "group"}, "groupId": group["group"]}
                if "group" in group else group for group in item["options"]]
        result.append(item)
    return result


def commands(items):
    result = []
    for command in items or []:
        item = {**command, "type": "command"}
        if isinstance(item.get("input"), dict) and "type" not in item["input"]:
            item["input"] = {**item["input"], "type": "unstructured"}
        result.append(item)
    return result


class V2Probe:
    def __init__(self, probe_type, to_child, to_client, event, later, idle_seconds, lifecycle):
        self.send_child, self.send_client, self.event = to_child, to_client, event
        self.core = probe_type(self.to_child, self.to_client, event, later, idle_seconds, lifecycle)
        self.sessions = self.core.sessions
        self.client_requests = {}
        self.turns, self.history, self.setup, self.decisions = {}, {}, {}, {}
        self.live_options, self.modes = {}, {}
        self.version = 1
        self.initialized = False
        self.before_initialize = []

    def client(self, frame):
        frame = dict(frame)
        method = frame.get("method")
        params = dict(frame.get("params") or {})
        sid = params.get("sessionId")
        if method == "initialize":
            offered = params.get("protocolVersion", 1)
            self.version = 2 if offered >= 2 else 1
            self.event("frontend_protocol_selected", protocol_version=self.version)
            if self.version == 2:
                frame["params"] = {"protocolVersion": 1, "clientInfo": params.get("info", {}),
                    "clientCapabilities": {"elicitation": params.get("capabilities", {}).get("elicitation", {}),
                                           "fs": {"readTextFile": False, "writeTextFile": False}}}
        if self.version == 1:
            return self.core.client(frame)
        if method and "id" in frame:
            self.client_requests[frame["id"]] = method
        if method == "session/resume":
            if sid not in self.sessions or self.history.get(sid) is None:
                return self.send_client({"jsonrpc": "2.0", "id": frame["id"], "error": {
                    "code": -32002, "message": "Only this invocation's retained test sessions can be resumed."}})
            if params.get("replayFrom"):
                for notification in self.history[sid]:
                    self.send_client(notification)
                self.emit(sid, {"sessionUpdate": "replay_complete"}, retain=False)
            self.state(sid, "running" if self.turns.get(sid, {}).get("active") else "idle")
            return self.send_client({"jsonrpc": "2.0", "id": frame["id"], "result": self.setup.get(sid, {})})
        if method == "session/set_config_option":
            params.pop("type", None)
            if params.get("configId") == "mode" and sid in self.modes:
                frame["method"] = "session/set_mode"
                params = {"sessionId": sid, "modeId": params["value"]}
            frame["params"] = params
        if not method and frame.get("id") in self.decisions:
            decision_sid = self.decisions.pop(frame["id"])
            self.core.client(frame)
            if decision_sid not in self.decisions.values():
                self.state(decision_sid, "running")
            return
        self.core.client(frame)

    def to_child(self, frame):
        if self.version == 2 and frame.get("method") == "session/prompt":
            params = frame["params"]
            sid = params["sessionId"]
            if sid not in self.sessions:
                raise ValueError("prompt is not bound to a new test session")
            pending_echo = self.turns.get(sid, {}).get("pending_echo")
            self.turns[sid] = {"active": True, "message_id": self.core.new_id("message"),
                "prompt": pending_echo or params["prompt"], "echoed": False, "chunks": {},
                "original_id": self.core.client_requests.get(frame["id"], (None,))[0]}
            self.state(sid, "running")
        self.send_child(frame)

    def agent(self, frame):
        if self.version == 1:
            return self.core.agent(frame)
        ident = frame.get("id")
        relay_sid = next((sid for sid, s in self.sessions.items() if s["relay"] == ident), None) if "method" not in frame else None
        request = self.core.client_requests.get(ident) if "method" not in frame else None
        method = request[1] if request else None
        sid = request[2] if request else relay_sid
        if method == "session/new" and "result" in frame:
            native = frame["result"]["sessionId"]
            self.history[native] = []
        self.core.agent(frame)
        if relay_sid:
            result = frame.get("result", {})
            self.finish(relay_sid, result.get("stopReason", "error"), frame.get("error"))
        elif method == "session/prompt" and sid:
            self.finish(sid, frame.get("result", {}).get("stopReason", "error"), frame.get("error"))

    def to_client(self, frame):
        if self.version == 1:
            return self.send_client(frame)
        frame = dict(frame)
        if not self.initialized and "method" in frame:
            if len(self.before_initialize) >= 128:
                raise ValueError("too many pre-initialize notifications")
            self.before_initialize.append(frame)
            return
        if "method" not in frame:
            method = self.client_requests.pop(frame.get("id"), None)
            if "result" in frame:
                result = dict(frame["result"])
                if method == "initialize":
                    old = result.get("agentCapabilities", {})
                    prompt = {k: {} for k, enabled in old.get("promptCapabilities", {}).items()
                              if k in ("image", "audio", "embeddedContext") and enabled}
                    result = {"protocolVersion": 2, "info": result["agentInfo"],
                              "capabilities": {"session": {"prompt": prompt, "mcp": {"stdio": {}, "http": {}}}},
                              "authMethods": []}
                    self.initialized = True
                elif method == "session/prompt":
                    # A successful v1 completion proves insertion. Do not issue
                    # an acceptance receipt merely because bytes were written.
                    sid = next(sid for sid, turn in self.turns.items() if turn.get("original_id") == frame["id"])
                    self.echo(sid)
                    result = {"messageId": self.turns[sid]["message_id"]}
                elif method in ("session/new", "session/set_config_option"):
                    sid = result.get("sessionId")
                    modes = result.pop("modes", None)
                    options = config_options(result.get("configOptions"))
                    if sid and modes:
                        self.modes[sid] = modes
                        if not any(o["configId"] == "mode" for o in options):
                            options.append({"configId": "mode", "name": "Mode", "type": "select",
                                "currentValue": modes["currentModeId"], "options": [
                                    {"value": m["id"], "name": m["name"]} for m in modes["availableModes"]]})
                    result["configOptions"] = options
                    result["availableCommands"] = commands(result.get("availableCommands"))
                    if method == "session/new":
                        self.live_options[sid] = options
                        self.setup[result["sessionId"]] = {k: v for k, v in result.items() if k != "sessionId"}
                frame["result"] = result
            self.send_client(frame)
            if self.initialized and self.before_initialize:
                pending, self.before_initialize = self.before_initialize, []
                for notification in pending:
                    self.to_client(notification)
            return
        method = frame["method"]
        params = dict(frame.get("params") or {})
        sid = params.get("sessionId")
        if method in ("fs/read_text_file", "fs/write_text_file"):
            return self.core.client({"jsonrpc": "2.0", "id": frame["id"], "error": {
                "code": -32601, "message": "Client filesystem methods were not negotiated."}})
        if method in ("session/request_permission", "elicitation/create") and sid:
            self.decisions[frame["id"]] = sid
            self.state(sid, "requires_action")
            if method == "session/request_permission":
                tool = params.pop("toolCall")
                params["title"] = tool.get("title") or "Devin requests permission"
                params["subject"] = {"type": "tool_call", "toolCall": tool}
                frame["params"] = params
        if method == "session/update":
            update = dict(params["update"])
            kind = update["sessionUpdate"]
            if kind == "user_message_chunk":
                # The development fixture prepares a sender-labelled echo. It
                # becomes visible only after the owned child produces output.
                self.turns.setdefault(sid, {})["pending_echo"] = [update["content"]]
                return
            if kind in ("agent_message_chunk", "agent_thought_chunk"):
                self.echo(sid)
                turn = self.turns.setdefault(sid, {"chunks": {}})
                update["messageId"] = turn["chunks"].setdefault(kind, self.core.new_id("chunk"))
            elif kind == "tool_call":
                update["sessionUpdate"] = "tool_call_update"
            elif kind == "plan":
                update = {"sessionUpdate": "plan_update", "plan": {
                    "type": "items", "planId": "devin-plan", "entries": update["entries"]}}
            elif kind == "config_option_update":
                update["configOptions"] = config_options(update.get("configOptions"))
                self.live_options[sid] = update["configOptions"]
            elif kind == "available_commands_update":
                update["availableCommands"] = commands(update.get("availableCommands"))
            elif kind == "current_mode_update":
                # Initial mode notifications can precede session/new. Keep
                # them until its full available-mode/config snapshot arrives.
                options = self.live_options.get(sid, [])
                mode = next((o for o in options if o["configId"] == "mode"), None)
                if mode is None:
                    return
                mode["currentValue"] = update["currentModeId"]
                update = {"sessionUpdate": "config_option_update", "configOptions": options}
            return self.emit(sid, update)
        self.send_client(frame)

    def echo(self, sid):
        turn = self.turns.get(sid)
        if turn and turn.get("active") and not turn.get("echoed"):
            self.emit(sid, {"sessionUpdate": "user_message", "messageId": turn["message_id"], "content": turn["prompt"]})
            turn["echoed"] = True

    def finish(self, sid, reason, error=None):
        if sid in self.turns:
            self.turns[sid]["active"] = False
        update = {"sessionUpdate": "state_update", "state": "idle", "stopReason": reason}
        if error:
            update["error"] = error
        self.emit(sid, update, retain=False)

    def state(self, sid, state):
        self.emit(sid, {"sessionUpdate": "state_update", "state": state}, retain=False)

    def emit(self, sid, update, retain=True):
        frame = {"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": update}}
        history = self.history.get(sid)
        if retain and history is not None:
            # Invocation-local replay only. Refuse replay once the bounded
            # history cannot faithfully represent it; never truncate silently.
            if sum(len(json.dumps(f)) for f in history) + len(json.dumps(frame)) > 512 * 1024:
                self.history[sid] = None
            else:
                history.append(frame)
        self.event("frontend_update", session_id=sid, update_kind=update["sessionUpdate"], state=update.get("state"))
        self.send_client(frame)
