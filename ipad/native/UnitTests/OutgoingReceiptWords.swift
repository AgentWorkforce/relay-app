@testable import AgentRelayiPad

/// A receipt's state without its times, for tests about which state it is.
extension OutgoingReceipt {
    func word(sendState: String) -> String {
        switch settlement {
        case .accepted: explicitConsume == nil ? "Delivered" : "Read"
        case .failed: "Could not deliver"
        case .unknown, .pending: sendState
        }
    }
}

@MainActor
extension RelayClient {
    func deliveryWord(to agent: RelayAgent) -> String {
        outgoingReceipt(for: agent).word(sendState: sentStateLabel(to: agent))
    }
}
