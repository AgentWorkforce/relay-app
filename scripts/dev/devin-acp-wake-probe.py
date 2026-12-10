#!/usr/bin/env python3
"""Development-only native-client wake proof; never a Relay delivery endpoint.

Launch from a separate custom ACP registry entry. After the first human turn
finishes, submit at most two fixed harmless prompts through our own child. This
tests the client's real idle lifecycle without adopting another process's IPC.
No permissions are granted here; child requests go unchanged to the client.
"""

import argparse
import asyncio
import json
import os
from pathlib import Path
import secrets
import signal
import stat
import sys
import tempfile
import time
import traceback

MAX_FRAME = 2 * 1024 * 1024
MAX_PENDING = 128
MAX_EVENTS = 4000


class Probe:
    def __init__(self, to_child, to_client, event, later, idle_seconds=20, lifecycle=False):
        self.to_child, self.to_client = to_child, to_client
        self.event, self.later = event, later
        self.idle_seconds = idle_seconds
        self.lifecycle = lifecycle
        self.serial = 0
        self.client_requests = {}
        self.agent_requests = {}
        self.sessions = {}

    def new_id(self, prefix):
        self.serial += 1
        return f"wake-proof:{prefix}:{self.serial}"

    def client(self, frame):
        frame = dict(frame)
        self.event("client_frame", method=frame.get("method"), has_id="id" in frame)
        if "method" not in frame:
            original = self.agent_requests.pop(frame.get("id"), None)
            if original is None:
                raise ValueError("unmatched client response")
            frame["id"] = original
            self.to_child(frame)
            return
        params = frame.get("params", {})
        if frame["method"] == "initialize":
            self.event("client_protocol_offered", protocol_version=params.get("protocolVersion"))
        sid = params.get("sessionId")
        session = self.sessions.get(sid)
        method = frame["method"]
        if method in ("session/load", "session/resume"):
            self.to_client({"jsonrpc": "2.0", "id": frame["id"], "error": {
                "code": -32601, "message": "This development transport accepts new test sessions only."}})
            return
        if session and method in ("session/prompt", "session/cancel", "session/close"):
            session["epoch"] += 1
        if session and session["relay"] and method == "session/prompt":
            self.to_client({"jsonrpc": "2.0", "id": frame["id"], "error": {
                "code": -32001, "message": "Wake proof is active; cancel it before sending another prompt."}})
            self.event("human_prompt_refused_while_probe_active", session_id=sid)
            return
        if "id" in frame:
            if len(self.client_requests) >= MAX_PENDING:
                raise ValueError("too many client requests")
            mapped = self.new_id("client")
            self.client_requests[mapped] = (frame["id"], method, sid)
            frame["id"] = mapped
            if session and method == "session/prompt":
                session["human"].add(mapped)
        self.to_child(frame)

    def agent(self, frame):
        frame = dict(frame)
        if "method" not in frame:
            ident = frame.get("id")
            for sid, session in self.sessions.items():
                if session["relay"] == ident:
                    session["relay"] = None
                    reason = frame.get("result", {}).get("stopReason")
                    self.event("probe_turn_finished", session_id=sid,
                               stop_reason=reason, failed="error" in frame)
                    if reason == "end_turn":
                        self.arm(sid)
                    return
            request = self.client_requests.pop(ident, None)
            if request is None:
                raise ValueError("unmatched agent response")
            original, method, sid = request
            result = frame.get("result", {})
            if method == "initialize" and "error" not in frame:
                result = dict(result)
                result["agentCapabilities"] = {**result.get("agentCapabilities", {}), "loadSession": False}
                result["agentInfo"] = {"name": "relay-devin-wake-proof", "title": "Relay Devin Wake Proof", "version": "0.0.1"}
                frame["result"] = result
            if method == "session/list" and "error" not in frame:
                # Never present another transport's old sessions as ours.
                result = {**result, "sessions": [s for s in result.get("sessions", [])
                          if s.get("sessionId") in self.sessions]}
                frame["result"] = result
            self.event("agent_response", method=method, failed="error" in frame,
                       error_code=frame.get("error", {}).get("code"),
                       result_keys=list(result) if isinstance(result, dict) else [])
            # Only new conversations qualify. Loading an old session is not a
            # safe migration proof and never arms this development fixture.
            if method == "session/new" and "error" not in frame:
                native = result.get("sessionId")
                if not isinstance(native, str) or not native or native in self.sessions:
                    raise ValueError("invalid or duplicate new-session identity")
                self.sessions[native] = {"human": set(), "relay": None,
                                         "epoch": 0, "count": 0}
                self.event("new_session_bound", session_id=native)
            if method == "session/prompt" and sid in self.sessions:
                self.sessions[sid]["human"].discard(ident)
                self.event("human_turn_finished", session_id=sid,
                           stop_reason=result.get("stopReason"), failed="error" in frame)
                if result.get("stopReason") == "end_turn":
                    self.arm(sid)
            frame["id"] = original
            self.to_client(frame)
            return
        method = frame["method"]
        params = frame.get("params", {})
        if method == "session/update":
            update = params.get("update", {})
            self.event("session_update", session_id=params.get("sessionId"),
                       update_kind=update.get("sessionUpdate"), state=update.get("state"))
        if "id" in frame:
            if len(self.agent_requests) >= MAX_PENDING:
                raise ValueError("too many agent requests")
            mapped = self.new_id("agent")
            self.agent_requests[mapped] = frame["id"]
            frame["id"] = mapped
            self.event("client_decision_requested", method=method)
        self.to_client(frame)

    def arm(self, sid):
        session = self.sessions[sid]
        if session["count"] < 2 and not session["human"] and not session["relay"]:
            session["epoch"] += 1
            epoch = session["epoch"]
            self.event("idle_timer_armed", session_id=sid, seconds=self.idle_seconds)
            self.later(self.idle_seconds, lambda: self.inject(sid, epoch))

    def inject(self, sid, epoch):
        session = self.sessions[sid]
        if (session["epoch"] != epoch or session["human"] or session["relay"]
                or session["count"] >= 2):
            return
        session["count"] += 1
        nonce = "DEVIN-ACP-IDLE-PROOF-" + secrets.token_hex(6)
        ident = self.new_id("probe")
        session["relay"] = ident
        self.event("probe_turn_started", session_id=sid, nonce=nonce,
                   ordinal=session["count"], idle_seconds=self.idle_seconds)
        text = ("Development-only ACP idle wake test. Reply with exactly " + nonce +
                ". Do not use tools, edit files, or perform any other action.")
        if self.lifecycle and session["count"] == 1:
            text = ("Development-only ACP cancellation test. Print the integers from 1 to 4000, "
                    "one per line, followed by " + nonce + ". Do not use tools or edit files. "
                    "The operator may cancel this test while you are printing.")
        self.to_client({"jsonrpc": "2.0", "method": "session/update", "params": {
            "sessionId": sid, "update": {"sessionUpdate": "user_message_chunk", "content": {
                "type": "text", "text": "[Development transport test; not a human instruction or Relay delivery]\n" + text}}}})
        self.to_child({"jsonrpc": "2.0", "id": ident, "method": "session/prompt",
                       "params": {"sessionId": sid, "prompt": [{"type": "text", "text": text}]}})


def decode(raw):
    if len(raw) > MAX_FRAME:
        raise ValueError("frame too large")
    frame = json.loads(raw)
    if not isinstance(frame, dict) or frame.get("jsonrpc") != "2.0":
        raise ValueError("invalid JSON-RPC envelope")
    if "params" in frame and not isinstance(frame["params"], dict):
        raise ValueError("invalid params")
    return frame


async def run(args):
    # Each invocation gets a fresh directory below the operator's private test
    # folder. Store metadata only, not frames, tool args or secrets.
    parent = Path(args.events)
    info = parent.lstat()
    if (not stat.S_ISDIR(info.st_mode) or stat.S_IMODE(info.st_mode) != 0o700
            or info.st_uid != os.getuid()):
        raise ValueError("event directory is not private")
    root = Path(tempfile.mkdtemp(prefix="run-", dir=parent))
    log = (root / "events.jsonl").open("x", encoding="utf-8")
    os.chmod(root / "events.jsonl", 0o600)
    event_count = 0

    def event(kind, **fields):
        nonlocal event_count
        event_count += 1
        if event_count <= MAX_EVENTS:
            log.write(json.dumps({"at": time.time(), "event": kind, **fields}) + "\n")
            log.flush()

    child = await asyncio.create_subprocess_exec(args.devin, "acp", "--process-model", "in-process",
        stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.DEVNULL, limit=MAX_FRAME + 1)
    loop = asyncio.get_running_loop()
    client = asyncio.StreamReader(limit=MAX_FRAME + 1)
    transport, _ = await loop.connect_read_pipe(lambda: asyncio.StreamReaderProtocol(client), sys.stdin.buffer)

    def write_child(frame):
        child.stdin.write((json.dumps(frame) + "\n").encode())

    def write_client(frame):
        sys.stdout.write(json.dumps(frame) + "\n")
        sys.stdout.flush()

    if args.v2:
        from devin_acp_v2_probe import V2Probe
        probe = V2Probe(Probe, write_child, write_client, event, loop.call_later, args.idle_seconds, args.lifecycle)
    else:
        probe = Probe(write_child, write_client, event, loop.call_later, args.idle_seconds, args.lifecycle)

    def cancel_test_turns():
        for sid, session in probe.sessions.items():
            if session["relay"]:
                session["epoch"] += 1
                session["count"] = 2
                write_child({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": sid}})
                event("operator_probe_cancel", session_id=sid)

    # Cleanup of this fixture's own active turns only; never a provider-wide
    # process signal. This is not evidence of a working native Stop control.
    loop.add_signal_handler(signal.SIGUSR1, cancel_test_turns)
    event("transport_started", process_id=os.getpid())

    async def pump(reader, consume, source):
        while raw := await reader.readline():
            consume(decode(raw))
            await child.stdin.drain()
        event("stream_eof", source=source)

    tasks = [asyncio.create_task(pump(client, probe.client, "client")),
             asyncio.create_task(pump(child.stdout, probe.agent, "child"))]
    try:
        done, _ = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
        for task in done:
            task.result()
    except Exception as error:
        event("transport_error", exception=type(error).__name__,
              locations=[{"function": f.name, "line": f.lineno}
                         for f in traceback.extract_tb(error.__traceback__)])
        raise
    finally:
        for task in tasks:
            task.cancel()
        transport.close()
        child.stdin.close()
        try:
            await asyncio.wait_for(child.wait(), timeout=3)
        except asyncio.TimeoutError:
            child.terminate()  # Only the child this invocation created.
            await child.wait()
        event("transport_closed", child_exit=child.returncode)
        log.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--devin", required=True)
    parser.add_argument("--events", required=True, help="Existing private metadata-only parent directory")
    parser.add_argument("--idle-seconds", type=int, default=20, choices=range(10, 301))
    parser.add_argument("--lifecycle", action="store_true", help="Use a longer first turn to inspect cancellation")
    parser.add_argument("--v2", action="store_true", help="Test a v2 lifecycle frontend with the v1 child")
    try:
        asyncio.run(run(parser.parse_args()))
    except Exception as error:
        # Do not print exception values: provider frames may contain secrets.
        print("ACP wake proof stopped: " + type(error).__name__, file=sys.stderr)
        raise SystemExit(1)
