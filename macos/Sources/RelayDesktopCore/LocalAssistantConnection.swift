import Foundation

extension CoreClient {
    /// One local turn owns a fresh connection until its final answer. The core
    /// binds streaming reads to that connection; it is never pooled or retried.
    /// Closing it on cancellation also terminates the core's provider process.
    public func localAssistantAnswer(
        _ params: SkipAskParams,
        onText: @escaping @Sendable (String) async -> Void = { _ in }
    ) async throws -> SkipAnswer {
        let (id, connection) = try openOwnedConnection()
        defer { closeOwnedConnection(id) }
        return try await withTaskCancellationHandler {
            try Task.checkCancellation()
            let hello: HelloResult = try await localRequest(connection, CoreMethod.hello,
                HelloParams(bridgeVersion: CoreBridgeVersion.current))
            guard hello.bridgeVersion == CoreBridgeVersion.current else {
                throw CoreError(kind: "bridge_version_mismatch", message: "Agent Relay's background service is a different version.")
            }
            let state: SkipPanelState = try await localRequest(connection, CoreMethod.skipPanelState, NoParams())
            guard state.enabled, state.localAssistantAvailable else {
                throw CoreError(kind: "refused", message: "No signed-in local Claude or Codex provider is available.")
            }
            if !hello.methods.contains(CoreMethod.skipPanelAskStream) {
                return try await localRequest(connection, CoreMethod.skipPanelAsk, params)
            }
            let started: SkipAskStream = try await localRequest(connection, CoreMethod.skipPanelAskStream, params)
            var seen = 0
            var text = ""
            while true {
                try Task.checkCancellation()
                let progress: SkipAskProgress = try await localRequest(connection, CoreMethod.skipPanelAskRead,
                    SkipAskReadParams(id: started.id, seen: seen))
                try Task.checkCancellation()
                if let answer = progress.answer { return answer }
                seen = max(seen, progress.seq)
                if text != progress.text {
                    text = progress.text
                    await onText(text)
                }
            }
        } onCancel: {
            connection.close(error: CancellationError())
        }
    }

    private func localRequest<P: Encodable, R: Decodable>(
        _ connection: CoreConnection, _ method: String, _ params: P
    ) async throws -> R {
        let timeout = [CoreMethod.skipPanelAskRead, CoreMethod.skipPanelState].contains(method)
            ? min(deadline(method), 30) : deadline(method)
        let data = try await connection.request(method, params: try Self.object(params), timeout: timeout)
        do { return try Self.decoder.decode(R.self, from: data) }
        catch { throw CoreError(kind: "malformed_result", message: "Agent Relay could not read the answer to \(method).") }
    }
}
