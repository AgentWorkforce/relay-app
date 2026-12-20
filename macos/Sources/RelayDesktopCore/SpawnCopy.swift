import Foundation

/// Wording for spawned agents: Agent Relay starting agents on this computer,
/// headless, through the core's spawn node. On unless turned off, and each
/// harness runs with full access unless turned off. Nothing here is
/// tied to particular harnesses: the core describes each one it knows
/// (`SpawnStatus.harnessDescriptors`: its label, what full access means for
/// it and its default) and reports which ones it offers. The Linux app's
/// `SPAWN_*` constants and `spawn_*` functions match these word for word.
public enum SpawnCopy {
    public static let title = "Spawned agents"
    public static let description = "Agent Relay can start agents on this computer, headless, with the agent command lines installed here. You message them like any other agent here."
    public static let acceptTitle = "Accept spawns from Agent Relay"
    public static let acceptDetail = "Let your workspace start agents here. They run in the background as you, in the folder the spawn names, and stop when they are released."

    public static let teammatesTitle = "Allow teammates to spawn here"
    public static let teammatesDetail = "Off: only you can start agents on this computer. On: workspace owners and admins can too."

    public static let nodeNameTitle = "Name on Agent Relay"
    public static let nodeNameDetail = "What Agent Relay calls this computer when agents spawn here; spawned agents are addressed name@this name. Leave empty to use the computer's own name. Agents can change it too."
    public static let nodeNameSave = "Save"

    /// The longest name the core accepts (a DNS label).
    public static let nodeNameMaxLength = 63

    /// The name typed, trimmed, when the core would accept it: lowercase
    /// letters, digits and single dashes, starting and ending with a letter
    /// or digit. An empty field (`""`) goes back to the computer's own name.
    /// `nil` for anything else (the core's `valid_node_name`).
    public static func nodeNameInput(_ text: String) -> String? {
        let name = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if name.isEmpty { return "" }
        guard name.count <= nodeNameMaxLength,
              name.allSatisfy({ ($0.isASCII && ($0.isLowercase || $0.isNumber)) || $0 == "-" }),
              !name.hasPrefix("-"), !name.hasSuffix("-"), !name.contains("--")
        else { return nil }
        return name
    }

    public static let nodeNameInvalid = "Use lowercase letters, digits and single dashes, starting and ending with a letter or digit, at most 63 characters."

    /// The field's placeholder: the name the node goes by now, which is the
    /// computer's own while no name is chosen.
    public static func nodeNamePlaceholder(_ spawn: SpawnStatus?) -> String {
        spawn?.nodeName ?? "This computer's name"
    }

    /// Why the node is not under the chosen name, when the core says.
    public static func nodeNameNote(_ spawn: SpawnStatus?) -> String? {
        spawn?.nameNote
    }

    public static let nodeNameUnavailable = "Not available on this computer: it reaches its workspace only through relaygate, whose node credential is bound to the name it was given, so it cannot be renamed."

    /// Why the name cannot be chosen here, when it cannot: the core leaves
    /// `spawn_node_name` out of its settings on a gate-only install.
    public static func nodeNameUnavailable(_ settings: SettingsValues?) -> String? {
        guard let settings, settings.spawnNodeName == nil else { return nil }
        return nodeNameUnavailable
    }

    /// `spawn_share_usage`, on unless turned off.
    /// Whether Share subscription usage shows as on: what the core says, and
    /// on when it says nothing (an older core, or settings not loaded yet).
    public static func shareUsageOn(_ settings: SettingsValues?) -> Bool {
        settings?.spawnShareUsage ?? true
    }
    public static let shareUsageTitle = "Share subscription usage"
    public static let shareUsageDetail = "On: people and agents who can see this computer’s spawn capabilities in your workspace can see Claude’s usage percentages, reset times and plan. Account identifiers are omitted. Off: collection stops and the next update removes usage."

    public static let nativeInputTitle = "Native input from the spawning agent"
    public static let nativeInputDetail = "Off: messages arrive as peer messages. On: the agent that spawned a headless session can send native user input to it. Other agents remain peers."

    /// Shown while native input from the spawning agent is on. The core
    /// defaults it on in Agent Relay Dev and off in the release build.
    public static let requesterApprovalsTitle = "Approvals from the spawning agent"
    public static let requesterApprovalsDetail = "Off: only you can answer a spawned session's permission prompts. On: the agent that spawned it can answer them too, by direct message, and the first answer counts. Teammates and other agents never can."

    public static let maxAgentsTitle = "Max spawned agents"
    public static let maxAgentsDetail = "Leave empty for no limit. An optional cap limits how many spawned agents may run here at once. An idle agent keeps its place until it is released; a spawn beyond the cap is refused, never queued."
    /// The range the field accepts when filled in; the empty default (0)
    /// means no limit.
    public static let maxAgentsRange: ClosedRange<Int> = 1...32
    public static let maxAgentsDefault = 0

    public static let noLimit = "No limit"

    public static func maxAgentsInput(_ text: String) -> Int? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { return 0 }
        guard text.allSatisfy({ $0.isASCII && $0.isNumber }),
              let value = Int(text), maxAgentsRange.contains(value) else { return nil }
        return value
    }

    /// `2 of 8 places in use.`
    public static func places(_ slots: SpawnSlots) -> String {
        slots.max == 0 ? "\(slots.held) places in use. No limit." : "\(slots.held) of \(slots.max) places in use."
    }

    /// A harness by its product name, as the core describes it; an id it
    /// does not describe is capitalized.
    public static func label(_ harness: String, in descriptors: [HarnessDescriptor] = []) -> String {
        if let descriptor = descriptors.first(where: { $0.id == harness }) { return descriptor.label }
        return harness.prefix(1).uppercased() + harness.dropFirst()
    }

    /// `Codex`, `Codex and Claude`, `Codex, Claude and Gemini`.
    public static func list(_ harnesses: [String], in descriptors: [HarnessDescriptor] = []) -> String {
        let labels = harnesses.map { label($0, in: descriptors) }
        guard let last = labels.last else { return "agents" }
        if labels.count == 1 { return last }
        return labels.dropLast().joined(separator: ", ") + " and " + last
    }

    /// The harnesses with a full-access row: each one the node offers that
    /// has the setting, in the core's order. None from an older core.
    public static func fullAccessHarnesses(_ status: SpawnStatus?) -> [HarnessDescriptor] {
        guard let status else { return [] }
        return (status.harnessDescriptors ?? []).filter {
            $0.fullAccess != nil && status.harnesses.contains($0.id)
        }
    }

    /// The full-access row a provider's page shows: that provider's spawn
    /// harness's, when the node offers it with the setting.
    public static func fullAccessHarness(_ status: SpawnStatus?, _ providerID: String) -> HarnessDescriptor? {
        let harness = spawnHarness(forProvider: providerID)
        return fullAccessHarnesses(status).first(where: { $0.id == harness })
    }

    /// The spawn harness a provider's page stands for: the provider's own id,
    /// except Antigravity, whose command-line tool spawns as `agy`.
    public static func spawnHarness(forProvider providerID: String) -> String {
        providerID == "antigravity" ? "agy" : providerID
    }

    /// The organization policy key that can lock `harness`'s full access.
    public static func fullAccessPolicyKey(_ harness: HarnessDescriptor) -> String {
        "spawn_full_access_\(harness.id)"
    }

    public static func fullAccessTitle(_ harness: HarnessDescriptor) -> String {
        "\(harness.label): full access"
    }

    public static func fullAccessDetail(_ harness: HarnessDescriptor) -> String {
        harness.fullAccess?.detail ?? ""
    }

    /// Whether `harness` runs with full access: the person's choice, else
    /// its default.
    public static func fullAccess(_ settings: SettingsValues?, _ harness: HarnessDescriptor) -> Bool {
        settings?.spawnHarnesses?[harness.id]?.fullAccess ?? harness.fullAccess?.defaultOn ?? false
    }

    /// Settings › Claude and Codex: which account a spawn that names none
    /// starts on (`spawn_account_most_usage_<provider>`).
    public static let mostUsageTitle = "Start agents on the account with the most usage left"

    public static let mostUsageDetail = "When a spawn names no account, Agent Relay starts the agent on the shared, signed-in account with the most usage left. Off, it starts on the default account."

    /// The setting's key for `providerID`, for Claude and Codex only.
    public static func mostUsageKey(_ providerID: String) -> String? {
        ["claude", "codex"].contains(providerID) ? "spawn_account_most_usage_\(providerID)" : nil
    }

    /// Whether `providerID`'s spawns start on the account with the most
    /// usage left; `nil` when this core does not offer the choice.
    public static func mostUsage(_ settings: SettingsValues?, _ providerID: String) -> Bool? {
        switch providerID {
        case "claude": return settings?.spawnAccountMostUsageClaude
        case "codex": return settings?.spawnAccountMostUsageCodex
        default: return nil
        }
    }

    /// Turns the choice for `providerID` on or off.
    public static func mostUsageChange(_ providerID: String, _ enabled: Bool) -> SettingsChange {
        providerID == "codex"
            ? SettingsChange(spawnAccountMostUsageCodex: enabled)
            : SettingsChange(spawnAccountMostUsageClaude: enabled)
    }

    /// Turns full access for `harness` on or off.
    public static func fullAccessChange(_ harness: String, _ enabled: Bool) -> SettingsChange {
        SettingsChange(spawnHarnesses: [harness: SpawnHarnessSettings(fullAccess: enabled)])
    }

    /// What the spawn node is doing, or `nil` when there is nothing to say.
    /// A live node that takes no spawns (another account owns it) says why,
    /// and one not claimed yet says that Cloud spawns nothing here until it is.
    public static func statusLine(_ status: SpawnStatus?) -> String? {
        guard let status else { return nil }
        switch status.state {
        case .live:
            if let error = status.error { return error }
            let node = status.nodeName ?? "this computer"
            if let claim = status.claim, claim.state != .claimed {
                return "Connected to Agent Relay as \(node). \(notClaimed)"
            }
            let line = "Agent Relay can spawn \(list(status.harnesses, in: status.harnessDescriptors ?? [])) here as \(node). Spawned agents are addressed name@\(node)."
            guard let slots = status.slots else { return line }
            return line + " " + places(slots)
        case .connecting:
            return "Connecting to Agent Relay…"
        case .waiting:
            if let error = status.error { return "Not connected: \(error) Trying again." }
            return "Not connected. Trying again."
        case .off:
            return status.error
        }
    }

    /// Whether the status line reads as a healthy status, not a warning.
    public static func statusIsHealthy(_ status: SpawnStatus?) -> Bool {
        guard let status, status.state == .live, status.error == nil else { return false }
        return status.claim.map { $0.state == .claimed } ?? true
    }

    /// Until the claim succeeds, Cloud refuses every spawn onto this computer.
    public static let notClaimed = "No agent can be spawned on this computer through Agent Relay Cloud until its spawn node is claimed."
    public static let claimRetry = "Retry"

    /// Whether the claim failed in a way Retry can help with.
    public static func claimCanRetry(_ claim: SpawnClaim?) -> Bool {
        claim?.state == .failed
    }

    /// Whether Agent Relay Cloud records this computer's spawn node as the
    /// person's, shown under "Allow teammates to spawn here"; `nil` while
    /// the core reports no claim.
    public static func claimLine(_ claim: SpawnClaim?) -> String? {
        guard let claim else { return nil }
        switch claim.state {
        case .claimed:
            return "Claimed by you in Agent Relay Cloud."
        case .ownedByOther:
            return "Claimed by another account in Agent Relay Cloud."
        case .pending, .signedOut, .failed:
            let line = "Not claimed yet: no agent can be spawned on this computer through Agent Relay Cloud until it is."
            guard let note = claim.note else { return line }
            return line + " " + note
        }
    }
}
