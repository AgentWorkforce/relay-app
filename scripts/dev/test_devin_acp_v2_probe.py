import unittest

from test_devin_acp_wake_probe import module
from devin_acp_v2_probe import V2Probe


class V2WakeTest(unittest.TestCase):
    def setUp(self):
        self.child, self.client, self.events, self.timers = [], [], [], []
        self.probe = V2Probe(module.Probe, self.child.append, self.client.append,
            lambda kind, **fields: self.events.append((kind, fields)),
            lambda delay, callback: self.timers.append(callback), 30, True)
        ident = self.request("initialize", {"protocolVersion": 2, "info": {"name": "test", "version": "0"}, "capabilities": {}})
        self.probe.agent({"jsonrpc": "2.0", "id": ident, "result": {"protocolVersion": 1, "agentCapabilities": {}, "agentInfo": {"name": "devin", "version": "0"}}})
        self.assertEqual(self.client[-1]["result"]["protocolVersion"], 2)
        ident = self.request("session/new")
        self.probe.agent({"jsonrpc": "2.0", "id": ident, "result": {"sessionId": "ours"}})

    def request(self, method, params=None, ident=1):
        self.probe.client({"jsonrpc": "2.0", "id": ident, "method": method, "params": params or {}})
        return self.child[-1]["id"]

    def updates(self):
        return [frame["params"]["update"] for frame in self.client if frame.get("method") == "session/update"]

    def test_real_v1_completion_becomes_v2_receipt_and_idle(self):
        ident = self.request("session/prompt", {"sessionId": "ours", "prompt": [{"type": "text", "text": "hello"}]}, 7)
        self.assertEqual(self.updates()[-1]["state"], "running")
        self.assertFalse(any(f.get("id") == 7 for f in self.client), "writing request is not an insertion receipt")
        self.probe.agent({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "ours", "update": {
            "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "reply"}}}})
        echo = next(u for u in self.updates() if u["sessionUpdate"] == "user_message")
        self.probe.agent({"jsonrpc": "2.0", "id": ident, "result": {"stopReason": "end_turn"}})
        response = next(f for f in self.client if f.get("id") == 7)
        self.assertEqual(response["result"], {"messageId": echo["messageId"]})
        self.assertEqual(self.updates()[-1], {"sessionUpdate": "state_update", "state": "idle", "stopReason": "end_turn"})

    def test_unsolicited_turn_has_running_and_confirmed_cancelled_idle(self):
        self.probe.core.arm("ours")
        self.timers.pop(0)()
        active = self.child[-1]["id"]
        self.assertEqual(self.updates()[-1]["state"], "running")
        cancel = {"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": "ours"}}
        self.probe.client(cancel)
        self.assertEqual(self.child[-1], cancel)
        self.assertNotEqual(self.updates()[-1].get("stopReason"), "cancelled")
        self.probe.agent({"jsonrpc": "2.0", "id": active, "result": {"stopReason": "cancelled"}})
        self.assertEqual(self.updates()[-1]["stopReason"], "cancelled")

    def test_permission_options_are_preserved_and_require_action(self):
        self.request("session/prompt", {"sessionId": "ours", "prompt": []})
        options = [{"optionId": "deny", "name": "Deny", "kind": "reject_once"}]
        self.probe.agent({"jsonrpc": "2.0", "id": 10, "method": "session/request_permission", "params": {
            "sessionId": "ours", "toolCall": {"toolCallId": "t", "title": "Review command"}, "options": options}})
        permission = self.client[-1]
        self.assertEqual(permission["params"]["options"], options)
        self.assertEqual(permission["params"]["subject"]["toolCall"]["toolCallId"], "t")
        self.assertEqual(self.updates()[-1]["state"], "requires_action")
        self.probe.client({"jsonrpc": "2.0", "id": permission["id"], "result": {"outcome": {"outcome": "cancelled"}}})
        self.assertEqual(self.child[-1]["result"]["outcome"], {"outcome": "cancelled"})
        self.assertEqual(self.updates()[-1]["state"], "running")

    def test_pre_initialize_notifications_are_buffered(self):
        child, client = [], []
        probe = V2Probe(module.Probe, child.append, client.append, lambda *a, **kw: None, lambda *a: None, 30, False)
        probe.client({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 2}})
        ident = child[-1]["id"]
        probe.agent({"jsonrpc": "2.0", "method": "_provider_notice", "params": {}})
        self.assertEqual(client, [])
        probe.agent({"jsonrpc": "2.0", "id": ident, "result": {"agentInfo": {"name": "devin", "version": "0"}}})
        self.assertEqual(client[0]["id"], 1)
        self.assertEqual(client[1]["method"], "_provider_notice")


if __name__ == "__main__":
    unittest.main()
