import AppKit
import Observation
import RelayDesktopCore
import SwiftUI

/// Pairing is separate from the tools installer and session sharing.
@MainActor
@Observable
final class T3PairingModel {
    enum State: String {
        case off, connected, reconnect

        var label: String {
            switch self {
            case .off: "Off"
            case .connected: "Connected"
            case .reconnect: "Reconnect"
            }
        }
    }

    private let client: CoreClient
    private var generation = UUID()
    private var revision = 0
    private var lastCheck: ContinuousClock.Instant?
    private(set) var status: T3PairingStatus?
    private(set) var busy = false
    private(set) var authorizing = false
    private(set) var error: String?
    private(set) var warning: String?
    private var pairing: Task<Void, Never>?

    init(client: CoreClient) { self.client = client }

    var state: State { status.flatMap { State(rawValue: $0.state) } ?? .off }
    var provider: ToolIntegration {
        ToolIntegration(canInstall: false, canRepair: false, canUninstall: false, detail: "",
            detected: false, id: "t3", name: "T3 Code", selected: false,
            state: state.rawValue, statusLabel: state.label, supported: true)
    }

    func reset() {
        generation = UUID()
        pairing?.cancel()
        pairing = nil
        status = nil
        error = nil
        warning = nil
        lastCheck = nil
        busy = false
        authorizing = false
    }

    func load() async {
        let now = ContinuousClock.now
        guard !busy, lastCheck.map({ $0.duration(to: now) >= .seconds(15) }) ?? true else { return }
        lastCheck = now
        let current = generation
        let asked = revision
        do {
            let result = try await client.t3Status()
            if generation == current && revision == asked && !Task.isCancelled {
                if status != result { status = result }
                if error == "Couldn’t check the T3 Code connection." { error = nil }
            }
        } catch {
            if generation == current && revision == asked && !Task.isCancelled {
                self.error = "Couldn’t check the T3 Code connection."
            }
        }
    }

    static func browserURL(_ raw: String) -> URL? {
        guard let components = URLComponents(string: raw),
              components.scheme == "http", let host = components.host?.lowercased(),
              ["127.0.0.1", "::1", "[::1]"].contains(host),
              components.path == "/oauth/mcp/authorize", components.user == nil,
              components.password == nil, components.fragment == nil else { return nil }
        return components.url
    }

    func connect(
        _ server: String,
        open: @escaping @MainActor (URL) -> Bool = { NSWorkspace.shared.open($0) },
        refresh: @escaping @MainActor () async -> Void
    ) {
        guard !busy else { return }
        revision += 1
        busy = true
        error = nil
        warning = nil
        let current = generation
        pairing = Task {
            defer {
                if generation == current {
                    busy = false
                    authorizing = false
                    pairing = nil
                }
            }
            do {
                let result = try await client.t3Connect(T3ConnectParams(serverUrl: server))
                guard generation == current && !Task.isCancelled else { return }
                guard let url = Self.browserURL(result.authorizationUrl), open(url) else {
                    let cancelled = try? await client.t3Cancel()
                    if generation == current {
                        status = cancelled
                        error = "Couldn’t open T3 Code authorization in the browser."
                    }
                    return
                }
                authorizing = true
                while !Task.isCancelled {
                    try await Task.sleep(for: .seconds(1))
                    let result = try await client.t3Complete()
                    guard generation == current && !Task.isCancelled else { return }
                    if !result.pending {
                        status = result
                        await refresh()
                        return
                    }
                }
            } catch {
                guard generation == current && !Task.isCancelled else { return }
                self.error = error.localizedDescription
            }
        }
    }

    func cancel(refresh: @escaping @MainActor () async -> Void) async {
        guard authorizing else { return }
        generation = UUID()
        pairing?.cancel()
        pairing = nil
        authorizing = false
        let current = generation
        do {
            let result = try await client.t3Cancel()
            if generation == current {
                status = result
                await refresh()
            }
        } catch {
            if generation == current { self.error = error.localizedDescription }
        }
        if generation == current { busy = false }
    }

    func change(
        fullAccess: Bool? = nil,
        refresh: @escaping @MainActor () async -> Void = {}
    ) async {
        guard !busy, let signIn = status?.signIn else { return }
        revision += 1
        let current = generation
        busy = true
        error = nil
        warning = nil
        defer { if generation == current { busy = false } }
        do {
            let result: T3PairingStatus
            if let fullAccess {
                result = try await client.t3FullAccess(T3FullAccessParams(enabled: fullAccess, signIn: signIn))
            } else {
                result = try await client.t3Disconnect(T3DisconnectParams(signIn: signIn))
            }
            guard generation == current else { return }
            status = result
            warning = result.warning
            await refresh()
        } catch {
            if generation == current { self.error = error.localizedDescription }
        }
    }
}

struct T3PairingSettings: View {
    var pairing: T3PairingModel
    @Environment(AppModel.self) private var model
    @State private var server = "http://127.0.0.1:3773"

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                AgentIconView(source: "t3", size: 28).accessibilityHidden(true)
                Text("T3 Code").zoomFont(.title2).accessibilityAddTraits(.isHeader)
                Text(pairing.state.label).zoomFont(.footnote).foregroundStyle(CloudTheme.secondary)
            }
            Text("Pair the T3 Code server on this computer. Your session sharing settings control which threads join Relay.")
                .zoomFont(.footnote).foregroundStyle(CloudTheme.secondary).fixedSize(horizontal: false, vertical: true)
            if pairing.state != .connected {
                TextField("Local T3 server URL", text: $server, prompt: Text("http://127.0.0.1:3773"))
                    .disabled(pairing.busy)
                    .accessibilityIdentifier("t3-server-url")
            }
            if pairing.authorizing {
                Text("Approve access in your browser. If T3 Code asks for a pairing code, enter it there.")
                    .zoomFont(.footnote).foregroundStyle(CloudTheme.secondary).fixedSize(horizontal: false, vertical: true)
            } else if let url = pairing.status?.serverUrl, pairing.state == .connected {
                Text(url).zoomFont(.footnote).foregroundStyle(CloudTheme.secondary)
            }
            HStack {
                if pairing.authorizing {
                    Button("Cancel") { Task { await pairing.cancel(refresh: refresh) } }
                } else {
                    if pairing.state == .off {
                        Button("Connect", action: connect)
                        .buttonStyle(AgentRelayPrimaryButtonStyle())
                        .disabled(pairing.busy || server.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    } else {
                        Button("Reconnect", action: connect)
                            .disabled(pairing.busy || server.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        Button("Disconnect") { Task { await pairing.change(refresh: refresh) } }
                            .disabled(pairing.busy)
                    }
                }
                if pairing.busy { ProgressView().controlSize(.small) }
            }
            if pairing.state == .connected {
                SettingsSection(title: "Spawned agents") {
                    SettingsToggleRow(
                        title: "Full access",
                        detail: "Allow threads launched by Relay to run in T3 Code’s Full access mode.",
                        systemImage: "lock.open",
                        isOn: Binding(
                            get: { pairing.status?.fullAccess == true },
                            set: { enabled in Task { await pairing.change(fullAccess: enabled) } }
                        )
                    ).disabled(pairing.busy)
                }
            }
            if let error = pairing.error ?? pairing.warning {
                Label(error, systemImage: "exclamationmark.circle")
                    .zoomFont(.footnote).foregroundStyle(CloudTheme.warning)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .task { await pairing.load() }
        .onChange(of: pairing.status?.serverUrl, initial: true) {
            if let url = pairing.status?.serverUrl { server = url }
        }
    }

    @MainActor private func connect() {
        pairing.connect(server.trimmingCharacters(in: .whitespacesAndNewlines), refresh: refresh)
    }

    @MainActor private func refresh() async { await model.relay.refreshAll() }
}
