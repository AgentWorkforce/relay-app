import Foundation

extension SkipPanelState {
    /// Older and hosted cores never expose the local assistant.
    public var localAssistantAvailable: Bool {
        available && backend == "local_provider" && ["claude", "codex"].contains(provider ?? "")
    }
}
