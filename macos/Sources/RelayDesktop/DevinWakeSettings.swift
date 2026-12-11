import SwiftUI
import Observation
import RelayDesktopCore

/// Each response belongs to one connection, account, workspace and provider
/// state. A refresh during a toggle is retained and run after that write.
@MainActor
@Observable
final class DevinWakeSettingsModel {
    private(set) var status: DevinWakeState?
    private(set) var busy = false
    private(set) var error: String?
    private var identity: [String]?
    private var revision: UInt64 = 0
    private var operation: UUID?
    private var refreshPending = false
    private let read: () async throws -> DevinWakeState
    private let write: (Bool) async throws -> DevinWakeState

    init(client: CoreClient) {
        read = { try await client.devinWakeStatus() }
        write = { try await client.devinWakeSet(DevinWakeParams(enabled: $0)) }
    }

    init(read: @escaping () async throws -> DevinWakeState,
         write: @escaping (Bool) async throws -> DevinWakeState) {
        self.read = read
        self.write = write
    }

    func refresh(identity next: [String]) async {
        revision &+= 1
        let current = revision
        if identity != next {
            identity = next
            operation = nil
            busy = false
            refreshPending = false
            status = nil
            error = nil
        } else if busy {
            refreshPending = true
            return
        }
        do {
            let loaded = try await read()
            guard current == revision, !Task.isCancelled else { return }
            status = loaded
            error = nil
        } catch {
            guard current == revision, !Task.isCancelled else { return }
            self.error = error.localizedDescription
        }
    }

    func change(_ enabled: Bool) async {
        guard !busy, let identity else { return }
        busy = true
        revision &+= 1
        let current = revision
        let token = UUID()
        operation = token
        do {
            let loaded = try await write(enabled)
            if operation == token, current == revision, !Task.isCancelled {
                status = loaded
                error = nil
            }
        } catch {
            if operation == token, current == revision, !Task.isCancelled {
                self.error = error.localizedDescription
            }
        }
        guard operation == token else { return }
        busy = false
        operation = nil
        if refreshPending {
            refreshPending = false
            await refresh(identity: identity)
        }
    }
}

/// A connection defaults to on; Core retains an explicit Off through repair.
struct DevinWakeSettings: View {
    let identity: [String]
    @State private var model: DevinWakeSettingsModel

    init(client: CoreClient, identity: [String]) {
        self.identity = identity
        _model = State(initialValue: DevinWakeSettingsModel(client: client))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Toggle("Automatic wake-up", isOn: Binding(
                get: { model.status?.enabled == true },
                set: { enabled in Task { await model.change(enabled) } }
            ))
            .disabled(model.busy || model.status == nil ||
                      (model.status?.enabled != true &&
                       (model.status?.available != true || model.status?.connected != true)))
            Text(model.status?.detail ?? "Checking Devin automatic wake-up…")
                .zoomFont(.footnote).foregroundStyle(.secondary)
            if let error = model.error {
                Text(error).zoomFont(.footnote).foregroundStyle(.red)
            }
        }
        .task(id: identity) { await model.refresh(identity: identity) }
    }
}
