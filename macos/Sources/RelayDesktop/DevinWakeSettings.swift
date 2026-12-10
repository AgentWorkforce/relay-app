import SwiftUI
import RelayDesktopCore

/// A connection defaults to on; Core retains an explicit Off through repair.
struct DevinWakeSettings: View {
    let client: CoreClient
    let connectionState: String
    @State private var status: DevinWakeState?
    @State private var busy = false
    @State private var error: String?
    @State private var request: UInt64 = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Toggle("Automatic wake-up", isOn: Binding(
                get: { status?.enabled == true },
                set: { enabled in Task { await change(enabled) } }
            ))
            .disabled(busy || status?.available != true || status?.connected != true)
            Text(status?.detail ?? "Checking Devin automatic wake-up…")
                .zoomFont(.footnote).foregroundStyle(.secondary)
            if let error {
                Text(error).zoomFont(.footnote).foregroundStyle(.red)
            }
        }
        .task(id: connectionState) { await refresh() }
    }

    @MainActor private func refresh() async {
        guard !busy else { return }
        request &+= 1
        let current = request
        do {
            let loaded = try await client.devinWakeStatus()
            guard current == request else { return }
            status = loaded; error = nil
        } catch { if current == request { self.error = error.localizedDescription } }
    }
    @MainActor private func change(_ enabled: Bool) async {
        guard !busy else { return }
        busy = true
        request &+= 1
        defer { busy = false }
        do { status = try await client.devinWakeSet(DevinWakeParams(enabled: enabled)); error = nil }
        catch { self.error = error.localizedDescription }
    }
}
