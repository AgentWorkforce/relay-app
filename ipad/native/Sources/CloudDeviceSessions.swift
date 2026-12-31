import Foundation
import SwiftUI

/// Public session metadata only. Credentials never enter the settings view.
struct CloudDeviceSession: Decodable, Identifiable, Equatable {
    let id: String
    let client_kind: String
    let client_name: String
    let created_at: String
    let last_refreshed_at: String?
    let is_current: Bool
}
struct CloudDeviceSessions: Decodable {
    let sessions: [CloudDeviceSession]
}

struct DeviceSessionsView: View {
    @ObservedObject var client: RelayClient
    @Environment(\.dismiss) private var dismiss
    @State private var sessions: [CloudDeviceSession] = []
    @State private var loading = false
    @State private var notice: String?
    @State private var revoking: String?
    @State private var selected: CloudDeviceSession?

    var body: some View {
        List {
            if let notice { Text(notice).foregroundStyle(.secondary).accessibilityIdentifier("Devices notice") }
            if loading { ProgressView("Loading devices…") }
            if sessions.isEmpty, !loading, notice == nil { Text("No device sessions are available.") }
            ForEach(sessions) { session in
                VStack(alignment: .leading, spacing: 8) {
                    Text(session.client_name.isEmpty ? "iOS device" : session.client_name).font(.headline)
                    if session.is_current { Text("This device").font(.subheadline).foregroundStyle(.secondary) }
                    Text("Signed in: " + date(session.created_at)).font(.caption)
                    if let refreshed = session.last_refreshed_at { Text("Last refreshed: " + date(refreshed)).font(.caption) }
                    Button(session.is_current ? "Revoke and sign out" : "Revoke session", role: .destructive) { selected = session }
                        .disabled(revoking != nil || loading)
                }.padding(.vertical, 6).accessibilityElement(children: .contain)
            }
        }
        .navigationTitle("Devices")
        .toolbar { Button("Refresh") { Task { await load() } }.disabled(loading || revoking != nil) }
        .confirmationDialog("Revoke this device session?", isPresented: Binding(get: { selected != nil }, set: { if !$0 { selected = nil } }), presenting: selected) { session in
            Button(session.is_current ? "Revoke and sign out" : "Revoke session", role: .destructive) { Task { await revoke(session) } }
        } message: { session in
            Text(session.is_current ? "This device will be signed out." : "That device will need to sign in again.")
        }
        .task { await load() }
        .refreshable { await load() }
        .onChange(of: client.sessionGeneration) { _, _ in sessions = []; dismiss() }
    }
    private func date(_ value: String) -> String {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return (formatter.date(from: value) ?? ISO8601DateFormatter().date(from: value))?
            .formatted(date: .abbreviated, time: .shortened) ?? "Unavailable"
    }
    private func load() async {
        guard !loading, revoking == nil else { return }
        loading = true
        notice = nil
        defer { loading = false }
        do { sessions = try await client.loadDeviceSessions() }
        catch is CancellationError { sessions = [] }
        catch { notice = error.localizedDescription; sessions = [] }
    }
    private func revoke(_ session: CloudDeviceSession) async {
        guard revoking == nil else { return }
        revoking = session.id
        notice = nil
        defer { revoking = nil }
        do {
            try await client.revokeDeviceSession(session)
            sessions.removeAll { $0.id == session.id }
            if session.is_current { dismiss() }
        } catch is CancellationError { sessions = [] }
        catch { notice = error.localizedDescription }
    }
}

#if DEBUG
@MainActor enum DeviceSessionsFixture {
    static var enabled: Bool { RelayUITestFixture.enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestDeviceSessions") }
    static var removed: Set<String> = []
    static var sessions: [CloudDeviceSession] {
        [CloudDeviceSession(id: "00000000-0000-4000-8000-000000000001", client_kind: "ios_native", client_name: "Synthetic iPhone",
                            created_at: "2026-12-31T10:00:00Z", last_refreshed_at: nil, is_current: true),
         CloudDeviceSession(id: "00000000-0000-4000-8000-000000000002", client_kind: "ios_native", client_name: "Synthetic iPad",
                            created_at: "2026-12-30T10:00:00Z", last_refreshed_at: "2026-12-31T10:00:00Z", is_current: false)]
            .filter { !removed.contains($0.id) }
    }
}
#endif
