import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("wake_probe", Path(__file__).with_name("devin-acp-wake-probe.py"))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class WakeProbeTest(unittest.TestCase):
    def setUp(self):
        self.child, self.client, self.events, self.timers = [], [], [], []
        self.probe = module.Probe(self.child.append, self.client.append,
            lambda kind, **fields: self.events.append((kind, fields)),
            lambda delay, callback: self.timers.append(callback))

    def request(self, method, params=None, ident=1):
        self.probe.client({"jsonrpc": "2.0", "id": ident, "method": method, "params": params or {}})
        return self.child[-1]["id"]

    def result(self, ident, result):
        self.probe.agent({"jsonrpc": "2.0", "id": ident, "result": result})

    def new_session(self):
        ident = self.request("session/new")
        self.result(ident, {"sessionId": "test-native"})

    def idle(self):
        self.new_session()
        ident = self.request("session/prompt", {"sessionId": "test-native", "prompt": []})
        self.result(ident, {"stopReason": "end_turn"})

    def test_two_successive_idle_wakes_stop_at_two(self):
        self.idle()
        for ordinal in (1, 2):
            self.timers.pop(0)()
            prompt = self.child[-1]
            self.assertEqual(prompt["method"], "session/prompt")
            self.assertEqual(prompt["params"]["sessionId"], "test-native")
            self.assertIn("Do not use tools", prompt["params"]["prompt"][0]["text"])
            count = len(self.client)
            self.result(prompt["id"], {"stopReason": "end_turn"})
            self.assertEqual(len(self.client), count, "owned responses must not reach client as orphan RPCs")
        self.assertEqual(self.timers, [])

    def test_human_prompt_invalidates_scheduled_wake(self):
        self.idle()
        self.request("session/prompt", {"sessionId": "test-native", "prompt": []})
        count = len(self.child)
        self.timers.pop(0)()
        self.assertEqual(len(self.child), count)

    def test_cancel_forwards_and_stops_future_wakes(self):
        self.idle()
        self.timers.pop(0)()
        active = self.child[-1]["id"]
        cancel = {"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": "test-native"}}
        self.probe.client(cancel)
        self.assertEqual(self.child[-1], cancel)
        self.result(active, {"stopReason": "cancelled"})
        self.assertEqual(self.timers, [])

    def test_permission_request_and_decision_are_preserved_with_colliding_ids(self):
        client_id = self.request("initialize", ident=1)
        request = {"jsonrpc": "2.0", "id": 1, "method": "session/request_permission",
                   "params": {"sessionId": "test-native", "options": [{"optionId": "deny", "kind": "reject_once"}]}}
        self.probe.agent(request)
        outbound = self.client[-1]
        self.assertNotEqual(client_id, outbound["id"])
        self.assertEqual(outbound["params"], request["params"])
        self.probe.client({"jsonrpc": "2.0", "id": outbound["id"], "result": {"outcome": {"outcome": "cancelled"}}})
        self.assertEqual(self.child[-1]["id"], 1)
        self.assertEqual(self.child[-1]["result"], {"outcome": {"outcome": "cancelled"}})
        self.result(client_id, {"protocolVersion": 1})
        self.assertEqual(self.client[-1]["id"], 1)

    def test_loaded_existing_session_does_not_arm(self):
        self.probe.client({"jsonrpc": "2.0", "id": 1, "method": "session/load", "params": {"sessionId": "existing"}})
        self.assertEqual(self.child, [])
        self.assertIn("error", self.client[-1])
        self.assertEqual(self.timers, [])

    def test_real_session_update_is_forwarded_without_logging_content(self):
        notification = {"jsonrpc": "2.0", "method": "session/update", "params": {
            "sessionId": "test-native", "update": {"sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "private content"}}}}
        self.probe.agent(notification)
        self.assertEqual(self.client[-1], notification)
        self.assertNotIn("private content", repr(self.events))

    def test_initialize_disables_existing_session_load_and_list_hides_old_sessions(self):
        ident = self.request("initialize")
        self.result(ident, {"agentCapabilities": {"loadSession": True}})
        self.assertFalse(self.client[-1]["result"]["agentCapabilities"]["loadSession"])
        ident = self.request("session/list")
        self.result(ident, {"sessions": [{"sessionId": "not-ours"}]})
        self.assertEqual(self.client[-1]["result"]["sessions"], [])

    def test_human_turn_during_probe_gets_visible_error_and_not_forwarded(self):
        self.idle()
        self.timers.pop(0)()
        count = len(self.child)
        self.probe.client({"jsonrpc": "2.0", "id": 42, "method": "session/prompt", "params": {"sessionId": "test-native", "prompt": []}})
        self.assertEqual(len(self.child), count)
        self.assertEqual(self.client[-1]["id"], 42)
        self.assertIn("error", self.client[-1])

    def test_unmatched_response_fails_closed(self):
        with self.assertRaises(ValueError):
            self.result("not-ours", {})

    def test_invalid_envelope_and_oversize_frame_are_refused(self):
        for frame in (b"[]", b'{"jsonrpc":"2.0","params":[]}', b" " * (module.MAX_FRAME + 1)):
            with self.assertRaises(ValueError):
                module.decode(frame)


if __name__ == "__main__":
    unittest.main()
