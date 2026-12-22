// The relay core's bridge contract for the macOS app.
//
// Generated from the Rust contract registry (relay's crates/relay-node/src/relay/contract and desktop-core/src/contract.rs).
// Do not edit; regenerate with `scripts/generate-contract.sh`.

import Foundation

/// The bridge contract version this app speaks.
public enum CoreBridgeVersion {
    public static let current = 2
}

/// Every bridge method's wire name.
public enum CoreMethod {
    /// The JSON-RPC notification every event travels under.
    public static let event = "event"
    public static let hello = "hello"
    public static let diagnosticsRequests = "diagnostics.requests"
    public static let statusGet = "status.get"
    public static let subscribe = "subscribe"
    public static let unsubscribe = "unsubscribe"
    public static let workspaceRefresh = "workspace.refresh"
    public static let workspaceVerify = "workspace.verify"
    public static let daemonShutdown = "daemon.shutdown"
    public static let sessionsList = "sessions.list"
    public static let sessionsTitleCapability = "sessions.title.capability"
    public static let sessionsTitleSet = "sessions.title.set"
    public static let sessionsManagedLaunch = "sessions.managed.launch"
    public static let sessionsExistingRegister = "sessions.existing.register"
    public static let spawnTargets = "spawn.targets"
    public static let spawnInvoke = "spawn.invoke"
    public static let spawnStatus = "spawn.status"
    public static let spawnRelease = "spawn.release"
    public static let spawnClaimRetry = "spawn.claim.retry"
    public static let agentsList = "agents.list"
    public static let agentsRegister = "agents.register"
    public static let agentsUnregister = "agents.unregister"
    public static let agentsEnd = "agents.end"
    public static let agentsRename = "agents.rename"
    public static let agentsTestMessage = "agents.test_message"
    public static let agentsReplySetting = "agents.reply_setting"
    public static let agentsTranscript = "agents.transcript"
    public static let agentsTakeOver = "agents.take_over"
    public static let agentsWebhookCreate = "agents.webhook.create"
    public static let agentsWebhookRevoke = "agents.webhook.revoke"
    public static let agentsIntegrationsSubscribe = "agents.integrations.subscribe"
    public static let agentsIntegrationsUnsubscribe = "agents.integrations.unsubscribe"
    public static let agentsIntegrationsCleanUp = "agents.integrations.clean_up"
    public static let settingsGet = "settings.get"
    public static let settingsSet = "settings.set"
    public static let activityList = "activity.list"
    public static let claudeDeliveryStatus = "claude_delivery.status"
    public static let claudeDeliveryRestrict = "claude_delivery.restrict"
    public static let claudeDeliverySession = "claude_delivery.session"
    public static let claudeDeliverySender = "claude_delivery.sender"
    public static let claudeDeliveryApprove = "claude_delivery.approve"
    public static let claudeDeliveryDismiss = "claude_delivery.dismiss"
    public static let openclawRelayToolsStatus = "openclaw.relay_tools.status"
    public static let openclawRelayToolsConnect = "openclaw.relay_tools.connect"
    public static let rosterList = "roster.list"
    public static let rosterGet = "roster.get"
    public static let fleetList = "fleet.list"
    public static let fleetRelease = "fleet.release"
    public static let messagesConversations = "messages.conversations"
    public static let messagesHistory = "messages.history"
    public static let messagesSend = "messages.send"
    public static let messagesInbox = "messages.inbox"
    public static let messagesMarkRead = "messages.mark_read"
    public static let peopleList = "people.list"
    public static let linksParse = "links.parse"
    public static let accountStatus = "account.status"
    public static let accountMcpHeaders = "account.mcp_headers"
    public static let accountFeedHeaders = "account.feed_headers"
    public static let accountSignIn = "account.sign_in"
    public static let accountLoginConfig = "account.login_config"
    public static let accountSelectWorkspace = "account.select_workspace"
    public static let accountSignInCancel = "account.sign_in.cancel"
    public static let accountSignOut = "account.sign_out"
    public static let accountConnectWorkspace = "account.connect_workspace"
    public static let uploaderStatus = "uploader.status"
    public static let uploaderStart = "uploader.start"
    public static let uploaderPause = "uploader.pause"
    public static let uploaderResume = "uploader.resume"
    public static let uploaderRetry = "uploader.retry"
    public static let uploaderCompact = "uploader.compact"
    public static let claudeCloudSignIn = "claude_cloud.sign_in"
    public static let claudeAccountAdd = "claude_account.add"
    public static let codexAccountAdd = "codex_account.add"
    public static let providerAccountAdd = "provider_account.add"
    public static let accountsUsage = "accounts.usage"
    public static let uploaderDisconnect = "uploader.disconnect"
    public static let uploaderSharingSet = "uploader.sharing.set"
    public static let uploaderSharingPreview = "uploader.sharing.preview"
    public static let uploaderSessionsList = "uploader.sessions.list"
    public static let uploaderSessionsFacets = "uploader.sessions.facets"
    public static let uploaderSessionsQuery = "uploader.sessions.query"
    public static let uploaderSessionsPreview = "uploader.sessions.preview"
    public static let uploaderSessionsInclude = "uploader.sessions.include"
    public static let uploaderSessionsReset = "uploader.sessions.reset"
    public static let uploaderSessionsDelete = "uploader.sessions.delete"
    public static let uploaderSessionsExclude = "uploader.sessions.exclude"
    public static let sessionsTranscript = "sessions.transcript"
    public static let toolsStatus = "tools.status"
    public static let toolsCheck = "tools.check"
    public static let toolsSelect = "tools.select"
    public static let toolsManage = "tools.manage"
    public static let telemetryRecord = "telemetry.record"
    public static let cursorCloudModelsList = "cursor_cloud.models.list"
    public static let cursorCloudRepositoriesList = "cursor_cloud.repositories.list"
    public static let cursorCloudEnvironmentsList = "cursor_cloud.environments.list"
    public static let cursorCloudAgentsList = "cursor_cloud.agents.list"
    public static let cursorCloudAgentsSpawn = "cursor_cloud.agents.spawn"
    public static let cursorCloudAgentsGet = "cursor_cloud.agents.get"
    public static let cursorCloudAgentsAttach = "cursor_cloud.agents.attach"
    public static let cursorCloudRunsCreate = "cursor_cloud.runs.create"
    public static let cursorCloudRunsList = "cursor_cloud.runs.list"
    public static let cursorCloudRunsGet = "cursor_cloud.runs.get"
    public static let cursorCloudRunsCancel = "cursor_cloud.runs.cancel"
    public static let cursorCloudAgentsArchive = "cursor_cloud.agents.archive"
    public static let cursorCloudAgentsUnarchive = "cursor_cloud.agents.unarchive"
    public static let replicasEnvironmentsList = "replicas.environments.list"
    public static let replicasSpawn = "replicas.spawn"
    public static let replicasSpawnGet = "replicas.spawn.get"
    public static let replicasRelease = "replicas.release"
    public static let capyProjectsList = "capy.projects.list"
    public static let capyThreadsSpawn = "capy.threads.spawn"
    public static let capyThreadsGet = "capy.threads.get"
    public static let sessionsOverviewGet = "sessions.overview.get"
    public static let sessionsOverviewRequest = "sessions.overview.request"
    public static let sessionsOverviewEvents = "sessions.overview.events"
    public static let sessionsCloudTranscript = "sessions.cloud_transcript"
    public static let sessionsTags = "sessions.tags"
    public static let sessionsAccessGroupsList = "sessions.access_groups.list"
    public static let sessionsAccessGroupsDirectory = "sessions.access_groups.directory"
    public static let sessionsAccessGroupsAdd = "sessions.access_groups.add"
    public static let sessionsAccessGroupsRemove = "sessions.access_groups.remove"
    public static let sessionsAudience = "sessions.audience"
    public static let sessionsAudienceChange = "sessions.audience.change"
    public static let sessionsAudienceLabels = "sessions.audience.labels"
    public static let directoryGroupsList = "directory_groups.list"
    public static let directoryGroupsCreate = "directory_groups.create"
    public static let directoryGroupsRename = "directory_groups.rename"
    public static let directoryGroupsRetire = "directory_groups.retire"
    public static let directoryGroupsMembers = "directory_groups.members"
    public static let directoryGroupsMembersAdd = "directory_groups.members.add"
    public static let directoryGroupsMembersRemove = "directory_groups.members.remove"
    public static let loginItemSet = "login_item.set"
    public static let loginItemStatus = "login_item.status"
    public static let coordinationAdvisoriesStatus = "coordination_advisories.status"
    public static let coordinationAdvisoriesSet = "coordination_advisories.set"
    public static let coordinationAdvisoriesNotificationsSet = "coordination_advisories.notifications.set"
    public static let coordinationAdvisoriesNotificationsDisplay = "coordination_advisories.notifications.display"
    public static let ownerInboxStatus = "owner_inbox.status"
    public static let ownerInboxAnswer = "owner_inbox.answer"
    public static let ownerInboxDecide = "owner_inbox.decide"
    public static let chatConversation = "chat.conversation"
    public static let chatSend = "chat.send"
    public static let chatClear = "chat.clear"
    public static let chatAct = "chat.act"
    public static let chatHistory = "chat.history"
    public static let chatProjects = "chat.projects"
    public static let chatProjectsRefresh = "chat.projects.refresh"
    public static let chatPush = "chat.push"
    public static let workGroupsRead = "work_groups.read"
    public static let tasksTree = "tasks.tree"
    public static let skipPanelState = "skip_panel.state"
    public static let skipPanelSetEnabled = "skip_panel.set_enabled"
    public static let skipPanelAsk = "skip_panel.ask"
    public static let skipPanelVoiceState = "skip_panel.voice_state"
    public static let skipPanelVoiceStart = "skip_panel.voice_start"
    public static let skipPanelVoiceUsage = "skip_panel.voice_usage"
    public static let skipPanelAskStream = "skip_panel.ask_stream"
    public static let skipPanelAskRead = "skip_panel.ask_read"
    public static let skipPanelAskCancel = "skip_panel.ask_cancel"
    public static let contractorsStatus = "contractors.status"
    public static let contractorsRefresh = "contractors.refresh"
    public static let contractorsPropose = "contractors.propose"
    public static let contractorsApprove = "contractors.approve"
    public static let contractorsRevoke = "contractors.revoke"
    public static let contractorsDismiss = "contractors.dismiss"
    public static let spawnCallersList = "spawn_callers.list"
    public static let spawnCallersProvision = "spawn_callers.provision"
    public static let spawnCallersRotate = "spawn_callers.rotate"
    public static let spawnCallersSetEnabled = "spawn_callers.set_enabled"
    public static let spawnCallersRevoke = "spawn_callers.revoke"
    public static let spawnCallersDecide = "spawn_callers.decide"
    public static let spawnCallersIdentity = "spawn_callers.identity"
    public static let spawnCallersInboxOpen = "spawn_callers.inbox.open"
    public static let spawnCallersInboxNext = "spawn_callers.inbox.next"
    public static let spawnCallersInboxAck = "spawn_callers.inbox.ack"
    public static let spawnCallersInboxFail = "spawn_callers.inbox.fail"
    public static let spawnCallersInboxClose = "spawn_callers.inbox.close"
    public static let spawnCallersDisconnect = "spawn_callers.disconnect"
    public static let spawnCallersChallenge = "spawn_callers.challenge"
    public static let spawnCallersAuthenticate = "spawn_callers.authenticate"
    public static let sessionsLocation = "sessions.location"
    public static let sessionsOpenPlan = "sessions.open_plan"
}

/// Free JSON, where the contract carries a value it does not shape.
public enum JSONValue: Codable, Hashable, Sendable {
    case null
    case bool(Bool)
    /// A number written without a fraction or exponent, kept exact.
    case integer(Int64)
    /// An integer above `Int64.max`, kept exact.
    case unsigned(UInt64)
    case number(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() {
            self = .null
        } else if let value = try? c.decode(Bool.self) {
            self = .bool(value)
        } else if let value = try? c.decode(Int64.self) {
            self = .integer(value)
        } else if let value = try? c.decode(UInt64.self) {
            self = .unsigned(value)
        } else if let value = try? c.decode(Double.self) {
            self = .number(value)
        } else if let value = try? c.decode(String.self) {
            self = .string(value)
        } else if let value = try? c.decode([JSONValue].self) {
            self = .array(value)
        } else {
            self = .object(try c.decode([String: JSONValue].self))
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let value): try c.encode(value)
        case .integer(let value): try c.encode(value)
        case .unsigned(let value): try c.encode(value)
        case .number(let value): try c.encode(value)
        case .string(let value): try c.encode(value)
        case .array(let value): try c.encode(value)
        case .object(let value): try c.encode(value)
        }
    }
}

/// Per-service access, ordered `none < read < write`.
public enum Access: String, Codable, CaseIterable, Hashable, Sendable {
    case none
    case read
    case write

    /// A value this build does not know reads as `none`.
    public init(from decoder: Decoder) throws {
        self = Access(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .none
    }
}

/// An approved grant: one seat's scoped access, only the scopes that grant
/// something.
public struct AccessGrant: Codable, Equatable, Hashable, Sendable {
    public let createdAtMs: Int64?
    public let description: String
    public let displayName: String?
    public let grantedBy: String?
    public let id: String
    public let scopes: [Scope]
    public let userId: String

    public init(createdAtMs: Int64? = nil, description: String, displayName: String? = nil, grantedBy: String? = nil, id: String, scopes: [Scope], userId: String) {
        self.createdAtMs = createdAtMs
        self.description = description
        self.displayName = displayName
        self.grantedBy = grantedBy
        self.id = id
        self.scopes = scopes
        self.userId = userId
    }

    enum CodingKeys: String, CodingKey {
        case createdAtMs = "created_at_ms"
        case description
        case displayName = "display_name"
        case grantedBy = "granted_by"
        case id
        case scopes
        case userId = "user_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.createdAtMs = try c.decodeIfPresent(Int64.self, forKey: .createdAtMs)
        self.description = try c.decode(String.self, forKey: .description)
        self.displayName = try c.decodeIfPresent(String.self, forKey: .displayName)
        self.grantedBy = try c.decodeIfPresent(String.self, forKey: .grantedBy)
        self.id = try c.decode(String.self, forKey: .id)
        self.scopes = try c.decode([Scope].self, forKey: .scopes)
        self.userId = try c.decode(String.self, forKey: .userId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.createdAtMs, forKey: .createdAtMs)
        try c.encode(self.description, forKey: .description)
        try c.encode(self.displayName, forKey: .displayName)
        try c.encode(self.grantedBy, forKey: .grantedBy)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.scopes, forKey: .scopes)
        try c.encode(self.userId, forKey: .userId)
    }
}

/// What the person can do about a failed sign-in.
public enum AccountAction: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    /// `account.sign_in` with `acknowledge_uninspected_schedules` retries
    /// past an older uploader's schedules that could not be checked.
    case acknowledgeUninspectedSchedules
    /// The account has no workspace: the person creates one in the Cloud
    /// dashboard's Workspace settings, then signs in again.
    case createWorkspace
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [AccountAction] = [.acknowledgeUninspectedSchedules, .createWorkspace]

    public init(rawValue: String) {
        switch rawValue {
        case "acknowledge_uninspected_schedules": self = .acknowledgeUninspectedSchedules
        case "create_workspace": self = .createWorkspace
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .acknowledgeUninspectedSchedules: return "acknowledge_uninspected_schedules"
        case .createWorkspace: return "create_workspace"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

/// The signed-in person, as the uploader recorded them.
public struct AccountPerson: Codable, Equatable, Hashable, Sendable {
    public let avatarUrl: String?
    public let email: String?
    public let id: String?
    public let name: String?

    public init(avatarUrl: String? = nil, email: String? = nil, id: String? = nil, name: String? = nil) {
        self.avatarUrl = avatarUrl
        self.email = email
        self.id = id
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case avatarUrl = "avatar_url"
        case email
        case id
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.avatarUrl = try c.decodeIfPresent(String.self, forKey: .avatarUrl)
        self.email = try c.decodeIfPresent(String.self, forKey: .email)
        self.id = try c.decodeIfPresent(String.self, forKey: .id)
        self.name = try c.decodeIfPresent(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.avatarUrl, forKey: .avatarUrl)
        try c.encode(self.email, forKey: .email)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.name, forKey: .name)
    }
}

/// `status.account`: typed state for the UI, never the session itself.
public struct AccountStatus: Codable, Equatable, Hashable, Sendable {
    /// What the person can do about `error`.
    public let action: AccountAction?
    /// Last completed authentication check, milliseconds since the Unix epoch.
    public let authCheckedAt: Int64?
    public let authError: String?
    /// Live Cloud authentication and Relaycast verification, independently of uploader installation.
    public let authHealth: String?
    public let error: String?
    /// Signed in, but this computer holds no Cloud session it may use: Cloud
    /// refused the kept one even after a refresh. Cloud calls answer
    /// `not_signed_in` until the person signs in again.
    public let needsSignIn: Bool?
    public let person: AccountPerson?
    /// What the attempt is doing: `checking_existing_login`,
    /// `reusing_existing_login`, `waiting_for_browser`,
    /// `waiting_for_device_approval`, `selecting_workspace`, `connecting_workspace`,
    /// `preparing_local_sessions`.
    public let phase: String?
    /// Local capture progress while sessions are prepared.
    public let progress: CaptureProgress?
    public let reusedLogin: Bool?
    public let siteUrl: String?
    public let state: SignInState
    public let workspaceAvatarUrl: String?
    public let workspaceChoices: [WorkspaceChoice]?
    /// Distinct workspaces available to the signed-in person; absent on older Cloud versions.
    public let workspaceCount: Int?
    /// The Agent Relay (Cloud) workspace.
    public let workspaceId: String?
    public let workspaceName: String?

    public init(action: AccountAction? = nil, authCheckedAt: Int64? = nil, authError: String? = nil, authHealth: String? = nil, error: String? = nil, needsSignIn: Bool? = nil, person: AccountPerson? = nil, phase: String? = nil, progress: CaptureProgress? = nil, reusedLogin: Bool? = nil, siteUrl: String? = nil, state: SignInState, workspaceAvatarUrl: String? = nil, workspaceChoices: [WorkspaceChoice]? = nil, workspaceCount: Int? = nil, workspaceId: String? = nil, workspaceName: String? = nil) {
        self.action = action
        self.authCheckedAt = authCheckedAt
        self.authError = authError
        self.authHealth = authHealth
        self.error = error
        self.needsSignIn = needsSignIn
        self.person = person
        self.phase = phase
        self.progress = progress
        self.reusedLogin = reusedLogin
        self.siteUrl = siteUrl
        self.state = state
        self.workspaceAvatarUrl = workspaceAvatarUrl
        self.workspaceChoices = workspaceChoices
        self.workspaceCount = workspaceCount
        self.workspaceId = workspaceId
        self.workspaceName = workspaceName
    }

    enum CodingKeys: String, CodingKey {
        case action
        case authCheckedAt = "auth_checked_at"
        case authError = "auth_error"
        case authHealth = "auth_health"
        case error
        case needsSignIn = "needs_sign_in"
        case person
        case phase
        case progress
        case reusedLogin = "reused_login"
        case siteUrl = "site_url"
        case state
        case workspaceAvatarUrl = "workspace_avatar_url"
        case workspaceChoices = "workspace_choices"
        case workspaceCount = "workspace_count"
        case workspaceId = "workspace_id"
        case workspaceName = "workspace_name"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.action = try c.decodeIfPresent(AccountAction.self, forKey: .action)
        self.authCheckedAt = try c.decodeIfPresent(Int64.self, forKey: .authCheckedAt)
        self.authError = try c.decodeIfPresent(String.self, forKey: .authError)
        self.authHealth = try c.decodeIfPresent(String.self, forKey: .authHealth)
        self.error = try c.decodeIfPresent(String.self, forKey: .error)
        self.needsSignIn = try c.decodeIfPresent(Bool.self, forKey: .needsSignIn)
        self.person = try c.decodeIfPresent(AccountPerson.self, forKey: .person)
        self.phase = try c.decodeIfPresent(String.self, forKey: .phase)
        self.progress = try c.decodeIfPresent(CaptureProgress.self, forKey: .progress)
        self.reusedLogin = try c.decodeIfPresent(Bool.self, forKey: .reusedLogin)
        self.siteUrl = try c.decodeIfPresent(String.self, forKey: .siteUrl)
        self.state = try c.decode(SignInState.self, forKey: .state)
        self.workspaceAvatarUrl = try c.decodeIfPresent(String.self, forKey: .workspaceAvatarUrl)
        self.workspaceChoices = try c.decodeIfPresent([WorkspaceChoice].self, forKey: .workspaceChoices)
        self.workspaceCount = try c.decodeIfPresent(Int.self, forKey: .workspaceCount)
        self.workspaceId = try c.decodeIfPresent(String.self, forKey: .workspaceId)
        self.workspaceName = try c.decodeIfPresent(String.self, forKey: .workspaceName)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.action, forKey: .action)
        try c.encode(self.authCheckedAt, forKey: .authCheckedAt)
        try c.encode(self.authError, forKey: .authError)
        try c.encode(self.authHealth, forKey: .authHealth)
        try c.encode(self.error, forKey: .error)
        try c.encodeIfPresent(self.needsSignIn, forKey: .needsSignIn)
        try c.encode(self.person, forKey: .person)
        try c.encode(self.phase, forKey: .phase)
        try c.encode(self.progress, forKey: .progress)
        try c.encode(self.reusedLogin, forKey: .reusedLogin)
        try c.encode(self.siteUrl, forKey: .siteUrl)
        try c.encode(self.state, forKey: .state)
        try c.encode(self.workspaceAvatarUrl, forKey: .workspaceAvatarUrl)
        try c.encode(self.workspaceChoices, forKey: .workspaceChoices)
        try c.encode(self.workspaceCount, forKey: .workspaceCount)
        try c.encode(self.workspaceId, forKey: .workspaceId)
        try c.encode(self.workspaceName, forKey: .workspaceName)
    }
}

/// One account's usage: its provider (`claude`, `codex`), its folder, and
/// its plan and limit windows when read.
public struct AccountUsage: Codable, Equatable, Hashable, Sendable {
    /// The email the account is signed in with, for Settings to show beside
    /// the folder; read on this computer and never sent anywhere. None when
    /// the login names none (not signed in, or an API key).
    public let email: String?
    public let path: String
    /// The plan (`pro`, `max`, `plus`…), when the provider says.
    public let plan: String?
    public let provider: String
    public let state: AccountUsageState
    public let windows: [AccountUsageWindow]

    public init(email: String? = nil, path: String, plan: String? = nil, provider: String, state: AccountUsageState, windows: [AccountUsageWindow] = []) {
        self.email = email
        self.path = path
        self.plan = plan
        self.provider = provider
        self.state = state
        self.windows = windows
    }

    enum CodingKeys: String, CodingKey {
        case email
        case path
        case plan
        case provider
        case state
        case windows
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.email = try c.decodeIfPresent(String.self, forKey: .email)
        self.path = try c.decode(String.self, forKey: .path)
        self.plan = try c.decodeIfPresent(String.self, forKey: .plan)
        self.provider = try c.decode(String.self, forKey: .provider)
        self.state = try c.decode(AccountUsageState.self, forKey: .state)
        self.windows = try c.decodeIfPresent([AccountUsageWindow].self, forKey: .windows) ?? []
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.email, forKey: .email)
        try c.encode(self.path, forKey: .path)
        try c.encodeIfPresent(self.plan, forKey: .plan)
        try c.encode(self.provider, forKey: .provider)
        try c.encode(self.state, forKey: .state)
        try c.encode(self.windows, forKey: .windows)
    }
}

/// Whether an account's usage was read.
public enum AccountUsageState: String, Codable, CaseIterable, Hashable, Sendable {
    case read
    /// No login in that folder, or it expired.
    case signedOut = "signed_out"
    /// macOS: the login is in the Keychain, which Agent Relay reads only
    /// while Claude Code cloud sessions are on and access was granted.
    case needsKeychainAccess = "needs_keychain_access"
    /// The provider did not answer, or answered with nothing readable.
    case unavailable

    /// A value this build does not know reads as `unavailable`.
    public init(from decoder: Decoder) throws {
        self = AccountUsageState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unavailable
    }
}

/// One limit window: `five_hour`, `weekly`, `weekly_<model>`, or
/// `<n>_minutes`; how much is used (0 to 100) and when it resets.
public struct AccountUsageWindow: Codable, Equatable, Hashable, Sendable {
    /// Unix milliseconds.
    public let resetsAtMs: Int64?
    public let usedPercent: Double
    public let window: String
    public let windowMinutes: Int?

    public init(resetsAtMs: Int64? = nil, usedPercent: Double, window: String, windowMinutes: Int? = nil) {
        self.resetsAtMs = resetsAtMs
        self.usedPercent = usedPercent
        self.window = window
        self.windowMinutes = windowMinutes
    }

    enum CodingKeys: String, CodingKey {
        case resetsAtMs = "resets_at_ms"
        case usedPercent = "used_percent"
        case window
        case windowMinutes = "window_minutes"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.resetsAtMs = try c.decodeIfPresent(Int64.self, forKey: .resetsAtMs)
        self.usedPercent = try c.decode(Double.self, forKey: .usedPercent)
        self.window = try c.decode(String.self, forKey: .window)
        self.windowMinutes = try c.decodeIfPresent(Int.self, forKey: .windowMinutes)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.resetsAtMs, forKey: .resetsAtMs)
        try c.encode(self.usedPercent, forKey: .usedPercent)
        try c.encode(self.window, forKey: .window)
        try c.encodeIfPresent(self.windowMinutes, forKey: .windowMinutes)
    }
}

/// `accounts.usage`: each Claude Code config folder's and Codex home's
/// subscription usage, Claude's first, each provider's default first.
public struct AccountsUsage: Codable, Equatable, Hashable, Sendable {
    public let accounts: [AccountUsage]

    public init(accounts: [AccountUsage]) {
        self.accounts = accounts
    }

    enum CodingKeys: String, CodingKey {
        case accounts
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.accounts = try c.decode([AccountUsage].self, forKey: .accounts)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.accounts, forKey: .accounts)
    }
}

/// `accounts.usage`: `refresh` asks for a new reading rather than the
/// cached one (kept five minutes; a refresh within 30 s of the last reading
/// gets that one).
public struct AccountsUsageParams: Codable, Equatable, Hashable, Sendable {
    public let refresh: Bool

    public init(refresh: Bool = false) {
        self.refresh = refresh
    }

    enum CodingKeys: String, CodingKey {
        case refresh
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.refresh = try c.decodeIfPresent(Bool.self, forKey: .refresh) ?? false
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.refresh, forKey: .refresh)
    }
}

public struct ActParams: Codable, Equatable, Hashable, Sendable {
    public let actionId: String

    public init(actionId: String) {
        self.actionId = actionId
    }

    enum CodingKeys: String, CodingKey {
        case actionId = "action_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.actionId = try c.decode(String.self, forKey: .actionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.actionId, forKey: .actionId)
    }
}

public struct ActResult: Codable, Equatable, Hashable, Sendable {
    public let actionId: String
    public let receipt: SendReceipt

    public init(actionId: String, receipt: SendReceipt) {
        self.actionId = actionId
        self.receipt = receipt
    }

    enum CodingKeys: String, CodingKey {
        case actionId = "action_id"
        case receipt
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.actionId = try c.decode(String.self, forKey: .actionId)
        self.receipt = try c.decode(SendReceipt.self, forKey: .receipt)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.actionId, forKey: .actionId)
        try c.encode(self.receipt, forKey: .receipt)
    }
}

/// The `activity` topic: one line for the UI's log.
public struct ActivityLine: Codable, Equatable, Hashable, Sendable {
    public let atMs: Int64
    public let level: Level
    public let message: String

    public init(atMs: Int64, level: Level, message: String) {
        self.atMs = atMs
        self.level = level
        self.message = message
    }

    enum CodingKeys: String, CodingKey {
        case atMs = "at_ms"
        case level
        case message
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.atMs = try c.decode(Int64.self, forKey: .atMs)
        self.level = try c.decode(Level.self, forKey: .level)
        self.message = try c.decode(String.self, forKey: .message)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.atMs, forKey: .atMs)
        try c.encode(self.level, forKey: .level)
        try c.encode(self.message, forKey: .message)
    }
}

/// `activity.list`'s result, newest first.
public struct ActivityLog: Codable, Equatable, Hashable, Sendable {
    public let activity: [DeliveryActivity]

    public init(activity: [DeliveryActivity]) {
        self.activity = activity
    }

    enum CodingKeys: String, CodingKey {
        case activity
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.activity = try c.decode([DeliveryActivity].self, forKey: .activity)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.activity, forKey: .activity)
    }
}

/// What an agent is doing, as the desktop it runs on derived it. Every
/// field is absent when its harness or session does not say.
public struct AgentActivity: Codable, Equatable, Hashable, Sendable {
    /// The checked-out branch, or a short commit when detached.
    public let branch: String?
    /// The session's title and its to-do list's item in progress, at most
    /// `DOING_CHARACTERS` characters, without invite links.
    public let doing: String?
    /// The repository of its working directory: the `origin` remote's
    /// name, else the checkout's folder name.
    public let repo: String?
    public let turn: AgentTurn?
    /// When it last changed, in milliseconds since the epoch.
    public let updatedMs: Int64?

    public init(branch: String? = nil, doing: String? = nil, repo: String? = nil, turn: AgentTurn? = nil, updatedMs: Int64? = nil) {
        self.branch = branch
        self.doing = doing
        self.repo = repo
        self.turn = turn
        self.updatedMs = updatedMs
    }

    enum CodingKeys: String, CodingKey {
        case branch
        case doing
        case repo
        case turn
        case updatedMs = "updated_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.branch = try c.decodeIfPresent(String.self, forKey: .branch)
        self.doing = try c.decodeIfPresent(String.self, forKey: .doing)
        self.repo = try c.decodeIfPresent(String.self, forKey: .repo)
        self.turn = try c.decodeIfPresent(AgentTurn.self, forKey: .turn)
        self.updatedMs = try c.decodeIfPresent(Int64.self, forKey: .updatedMs)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.branch, forKey: .branch)
        try c.encodeIfPresent(self.doing, forKey: .doing)
        try c.encodeIfPresent(self.repo, forKey: .repo)
        try c.encodeIfPresent(self.turn, forKey: .turn)
        try c.encodeIfPresent(self.updatedMs, forKey: .updatedMs)
    }
}

public struct AgentIntegration: Codable, Equatable, Hashable, Sendable {
    public let eventTypes: [String]?
    public let provider: String
    public let ready: Bool
    public let resource: String

    public init(eventTypes: [String]? = nil, provider: String, ready: Bool, resource: String) {
        self.eventTypes = eventTypes
        self.provider = provider
        self.ready = ready
        self.resource = resource
    }

    enum CodingKeys: String, CodingKey {
        case eventTypes = "event_types"
        case provider
        case ready
        case resource
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.eventTypes = try c.decodeIfPresent([String].self, forKey: .eventTypes)
        self.provider = try c.decode(String.self, forKey: .provider)
        self.ready = try c.decode(Bool.self, forKey: .ready)
        self.resource = try c.decode(String.self, forKey: .resource)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.eventTypes, forKey: .eventTypes)
        try c.encode(self.provider, forKey: .provider)
        try c.encode(self.ready, forKey: .ready)
        try c.encode(self.resource, forKey: .resource)
    }
}

/// One setting an agent changed on the session socket, as Settings shows it.
public struct AgentSettingsChange: Codable, Equatable, Hashable, Sendable {
    /// When, as RFC 3339.
    public let at: String
    /// The agent's name on the relay, or its session when it is not on it.
    public let by: String
    /// The value before, as JSON text; absent when it had none.
    public let from: String?
    /// The setting, as `settings.get` names it.
    public let key: String
    /// The value set, as JSON text.
    public let to: String

    public init(at: String, by: String, from: String? = nil, key: String, to: String) {
        self.at = at
        self.by = by
        self.from = from
        self.key = key
        self.to = to
    }

    enum CodingKeys: String, CodingKey {
        case at
        case by
        case from
        case key
        case to
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.at = try c.decode(String.self, forKey: .at)
        self.by = try c.decode(String.self, forKey: .by)
        self.from = try c.decodeIfPresent(String.self, forKey: .from)
        self.key = try c.decode(String.self, forKey: .key)
        self.to = try c.decode(String.self, forKey: .to)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.at, forKey: .at)
        try c.encode(self.by, forKey: .by)
        try c.encodeIfPresent(self.from, forKey: .from)
        try c.encode(self.key, forKey: .key)
        try c.encode(self.to, forKey: .to)
    }
}

/// `agents.transcript`'s parameters: a spawned agent by name, read from
/// `cursor` on (from the start without one).
public struct AgentTranscriptParams: Codable, Equatable, Hashable, Sendable {
    public let cursor: LocalTranscriptCursor?
    public let name: String

    public init(cursor: LocalTranscriptCursor? = nil, name: String) {
        self.cursor = cursor
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case cursor
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.cursor = try c.decodeIfPresent(LocalTranscriptCursor.self, forKey: .cursor)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.cursor, forKey: .cursor)
        try c.encode(self.name, forKey: .name)
    }
}

/// Whether a turn is running.
public enum AgentTurn: String, Codable, CaseIterable, Hashable, Sendable {
    /// A turn is running, or one is blocked on a permission.
    case working
    /// Between turns: ready for a message.
    case idle

    /// A value this build does not know reads as `idle`.
    public init(from decoder: Decoder) throws {
        self = AgentTurn(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .idle
    }
}

public struct AgentWebhook: Codable, Equatable, Hashable, Sendable {
    public let id: String
    public let url: String

    public init(id: String, url: String) {
        self.id = id
        self.url = url
    }

    enum CodingKeys: String, CodingKey {
        case id
        case url
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.url = try c.decode(String.self, forKey: .url)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.url, forKey: .url)
    }
}

/// `agents.list`'s result.
public struct Agents: Codable, Equatable, Hashable, Sendable {
    public let agents: [LocalAgent]
    /// Agents that left the relay because their session was archived,
    /// newest first.
    public let archived: [ArchivedAgent]

    public init(agents: [LocalAgent], archived: [ArchivedAgent] = []) {
        self.agents = agents
        self.archived = archived
    }

    enum CodingKeys: String, CodingKey {
        case agents
        case archived
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agents = try c.decode([LocalAgent].self, forKey: .agents)
        self.archived = try c.decodeIfPresent([ArchivedAgent].self, forKey: .archived) ?? []
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agents, forKey: .agents)
        try c.encode(self.archived, forKey: .archived)
    }
}

/// Problems with this computer's agents as a whole; per-agent detail is in
/// `agents.list` and `activity.list`.
public struct AgentsStatus: Codable, Equatable, Hashable, Sendable {
    /// The first agent whose delivery queue could not be read, and why.
    public let deliveryError: String?
    /// A local integration could not finish setup; retained for late-connecting apps.
    public let integrationError: String?
    /// Why the agent store could not be read or saved.
    public let storeError: String?

    public init(deliveryError: String? = nil, integrationError: String? = nil, storeError: String? = nil) {
        self.deliveryError = deliveryError
        self.integrationError = integrationError
        self.storeError = storeError
    }

    enum CodingKeys: String, CodingKey {
        case deliveryError = "delivery_error"
        case integrationError = "integration_error"
        case storeError = "store_error"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.deliveryError = try c.decodeIfPresent(String.self, forKey: .deliveryError)
        self.integrationError = try c.decodeIfPresent(String.self, forKey: .integrationError)
        self.storeError = try c.decodeIfPresent(String.self, forKey: .storeError)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.deliveryError, forKey: .deliveryError)
        try c.encodeIfPresent(self.integrationError, forKey: .integrationError)
        try c.encode(self.storeError, forKey: .storeError)
    }
}

public struct ApproveParams: Codable, Equatable, Hashable, Sendable {
    public let description: String
    public let scopes: [Scope]
    public let userId: String

    public init(description: String, scopes: [Scope], userId: String) {
        self.description = description
        self.scopes = scopes
        self.userId = userId
    }

    enum CodingKeys: String, CodingKey {
        case description
        case scopes
        case userId = "user_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.description = try c.decode(String.self, forKey: .description)
        self.scopes = try c.decode([Scope].self, forKey: .scopes)
        self.userId = try c.decode(String.self, forKey: .userId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.description, forKey: .description)
        try c.encode(self.scopes, forKey: .scopes)
        try c.encode(self.userId, forKey: .userId)
    }
}

/// An agent that left the relay because its session was archived; its
/// name was released.
public struct ArchivedAgent: Codable, Equatable, Hashable, Sendable {
    public let address: String
    /// ISO-8601, seconds precision.
    public let archivedAt: String
    public let name: String
    public let target: Target
    public let title: String

    public init(address: String, archivedAt: String, name: String, target: Target, title: String) {
        self.address = address
        self.archivedAt = archivedAt
        self.name = name
        self.target = target
        self.title = title
    }

    enum CodingKeys: String, CodingKey {
        case address
        case archivedAt = "archived_at"
        case name
        case target
        case title
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.address = try c.decode(String.self, forKey: .address)
        self.archivedAt = try c.decode(String.self, forKey: .archivedAt)
        self.name = try c.decode(String.self, forKey: .name)
        self.target = try c.decode(Target.self, forKey: .target)
        self.title = try c.decode(String.self, forKey: .title)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.address, forKey: .address)
        try c.encode(self.archivedAt, forKey: .archivedAt)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.target, forKey: .target)
        try c.encode(self.title, forKey: .title)
    }
}

public struct AudiencePerson: Codable, Equatable, Hashable, Sendable {
    public let email: String?
    /// Their name, else their email, else "Former member".
    public let label: String
    /// Still a member of the workspace.
    public let member: Bool
    public let userId: String

    public init(email: String? = nil, label: String, member: Bool, userId: String) {
        self.email = email
        self.label = label
        self.member = member
        self.userId = userId
    }

    enum CodingKeys: String, CodingKey {
        case email
        case label
        case member
        case userId = "user_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.email = try c.decodeIfPresent(String.self, forKey: .email)
        self.label = try c.decode(String.self, forKey: .label)
        self.member = try c.decode(Bool.self, forKey: .member)
        self.userId = try c.decode(String.self, forKey: .userId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.email, forKey: .email)
        try c.encode(self.label, forKey: .label)
        try c.encode(self.member, forKey: .member)
        try c.encode(self.userId, forKey: .userId)
    }
}

/// Auto-connect: whether sessions join the relay by themselves is the
/// `auto_activate` setting's alone, apart from what uploads.
public struct AutoConnect: Codable, Equatable, Hashable, Sendable {
    /// Only an install upgraded from a core where Upload policy decided
    /// which sessions join by themselves: that still holds, so nothing
    /// changed on upgrade, until the person first sets `auto_activate`.
    public let followsUploadPolicy: Bool

    public init(followsUploadPolicy: Bool) {
        self.followsUploadPolicy = followsUploadPolicy
    }

    enum CodingKeys: String, CodingKey {
        case followsUploadPolicy = "follows_upload_policy"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.followsUploadPolicy = try c.decode(Bool.self, forKey: .followsUploadPolicy)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.followsUploadPolicy, forKey: .followsUploadPolicy)
    }
}

/// One broker of `fleet.list`: its workers, or why they could not be read.
public struct BrokerListing: Codable, Equatable, Hashable, Sendable {
    /// Set when the broker could not be read; `workers` is then empty and
    /// means nothing.
    public let error: String?
    /// The node's display name.
    public let name: String
    /// The broker's scope: its node id, else its state directory.
    public let nodeId: String
    /// Most recently active first.
    public let workers: [WorkerRow]
    public let workspaceId: String?

    public init(error: String? = nil, name: String, nodeId: String, workers: [WorkerRow], workspaceId: String? = nil) {
        self.error = error
        self.name = name
        self.nodeId = nodeId
        self.workers = workers
        self.workspaceId = workspaceId
    }

    enum CodingKeys: String, CodingKey {
        case error
        case name
        case nodeId = "node_id"
        case workers
        case workspaceId = "workspace_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.error = try c.decodeIfPresent(String.self, forKey: .error)
        self.name = try c.decode(String.self, forKey: .name)
        self.nodeId = try c.decode(String.self, forKey: .nodeId)
        self.workers = try c.decode([WorkerRow].self, forKey: .workers)
        self.workspaceId = try c.decodeIfPresent(String.self, forKey: .workspaceId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.error, forKey: .error)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.nodeId, forKey: .nodeId)
        try c.encode(self.workers, forKey: .workers)
        try c.encodeIfPresent(self.workspaceId, forKey: .workspaceId)
    }
}

/// The proof every caller call carries.
public struct CallerAuthParams: Codable, Equatable, Hashable, Sendable {
    /// The per-request credential. Omitted on a connection bound by
    /// `spawn_callers.authenticate`, which refuses it.
    public let callerName: String
    public let callerSecret: String?

    public init(callerName: String = "", callerSecret: String? = nil) {
        self.callerName = callerName
        self.callerSecret = callerSecret
    }

    enum CodingKeys: String, CodingKey {
        case callerName = "caller_name"
        case callerSecret = "caller_secret"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerName = try c.decodeIfPresent(String.self, forKey: .callerName) ?? ""
        self.callerSecret = try c.decodeIfPresent(String.self, forKey: .callerSecret)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.callerName, forKey: .callerName)
        try c.encodeIfPresent(self.callerSecret, forKey: .callerSecret)
    }
}

/// `spawn_callers.authenticate`: the challenge answered on the connection
/// that asked for it.
public struct CallerAuthenticateParams: Codable, Equatable, Hashable, Sendable {
    /// HMAC-SHA256 of the transcript, base64url without padding (43
    /// characters).
    public let authenticator: String
    /// `ch_` and 32 lowercase hex characters.
    public let challengeId: String

    public init(authenticator: String, challengeId: String) {
        self.authenticator = authenticator
        self.challengeId = challengeId
    }

    enum CodingKeys: String, CodingKey {
        case authenticator
        case challengeId = "challenge_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.authenticator = try c.decode(String.self, forKey: .authenticator)
        self.challengeId = try c.decode(String.self, forKey: .challengeId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.authenticator, forKey: .authenticator)
        try c.encode(self.challengeId, forKey: .challengeId)
    }
}

/// The caller this connection now acts as.
public struct CallerBound: Codable, Equatable, Hashable, Sendable {
    public let authorityGeneration: Int
    public let callerId: String
    public let callerName: String

    public init(authorityGeneration: Int, callerId: String, callerName: String) {
        self.authorityGeneration = authorityGeneration
        self.callerId = callerId
        self.callerName = callerName
    }

    enum CodingKeys: String, CodingKey {
        case authorityGeneration = "authority_generation"
        case callerId = "caller_id"
        case callerName = "caller_name"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.authorityGeneration = try c.decode(Int.self, forKey: .authorityGeneration)
        self.callerId = try c.decode(String.self, forKey: .callerId)
        self.callerName = try c.decode(String.self, forKey: .callerName)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.authorityGeneration, forKey: .authorityGeneration)
        try c.encode(self.callerId, forKey: .callerId)
        try c.encode(self.callerName, forKey: .callerName)
    }
}

/// A challenge bound to the calling connection. The client builds the
/// transcript (`docs/service-callers-auth.md` section 3) from these fields
/// and its own `caller.json`.
public struct CallerChallenge: Codable, Equatable, Hashable, Sendable {
    /// `ch_` and 32 lowercase hex characters.
    public let challengeId: String
    /// `issued_at_ms + 30000`.
    public let expiresAtMs: Int64
    public let issuedAtMs: Int64
    /// 32 random bytes, base64url without padding (43 characters).
    public let nonce: String
    /// Exactly 1: the transcript version byte.
    public let version: Int

    public init(challengeId: String, expiresAtMs: Int64, issuedAtMs: Int64, nonce: String, version: Int) {
        self.challengeId = challengeId
        self.expiresAtMs = expiresAtMs
        self.issuedAtMs = issuedAtMs
        self.nonce = nonce
        self.version = version
    }

    enum CodingKeys: String, CodingKey {
        case challengeId = "challenge_id"
        case expiresAtMs = "expires_at_ms"
        case issuedAtMs = "issued_at_ms"
        case nonce
        case version
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.challengeId = try c.decode(String.self, forKey: .challengeId)
        self.expiresAtMs = try c.decode(Int64.self, forKey: .expiresAtMs)
        self.issuedAtMs = try c.decode(Int64.self, forKey: .issuedAtMs)
        self.nonce = try c.decode(String.self, forKey: .nonce)
        self.version = try c.decode(Int.self, forKey: .version)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.challengeId, forKey: .challengeId)
        try c.encode(self.expiresAtMs, forKey: .expiresAtMs)
        try c.encode(self.issuedAtMs, forKey: .issuedAtMs)
        try c.encode(self.nonce, forKey: .nonce)
        try c.encode(self.version, forKey: .version)
    }
}

/// `spawn_callers.challenge`: the caller id from `caller.json`, `sc_` and
/// 16 lowercase hex characters. It is not a credential.
public struct CallerChallengeParams: Codable, Equatable, Hashable, Sendable {
    public let callerId: String

    public init(callerId: String) {
        self.callerId = callerId
    }

    enum CodingKeys: String, CodingKey {
        case callerId = "caller_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerId = try c.decode(String.self, forKey: .callerId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.callerId, forKey: .callerId)
    }
}

public struct CallerChanged: Codable, Equatable, Hashable, Sendable {
    public let caller: CallerSummary

    public init(caller: CallerSummary) {
        self.caller = caller
    }

    enum CodingKeys: String, CodingKey {
        case caller
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.caller = try c.decode(CallerSummary.self, forKey: .caller)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.caller, forKey: .caller)
    }
}

/// The person's decision on a pending provision or rotation.
public struct CallerDecideParams: Codable, Equatable, Hashable, Sendable {
    public let approved: Bool
    public let callerId: String
    public let callerSecret: String?

    public init(approved: Bool, callerId: String, callerSecret: String? = nil) {
        self.approved = approved
        self.callerId = callerId
        self.callerSecret = callerSecret
    }

    enum CodingKeys: String, CodingKey {
        case approved
        case callerId = "caller_id"
        case callerSecret = "caller_secret"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.approved = try c.decode(Bool.self, forKey: .approved)
        self.callerId = try c.decode(String.self, forKey: .callerId)
        self.callerSecret = try c.decodeIfPresent(String.self, forKey: .callerSecret)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.approved, forKey: .approved)
        try c.encode(self.callerId, forKey: .callerId)
        try c.encodeIfPresent(self.callerSecret, forKey: .callerSecret)
    }
}

/// The person's decision. An approval returns where Desktop wrote
/// `caller.json`, to the app alone; a rejection returns no path.
public struct CallerDecided: Codable, Equatable, Hashable, Sendable {
    public let caller: CallerSummary
    public let handoffPath: String?

    public init(caller: CallerSummary, handoffPath: String? = nil) {
        self.caller = caller
        self.handoffPath = handoffPath
    }

    enum CodingKeys: String, CodingKey {
        case caller
        case handoffPath = "handoff_path"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.caller = try c.decode(CallerSummary.self, forKey: .caller)
        self.handoffPath = try c.decodeIfPresent(String.self, forKey: .handoffPath)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.caller, forKey: .caller)
        try c.encodeIfPresent(self.handoffPath, forKey: .handoffPath)
    }
}

public struct CallerEnabledParams: Codable, Equatable, Hashable, Sendable {
    public let callerId: String
    public let callerSecret: String?
    public let enabled: Bool

    public init(callerId: String, callerSecret: String? = nil, enabled: Bool) {
        self.callerId = callerId
        self.callerSecret = callerSecret
        self.enabled = enabled
    }

    enum CodingKeys: String, CodingKey {
        case callerId = "caller_id"
        case callerSecret = "caller_secret"
        case enabled
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerId = try c.decode(String.self, forKey: .callerId)
        self.callerSecret = try c.decodeIfPresent(String.self, forKey: .callerSecret)
        self.enabled = try c.decode(Bool.self, forKey: .enabled)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.callerId, forKey: .callerId)
        try c.encodeIfPresent(self.callerSecret, forKey: .callerSecret)
        try c.encode(self.enabled, forKey: .enabled)
    }
}

/// The `message` of every service-caller error: one class per rule, never
/// any text of the request. `data.kind` and `data.retryable` come with it,
/// and `data.reason` where the core's `RefusalReason` names the rule.
public enum CallerErrorClass: String, Codable, CaseIterable, Hashable, Sendable {
    case callerDisabled = "caller_disabled"
    case callerExpired = "caller_expired"
    case secretRetired = "secret_retired"
    case accountMismatch = "account_mismatch"
    case workspaceMismatch = "workspace_mismatch"
    case generationMoved = "generation_moved"
    case notInLedger = "not_in_ledger"
    case requesterOther = "requester_other"
    case itemNotOwned = "item_not_owned"
    case harnessOutside = "harness_outside"
    case directoryOutside = "directory_outside"
    case peerUnreadable = "peer_unreadable"
    case peerUidMismatch = "peer_uid_mismatch"
    case peerInSessionTree = "peer_in_session_tree"
    case secretOnManagement = "secret_on_management"
    case notSignedIn = "not_signed_in"
    case registryUnreadable = "registry_unreadable"
    case storeFailed = "store_failed"
    case nodeUnavailable = "node_unavailable"
    case nodeOther = "node_other"
    case rateLimited = "rate_limited"
    case liveAgentCap = "live_agent_cap"
    case reservationFull = "reservation_full"
    case settlementInvalid = "settlement_invalid"
    case notFound = "not_found"
    case iteratorOpen = "iterator_open"
    case nameTaken = "name_taken"
    case invalidInput = "invalid_input"
    case publisherRegistrationFailed = "publisher_registration_failed"
    /// No such caller, or a wrong secret; the two read alike.
    case callerUnknown = "caller_unknown"
    /// This platform cannot check the calling process (Windows).
    case peerCheckUnavailable = "peer_check_unavailable"
    /// An app-only change from a peer the operating system has not attested
    /// as this app.
    case appAttestationUnavailable = "app_attestation_unavailable"
    /// The item was settled the other way; nothing changed.
    case settlementConflict = "settlement_conflict"
    /// `spawn_callers.decide` on a caller with nothing pending.
    case notPending = "not_pending"
    /// A wrong or absent challenge answer, an unknown caller, an expired,
    /// consumed or foreign challenge, a retired secret or a scope change;
    /// all read alike (`docs/service-callers-auth.md` section 5).
    case authFailed = "auth_failed"
    /// A caller method on a connection that has not authenticated.
    case callerUnbound = "caller_unbound"
    /// The connection's binding no longer holds: a rotation, revocation,
    /// disable, expiry, account change or `disconnect`.
    case bindingStale = "binding_stale"
    /// The bridge connection closed while the call was in flight.
    case connectionClosed = "connection_closed"
    /// `challenge` or `authenticate` on a bound or stale connection.
    case alreadyBound = "already_bound"
    /// `challenge` while the connection holds an unexpired challenge.
    case challengeOutstanding = "challenge_outstanding"
    /// Too many challenges outstanding for this caller id, or in total.
    case challengeCapacity = "challenge_capacity"
    /// Three attempts on this connection ended without a binding.
    case authLocked = "auth_locked"
    /// `challenge` or `authenticate` from a call with no bridge connection.
    case bindingUnavailable = "binding_unavailable"
    /// `caller_name` or `caller_secret` on a connection that has
    /// challenged or bound.
    case legacyCredentialRefused = "legacy_credential_refused"
    /// A management method on a connection that has challenged or bound.
    case externalConnection = "external_connection"
    /// A rotation could not write `caller.json` nor undo its registry
    /// write; the old record is put back at the next check.
    case rotationRollbackPending = "rotation_rollback_pending"
    /// A class this build does not know.
    case other

    /// A value this build does not know reads as `other`.
    public init(from decoder: Decoder) throws {
        self = CallerErrorClass(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .other
    }
}

public struct CallerIdParams: Codable, Equatable, Hashable, Sendable {
    public let callerId: String
    public let callerSecret: String?

    public init(callerId: String, callerSecret: String? = nil) {
        self.callerId = callerId
        self.callerSecret = callerSecret
    }

    enum CodingKeys: String, CodingKey {
        case callerId = "caller_id"
        case callerSecret = "caller_secret"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerId = try c.decode(String.self, forKey: .callerId)
        self.callerSecret = try c.decodeIfPresent(String.self, forKey: .callerSecret)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.callerId, forKey: .callerId)
        try c.encodeIfPresent(self.callerSecret, forKey: .callerSecret)
    }
}

public struct CallerIdentity: Codable, Equatable, Hashable, Sendable {
    public let baseUrl: String
    public let node: CallerNode
    public let publisher: CallerPublisher
    public let relaycastWorkspaceId: String
    public let workspaceId: String

    public init(baseUrl: String, node: CallerNode, publisher: CallerPublisher, relaycastWorkspaceId: String, workspaceId: String) {
        self.baseUrl = baseUrl
        self.node = node
        self.publisher = publisher
        self.relaycastWorkspaceId = relaycastWorkspaceId
        self.workspaceId = workspaceId
    }

    enum CodingKeys: String, CodingKey {
        case baseUrl = "base_url"
        case node
        case publisher
        case relaycastWorkspaceId = "relaycast_workspace_id"
        case workspaceId = "workspace_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.baseUrl = try c.decode(String.self, forKey: .baseUrl)
        self.node = try c.decode(CallerNode.self, forKey: .node)
        self.publisher = try c.decode(CallerPublisher.self, forKey: .publisher)
        self.relaycastWorkspaceId = try c.decode(String.self, forKey: .relaycastWorkspaceId)
        self.workspaceId = try c.decode(String.self, forKey: .workspaceId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.baseUrl, forKey: .baseUrl)
        try c.encode(self.node, forKey: .node)
        try c.encode(self.publisher, forKey: .publisher)
        try c.encode(self.relaycastWorkspaceId, forKey: .relaycastWorkspaceId)
        try c.encode(self.workspaceId, forKey: .workspaceId)
    }
}

public struct CallerList: Codable, Equatable, Hashable, Sendable {
    public let callers: [CallerSummary]

    public init(callers: [CallerSummary]) {
        self.callers = callers
    }

    enum CodingKeys: String, CodingKey {
        case callers
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callers = try c.decode([CallerSummary].self, forKey: .callers)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.callers, forKey: .callers)
    }
}

/// Management params carry `caller_secret` only so that its presence is
/// refused (`management_peer`); it is never read as proof.
public struct CallerListParams: Codable, Equatable, Hashable, Sendable {
    public let callerSecret: String?

    public init(callerSecret: String? = nil) {
        self.callerSecret = callerSecret
    }

    enum CodingKeys: String, CodingKey {
        case callerSecret = "caller_secret"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerSecret = try c.decodeIfPresent(String.self, forKey: .callerSecret)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.callerSecret, forKey: .callerSecret)
    }
}

/// This computer's own spawn node, as `spawn.invoke` accepts it.
public struct CallerNode: Codable, Equatable, Hashable, Sendable {
    public let id: String
    public let name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case id
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.name, forKey: .name)
    }
}

public struct CallerProvisionParams: Codable, Equatable, Hashable, Sendable {
    public let callerSecret: String?
    public let directoryRoots: [String]
    public let expiresInDays: Int?
    public let handoffPath: String?
    public let harnesses: [String]
    public let name: String

    public init(callerSecret: String? = nil, directoryRoots: [String], expiresInDays: Int? = nil, handoffPath: String? = nil, harnesses: [String], name: String) {
        self.callerSecret = callerSecret
        self.directoryRoots = directoryRoots
        self.expiresInDays = expiresInDays
        self.handoffPath = handoffPath
        self.harnesses = harnesses
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case callerSecret = "caller_secret"
        case directoryRoots = "directory_roots"
        case expiresInDays = "expires_in_days"
        case handoffPath = "handoff_path"
        case harnesses
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerSecret = try c.decodeIfPresent(String.self, forKey: .callerSecret)
        self.directoryRoots = try c.decode([String].self, forKey: .directoryRoots)
        self.expiresInDays = try c.decodeIfPresent(Int.self, forKey: .expiresInDays)
        self.handoffPath = try c.decodeIfPresent(String.self, forKey: .handoffPath)
        self.harnesses = try c.decode([String].self, forKey: .harnesses)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.callerSecret, forKey: .callerSecret)
        try c.encode(self.directoryRoots, forKey: .directoryRoots)
        try c.encodeIfPresent(self.expiresInDays, forKey: .expiresInDays)
        try c.encodeIfPresent(self.handoffPath, forKey: .handoffPath)
        try c.encode(self.harnesses, forKey: .harnesses)
        try c.encode(self.name, forKey: .name)
    }
}

/// The caller, and where its `caller.json` was written. A provision that
/// waits for the person returns the caller alone: no path, secret or
/// descriptor; its `caller_id` is the key `spawn_callers.decide` takes.
public struct CallerProvisioned: Codable, Equatable, Hashable, Sendable {
    public let caller: CallerSummary
    public let handoffPath: String?

    public init(caller: CallerSummary, handoffPath: String? = nil) {
        self.caller = caller
        self.handoffPath = handoffPath
    }

    enum CodingKeys: String, CodingKey {
        case caller
        case handoffPath = "handoff_path"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.caller = try c.decode(CallerSummary.self, forKey: .caller)
        self.handoffPath = try c.decodeIfPresent(String.self, forKey: .handoffPath)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.caller, forKey: .caller)
        try c.encodeIfPresent(self.handoffPath, forKey: .handoffPath)
    }
}

/// A caller's publisher identity: its Relaycast agent.
public struct CallerPublisher: Codable, Equatable, Hashable, Sendable {
    public let id: String
    public let name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case id
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.name, forKey: .name)
    }
}

/// Who asked for a caller's newest provision or rotation.
public enum CallerRequester: String, Codable, CaseIterable, Hashable, Sendable {
    case app
    case probe

    /// A value this build does not know reads as `probe`.
    public init(from decoder: Decoder) throws {
        self = CallerRequester(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .probe
    }
}

public struct CallerRotateParams: Codable, Equatable, Hashable, Sendable {
    public let callerId: String
    public let callerSecret: String?
    public let handoffPath: String?
    public let overlapSeconds: Int?

    public init(callerId: String, callerSecret: String? = nil, handoffPath: String? = nil, overlapSeconds: Int? = nil) {
        self.callerId = callerId
        self.callerSecret = callerSecret
        self.handoffPath = handoffPath
        self.overlapSeconds = overlapSeconds
    }

    enum CodingKeys: String, CodingKey {
        case callerId = "caller_id"
        case callerSecret = "caller_secret"
        case handoffPath = "handoff_path"
        case overlapSeconds = "overlap_seconds"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerId = try c.decode(String.self, forKey: .callerId)
        self.callerSecret = try c.decodeIfPresent(String.self, forKey: .callerSecret)
        self.handoffPath = try c.decodeIfPresent(String.self, forKey: .handoffPath)
        self.overlapSeconds = try c.decodeIfPresent(Int.self, forKey: .overlapSeconds)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.callerId, forKey: .callerId)
        try c.encodeIfPresent(self.callerSecret, forKey: .callerSecret)
        try c.encodeIfPresent(self.handoffPath, forKey: .handoffPath)
        try c.encodeIfPresent(self.overlapSeconds, forKey: .overlapSeconds)
    }
}

/// A rotation. While it is pending it returns no path, and
/// `old_secret_retires_at` is null.
public struct CallerRotated: Codable, Equatable, Hashable, Sendable {
    public let caller: CallerSummary
    public let handoffPath: String?
    public let oldSecretRetiresAt: String?

    public init(caller: CallerSummary, handoffPath: String? = nil, oldSecretRetiresAt: String? = nil) {
        self.caller = caller
        self.handoffPath = handoffPath
        self.oldSecretRetiresAt = oldSecretRetiresAt
    }

    enum CodingKeys: String, CodingKey {
        case caller
        case handoffPath = "handoff_path"
        case oldSecretRetiresAt = "old_secret_retires_at"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.caller = try c.decode(CallerSummary.self, forKey: .caller)
        self.handoffPath = try c.decodeIfPresent(String.self, forKey: .handoffPath)
        self.oldSecretRetiresAt = try c.decodeIfPresent(String.self, forKey: .oldSecretRetiresAt)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.caller, forKey: .caller)
        try c.encodeIfPresent(self.handoffPath, forKey: .handoffPath)
        try c.encode(self.oldSecretRetiresAt, forKey: .oldSecretRetiresAt)
    }
}

/// Where a caller stands. A `pending_*` caller waits for the person's
/// decision in Settings (`spawn_callers.decide`).
public enum CallerState: String, Codable, CaseIterable, Hashable, Sendable {
    case enabled
    case disabled
    case expired
    /// Asked for by the probe; nothing registered, no secret, no file.
    case pendingProvision = "pending_provision"
    /// A rotation asked for by the probe; the current secret still works.
    case pendingRotation = "pending_rotation"

    /// A value this build does not know reads as `disabled`.
    public init(from decoder: Decoder) throws {
        self = CallerState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .disabled
    }
}

/// One caller as the person sees it. No secret, hash or token.
public struct CallerSummary: Codable, Equatable, Hashable, Sendable {
    public let callerId: String
    /// RFC 3339.
    public let createdAt: String
    /// The resolved folder roots.
    public let directoryRoots: [String]
    public let enabled: Bool
    public let expiresAt: String
    public let harnesses: [String]
    public let name: String
    public let ownsOnly: Bool
    /// The publisher identity; its `id` is empty until a pending provision
    /// is approved.
    public let publisher: CallerPublisher
    /// RFC 3339.
    public let requestedAt: String
    public let requestedBy: CallerRequester
    public let rotatedAt: String?
    /// How many secrets are accepted now (none while a provision is
    /// pending, two during an overlap).
    public let secretsLive: Int
    public let state: CallerState

    public init(callerId: String, createdAt: String, directoryRoots: [String], enabled: Bool, expiresAt: String, harnesses: [String], name: String, ownsOnly: Bool, publisher: CallerPublisher, requestedAt: String, requestedBy: CallerRequester, rotatedAt: String? = nil, secretsLive: Int, state: CallerState) {
        self.callerId = callerId
        self.createdAt = createdAt
        self.directoryRoots = directoryRoots
        self.enabled = enabled
        self.expiresAt = expiresAt
        self.harnesses = harnesses
        self.name = name
        self.ownsOnly = ownsOnly
        self.publisher = publisher
        self.requestedAt = requestedAt
        self.requestedBy = requestedBy
        self.rotatedAt = rotatedAt
        self.secretsLive = secretsLive
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case callerId = "caller_id"
        case createdAt = "created_at"
        case directoryRoots = "directory_roots"
        case enabled
        case expiresAt = "expires_at"
        case harnesses
        case name
        case ownsOnly = "owns_only"
        case publisher
        case requestedAt = "requested_at"
        case requestedBy = "requested_by"
        case rotatedAt = "rotated_at"
        case secretsLive = "secrets_live"
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerId = try c.decode(String.self, forKey: .callerId)
        self.createdAt = try c.decode(String.self, forKey: .createdAt)
        self.directoryRoots = try c.decode([String].self, forKey: .directoryRoots)
        self.enabled = try c.decode(Bool.self, forKey: .enabled)
        self.expiresAt = try c.decode(String.self, forKey: .expiresAt)
        self.harnesses = try c.decode([String].self, forKey: .harnesses)
        self.name = try c.decode(String.self, forKey: .name)
        self.ownsOnly = try c.decode(Bool.self, forKey: .ownsOnly)
        self.publisher = try c.decode(CallerPublisher.self, forKey: .publisher)
        self.requestedAt = try c.decode(String.self, forKey: .requestedAt)
        self.requestedBy = try c.decode(CallerRequester.self, forKey: .requestedBy)
        self.rotatedAt = try c.decodeIfPresent(String.self, forKey: .rotatedAt)
        self.secretsLive = try c.decode(Int.self, forKey: .secretsLive)
        self.state = try c.decode(CallerState.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.callerId, forKey: .callerId)
        try c.encode(self.createdAt, forKey: .createdAt)
        try c.encode(self.directoryRoots, forKey: .directoryRoots)
        try c.encode(self.enabled, forKey: .enabled)
        try c.encode(self.expiresAt, forKey: .expiresAt)
        try c.encode(self.harnesses, forKey: .harnesses)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.ownsOnly, forKey: .ownsOnly)
        try c.encode(self.publisher, forKey: .publisher)
        try c.encode(self.requestedAt, forKey: .requestedAt)
        try c.encode(self.requestedBy, forKey: .requestedBy)
        try c.encode(self.rotatedAt, forKey: .rotatedAt)
        try c.encode(self.secretsLive, forKey: .secretsLive)
        try c.encode(self.state, forKey: .state)
    }
}

/// Local capture progress while sessions are prepared for upload.
public struct CaptureProgress: Codable, Equatable, Hashable, Sendable {
    /// `scanning`, `capture_paused`, `watching`, …: the probe's phase.
    public let phase: String
    public let processedFiles: Int
    public let sessionsCaptured: Int
    /// The history source being read (`codex`, `claude`), or empty.
    public let source: String
    public let totalFiles: Int?

    public init(phase: String, processedFiles: Int, sessionsCaptured: Int, source: String, totalFiles: Int? = nil) {
        self.phase = phase
        self.processedFiles = processedFiles
        self.sessionsCaptured = sessionsCaptured
        self.source = source
        self.totalFiles = totalFiles
    }

    enum CodingKeys: String, CodingKey {
        case phase
        case processedFiles = "processed_files"
        case sessionsCaptured = "sessions_captured"
        case source
        case totalFiles = "total_files"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.phase = try c.decode(String.self, forKey: .phase)
        self.processedFiles = try c.decode(Int.self, forKey: .processedFiles)
        self.sessionsCaptured = try c.decode(Int.self, forKey: .sessionsCaptured)
        self.source = try c.decode(String.self, forKey: .source)
        self.totalFiles = try c.decodeIfPresent(Int.self, forKey: .totalFiles)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.phase, forKey: .phase)
        try c.encode(self.processedFiles, forKey: .processedFiles)
        try c.encode(self.sessionsCaptured, forKey: .sessionsCaptured)
        try c.encode(self.source, forKey: .source)
        try c.encode(self.totalFiles, forKey: .totalFiles)
    }
}

public struct CapyBinding: Codable, Equatable, Hashable, Sendable {
    /// Present only once `state` is `bound`.
    public let agent: String?
    public let state: CapyBindingState

    public init(agent: String? = nil, state: CapyBindingState) {
        self.agent = agent
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case agent
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agent = try c.decodeIfPresent(String.self, forKey: .agent)
        self.state = try c.decode(CapyBindingState.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agent, forKey: .agent)
        try c.encode(self.state, forKey: .state)
    }
}

public enum CapyBindingState: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    case pending
    case bound
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [CapyBindingState] = [.pending, .bound]

    public init(rawValue: String) {
        switch rawValue {
        case "pending": self = .pending
        case "bound": self = .bound
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .pending: return "pending"
        case .bound: return "bound"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

public struct CapyProject: Codable, Equatable, Hashable, Sendable {
    public let id: String
    public let name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case id
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.name, forKey: .name)
    }
}

public struct CapyProjects: Codable, Equatable, Hashable, Sendable {
    public let nextCursor: String?
    public let projects: [CapyProject]
    public let truncated: Bool

    public init(nextCursor: String? = nil, projects: [CapyProject], truncated: Bool) {
        self.nextCursor = nextCursor
        self.projects = projects
        self.truncated = truncated
    }

    enum CodingKeys: String, CodingKey {
        case nextCursor = "next_cursor"
        case projects
        case truncated
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.nextCursor = try c.decodeIfPresent(String.self, forKey: .nextCursor)
        self.projects = try c.decode([CapyProject].self, forKey: .projects)
        self.truncated = try c.decode(Bool.self, forKey: .truncated)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.nextCursor, forKey: .nextCursor)
        try c.encode(self.projects, forKey: .projects)
        try c.encode(self.truncated, forKey: .truncated)
    }
}

public struct CapyProjectsParams: Codable, Equatable, Hashable, Sendable {
    /// Continue a truncated Cloud project listing.
    public let cursor: String?

    public init(cursor: String? = nil) {
        self.cursor = cursor
    }

    enum CodingKeys: String, CodingKey {
        case cursor
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.cursor = try c.decodeIfPresent(String.self, forKey: .cursor)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.cursor, forKey: .cursor)
    }
}

public enum CapyPullRequestAuthor: String, Codable, CaseIterable, Hashable, Sendable {
    case user
    case capy
}

public struct CapyThreadSpawn: Codable, Equatable, Hashable, Sendable {
    public let binding: CapyBinding
    public let status: String
    public let threadId: String
    public let title: String?

    public init(binding: CapyBinding, status: String, threadId: String, title: String? = nil) {
        self.binding = binding
        self.status = status
        self.threadId = threadId
        self.title = title
    }

    enum CodingKeys: String, CodingKey {
        case binding
        case status
        case threadId = "thread_id"
        case title
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.binding = try c.decode(CapyBinding.self, forKey: .binding)
        self.status = try c.decode(String.self, forKey: .status)
        self.threadId = try c.decode(String.self, forKey: .threadId)
        self.title = try c.decodeIfPresent(String.self, forKey: .title)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.binding, forKey: .binding)
        try c.encode(self.status, forKey: .status)
        try c.encode(self.threadId, forKey: .threadId)
        try c.encode(self.title, forKey: .title)
    }
}

public struct CapyThreadSpawnGetParams: Codable, Equatable, Hashable, Sendable {
    public let threadId: String

    public init(threadId: String) {
        self.threadId = threadId
    }

    enum CodingKeys: String, CodingKey {
        case threadId = "thread_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.threadId = try c.decode(String.self, forKey: .threadId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.threadId, forKey: .threadId)
    }
}

public struct CapyThreadSpawnParams: Codable, Equatable, Hashable, Sendable {
    /// A durable id for this UI operation. Cloud makes the provider request
    /// id from this, the workspace and the signed-in person.
    public let clientRequestId: String
    /// The Capy model to run, such as `anthropic/claude-sonnet-5-5`.
    /// Required: Capy has no default when the caller gives none.
    public let model: String
    public let projectId: String
    public let pullRequestAuthor: CapyPullRequestAuthor?
    /// A relay agent name to receive the result or blocker.
    public let reportTo: String?
    public let task: String

    public init(clientRequestId: String, model: String, projectId: String, pullRequestAuthor: CapyPullRequestAuthor? = nil, reportTo: String? = nil, task: String) {
        self.clientRequestId = clientRequestId
        self.model = model
        self.projectId = projectId
        self.pullRequestAuthor = pullRequestAuthor
        self.reportTo = reportTo
        self.task = task
    }

    enum CodingKeys: String, CodingKey {
        case clientRequestId = "client_request_id"
        case model
        case projectId = "project_id"
        case pullRequestAuthor = "pull_request_author"
        case reportTo = "report_to"
        case task
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.clientRequestId = try c.decode(String.self, forKey: .clientRequestId)
        self.model = try c.decode(String.self, forKey: .model)
        self.projectId = try c.decode(String.self, forKey: .projectId)
        self.pullRequestAuthor = try c.decodeIfPresent(CapyPullRequestAuthor.self, forKey: .pullRequestAuthor)
        self.reportTo = try c.decodeIfPresent(String.self, forKey: .reportTo)
        self.task = try c.decode(String.self, forKey: .task)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.clientRequestId, forKey: .clientRequestId)
        try c.encode(self.model, forKey: .model)
        try c.encode(self.projectId, forKey: .projectId)
        try c.encodeIfPresent(self.pullRequestAuthor, forKey: .pullRequestAuthor)
        try c.encodeIfPresent(self.reportTo, forKey: .reportTo)
        try c.encode(self.task, forKey: .task)
    }
}

public struct ChatAnswer: Codable, Equatable, Hashable, Sendable {
    /// `false` when the conversation was cleared or the person signed out
    /// meanwhile.
    public let answered: Bool
    public let conversation: ChatConversation

    public init(answered: Bool, conversation: ChatConversation) {
        self.answered = answered
        self.conversation = conversation
    }

    enum CodingKeys: String, CodingKey {
        case answered
        case conversation
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.answered = try c.decode(Bool.self, forKey: .answered)
        self.conversation = try c.decode(ChatConversation.self, forKey: .conversation)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.answered, forKey: .answered)
        try c.encode(self.conversation, forKey: .conversation)
    }
}

/// The saved conversation for the signed-in account.
public struct ChatConversation: Codable, Equatable, Hashable, Sendable {
    public let messages: [ConversationTurn]
    /// A question is out.
    public let sending: Bool

    public init(messages: [ConversationTurn], sending: Bool) {
        self.messages = messages
        self.sending = sending
    }

    enum CodingKeys: String, CodingKey {
        case messages
        case sending
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.messages = try c.decode([ConversationTurn].self, forKey: .messages)
        self.sending = try c.decode(Bool.self, forKey: .sending)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.messages, forKey: .messages)
        try c.encode(self.sending, forKey: .sending)
    }
}

public struct ChatHistoryParams: Codable, Equatable, Hashable, Sendable {
    /// The previous page's `next_cursor`.
    public let cursor: String?
    public let sessionId: String
    public let source: String?

    public init(cursor: String? = nil, sessionId: String, source: String? = nil) {
        self.cursor = cursor
        self.sessionId = sessionId
        self.source = source
    }

    enum CodingKeys: String, CodingKey {
        case cursor
        case sessionId = "session_id"
        case source
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.cursor = try c.decodeIfPresent(String.self, forKey: .cursor)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
        self.source = try c.decodeIfPresent(String.self, forKey: .source)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.cursor, forKey: .cursor)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encodeIfPresent(self.source, forKey: .source)
    }
}

public struct ChatSendParams: Codable, Equatable, Hashable, Sendable {
    /// 1–12,000 characters.
    public let text: String

    public init(text: String) {
        self.text = text
    }

    enum CodingKeys: String, CodingKey {
        case text
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.text = try c.decode(String.self, forKey: .text)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.text, forKey: .text)
    }
}

/// `claude_account.add`: the folder another Claude account signs in to.
/// Agent Relay watches it already, as a `.claude-<n>` beside the default.
public struct ClaudeAccountAdded: Codable, Equatable, Hashable, Sendable {
    public let path: String

    public init(path: String) {
        self.path = path
    }

    enum CodingKeys: String, CodingKey {
        case path
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.path = try c.decode(String.self, forKey: .path)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.path, forKey: .path)
    }
}

/// Health of the Claude Code cloud-session source, credential-free.
public struct ClaudeCloudHealth: Codable, Equatable, Hashable, Sendable {
    /// When this source was last checked, in Unix milliseconds.
    public let atMs: Int64?
    /// Claude Code's own sign-in would resume cloud sessions, and this
    /// computer can open it (`claude_cloud.sign_in`): Settings offers
    /// "Sign in to Claude Code".
    public let claudeCodeSignIn: Bool?
    /// The macOS OSStatus from a failed Keychain read, when one caused it.
    public let keychainErrorCode: Int?
    /// Its most recent successful listing, retained across later failures.
    public let lastSuccessMs: Int64?
    /// Plain-language cause and next step when not working.
    public let reason: String?
    public let state: ClaudeCloudHealthState

    public init(atMs: Int64? = nil, claudeCodeSignIn: Bool? = nil, keychainErrorCode: Int? = nil, lastSuccessMs: Int64? = nil, reason: String? = nil, state: ClaudeCloudHealthState) {
        self.atMs = atMs
        self.claudeCodeSignIn = claudeCodeSignIn
        self.keychainErrorCode = keychainErrorCode
        self.lastSuccessMs = lastSuccessMs
        self.reason = reason
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case atMs = "at_ms"
        case claudeCodeSignIn = "claude_code_sign_in"
        case keychainErrorCode = "keychain_error_code"
        case lastSuccessMs = "last_success_ms"
        case reason
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.atMs = try c.decodeIfPresent(Int64.self, forKey: .atMs)
        self.claudeCodeSignIn = try c.decodeIfPresent(Bool.self, forKey: .claudeCodeSignIn)
        self.keychainErrorCode = try c.decodeIfPresent(Int.self, forKey: .keychainErrorCode)
        self.lastSuccessMs = try c.decodeIfPresent(Int64.self, forKey: .lastSuccessMs)
        self.reason = try c.decodeIfPresent(String.self, forKey: .reason)
        self.state = try c.decode(ClaudeCloudHealthState.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.atMs, forKey: .atMs)
        try c.encodeIfPresent(self.claudeCodeSignIn, forKey: .claudeCodeSignIn)
        try c.encodeIfPresent(self.keychainErrorCode, forKey: .keychainErrorCode)
        try c.encodeIfPresent(self.lastSuccessMs, forKey: .lastSuccessMs)
        try c.encodeIfPresent(self.reason, forKey: .reason)
        try c.encode(self.state, forKey: .state)
    }
}

public enum ClaudeCloudHealthState: String, Codable, CaseIterable, Hashable, Sendable {
    case working
    case checking
    case blocked
    case needsAttention = "needs_attention"

    /// A value this build does not know reads as `checking`.
    public init(from decoder: Decoder) throws {
        self = ClaudeCloudHealthState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .checking
    }
}

/// One watched Claude Code config folder.
public struct ClaudeConfigDir: Codable, Equatable, Hashable, Sendable {
    /// Why it is watched: `default` (the desktop's own), `sibling` (a
    /// `.claude-<name>` folder beside it), `environment`
    /// (`AGENT_RELAY_CLAUDE_CONFIG_DIRS`), `added` (in Settings) or
    /// `running` (a running Claude Code session's `CLAUDE_CONFIG_DIR`).
    public let origin: String
    public let path: String
    /// Its sessions may be put on the relay and uploaded. An unshared
    /// folder's sessions are not listed and never uploaded.
    public let shared: Bool

    public init(origin: String, path: String, shared: Bool) {
        self.origin = origin
        self.path = path
        self.shared = shared
    }

    enum CodingKeys: String, CodingKey {
        case origin
        case path
        case shared
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.origin = try c.decode(String.self, forKey: .origin)
        self.path = try c.decode(String.self, forKey: .path)
        self.shared = try c.decode(Bool.self, forKey: .shared)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.origin, forKey: .origin)
        try c.encode(self.path, forKey: .path)
        try c.encode(self.shared, forKey: .shared)
    }
}

/// A change to one watched Claude Code config folder. Each choice is
/// optional; one left out is unchanged.
public struct ClaudeConfigDirChange: Codable, Equatable, Hashable, Sendable {
    /// The folder, as `claude_config_dirs` lists it.
    public let path: String
    public let shared: Bool?

    public init(path: String, shared: Bool? = nil) {
        self.path = path
        self.shared = shared
    }

    enum CodingKeys: String, CodingKey {
        case path
        case shared
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.path = try c.decode(String.self, forKey: .path)
        self.shared = try c.decodeIfPresent(Bool.self, forKey: .shared)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.path, forKey: .path)
        try c.encodeIfPresent(self.shared, forKey: .shared)
    }
}

public struct ClaudeDeliveryChanged: Codable, Equatable, Hashable, Sendable {
    public let changed: Bool

    public init(changed: Bool) {
        self.changed = changed
    }

    enum CodingKeys: String, CodingKey {
        case changed
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.changed = try c.decode(Bool.self, forKey: .changed)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.changed, forKey: .changed)
    }
}

public struct ClaudeDeliverySession: Codable, Equatable, Hashable, Sendable {
    public let agent: String
    /// `false` means Ask first for every message to this session.
    public let direct: Bool
    public let id: String
    public let title: String

    public init(agent: String, direct: Bool, id: String, title: String) {
        self.agent = agent
        self.direct = direct
        self.id = id
        self.title = title
    }

    enum CodingKeys: String, CodingKey {
        case agent
        case direct
        case id
        case title
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agent = try c.decode(String.self, forKey: .agent)
        self.direct = try c.decode(Bool.self, forKey: .direct)
        self.id = try c.decode(String.self, forKey: .id)
        self.title = try c.decode(String.self, forKey: .title)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agent, forKey: .agent)
        try c.encode(self.direct, forKey: .direct)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.title, forKey: .title)
    }
}

public struct ClaudeDeliveryStatus: Codable, Equatable, Hashable, Sendable {
    public let allowedSenders: [ClaudeSender]
    public let held: [ClaudeHeldDelivery]
    /// The organization holds every message from a sender who is not one of
    /// its admins, in every harness (`claude_delivery_policy`): while true,
    /// held messages may be approved one by one, but no sender can be
    /// allowed for good. Absent when no such rule applies.
    public let organizationHold: Bool?
    public let restricted: Bool
    public let sessions: [ClaudeDeliverySession]

    public init(allowedSenders: [ClaudeSender], held: [ClaudeHeldDelivery], organizationHold: Bool? = nil, restricted: Bool, sessions: [ClaudeDeliverySession]) {
        self.allowedSenders = allowedSenders
        self.held = held
        self.organizationHold = organizationHold
        self.restricted = restricted
        self.sessions = sessions
    }

    enum CodingKeys: String, CodingKey {
        case allowedSenders = "allowed_senders"
        case held
        case organizationHold = "organization_hold"
        case restricted
        case sessions
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.allowedSenders = try c.decode([ClaudeSender].self, forKey: .allowedSenders)
        self.held = try c.decode([ClaudeHeldDelivery].self, forKey: .held)
        self.organizationHold = try c.decodeIfPresent(Bool.self, forKey: .organizationHold)
        self.restricted = try c.decode(Bool.self, forKey: .restricted)
        self.sessions = try c.decode([ClaudeDeliverySession].self, forKey: .sessions)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.allowedSenders, forKey: .allowedSenders)
        try c.encode(self.held, forKey: .held)
        try c.encodeIfPresent(self.organizationHold, forKey: .organizationHold)
        try c.encode(self.restricted, forKey: .restricted)
        try c.encode(self.sessions, forKey: .sessions)
    }
}

public struct ClaudeHeldDelivery: Codable, Equatable, Hashable, Sendable {
    public let agent: String
    public let heldAtMs: Int64
    public let id: String
    public let sender: String
    public let senderName: String
    public let sessionId: String
    public let text: String

    public init(agent: String, heldAtMs: Int64, id: String, sender: String, senderName: String, sessionId: String, text: String) {
        self.agent = agent
        self.heldAtMs = heldAtMs
        self.id = id
        self.sender = sender
        self.senderName = senderName
        self.sessionId = sessionId
        self.text = text
    }

    enum CodingKeys: String, CodingKey {
        case agent
        case heldAtMs = "held_at_ms"
        case id
        case sender
        case senderName = "sender_name"
        case sessionId = "session_id"
        case text
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agent = try c.decode(String.self, forKey: .agent)
        self.heldAtMs = try c.decode(Int64.self, forKey: .heldAtMs)
        self.id = try c.decode(String.self, forKey: .id)
        self.sender = try c.decode(String.self, forKey: .sender)
        self.senderName = try c.decode(String.self, forKey: .senderName)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
        self.text = try c.decode(String.self, forKey: .text)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agent, forKey: .agent)
        try c.encode(self.heldAtMs, forKey: .heldAtMs)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.sender, forKey: .sender)
        try c.encode(self.senderName, forKey: .senderName)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.text, forKey: .text)
    }
}

public struct ClaudeHeldParams: Codable, Equatable, Hashable, Sendable {
    public let id: String

    public init(id: String) {
        self.id = id
    }

    enum CodingKeys: String, CodingKey {
        case id
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
    }
}

public struct ClaudeRestrictionParams: Codable, Equatable, Hashable, Sendable {
    public let restricted: Bool

    public init(restricted: Bool) {
        self.restricted = restricted
    }

    enum CodingKeys: String, CodingKey {
        case restricted
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.restricted = try c.decode(Bool.self, forKey: .restricted)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.restricted, forKey: .restricted)
    }
}

public struct ClaudeSender: Codable, Equatable, Hashable, Sendable {
    public let address: String
    public let name: String

    public init(address: String, name: String) {
        self.address = address
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case address
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.address = try c.decode(String.self, forKey: .address)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.address, forKey: .address)
        try c.encode(self.name, forKey: .name)
    }
}

public struct ClaudeSenderDeliveryParams: Codable, Equatable, Hashable, Sendable {
    public let allowed: Bool
    public let name: String
    public let sender: String

    public init(allowed: Bool, name: String, sender: String) {
        self.allowed = allowed
        self.name = name
        self.sender = sender
    }

    enum CodingKeys: String, CodingKey {
        case allowed
        case name
        case sender
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.allowed = try c.decode(Bool.self, forKey: .allowed)
        self.name = try c.decode(String.self, forKey: .name)
        self.sender = try c.decode(String.self, forKey: .sender)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.allowed, forKey: .allowed)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.sender, forKey: .sender)
    }
}

public struct ClaudeSessionDeliveryParams: Codable, Equatable, Hashable, Sendable {
    public let direct: Bool
    public let sessionId: String

    public init(direct: Bool, sessionId: String) {
        self.direct = direct
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case direct
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.direct = try c.decode(Bool.self, forKey: .direct)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.direct, forKey: .direct)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

/// One page of an uploaded session, newest entries first, as the local
/// reader's entries.
public struct CloudTranscriptPage: Codable, Equatable, Hashable, Sendable {
    public let entries: [LocalTranscriptEntry]
    /// Where the next, older page starts; absent at the session's start.
    public let nextCursor: String?

    public init(entries: [LocalTranscriptEntry], nextCursor: String? = nil) {
        self.entries = entries
        self.nextCursor = nextCursor
    }

    enum CodingKeys: String, CodingKey {
        case entries
        case nextCursor = "next_cursor"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.entries = try c.decode([LocalTranscriptEntry].self, forKey: .entries)
        self.nextCursor = try c.decodeIfPresent(String.self, forKey: .nextCursor)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.entries, forKey: .entries)
        try c.encode(self.nextCursor, forKey: .nextCursor)
    }
}

/// `sessions.cloud_transcript`'s parameters.
public struct CloudTranscriptParams: Codable, Equatable, Hashable, Sendable {
    /// Continues from where an earlier page ended.
    public let cursor: String?
    /// At most this many events, newest first; 200 when absent, 1000 at most.
    public let limit: Int?
    /// The uploaded session, as the roster names it.
    public let sessionId: String

    public init(cursor: String? = nil, limit: Int? = nil, sessionId: String) {
        self.cursor = cursor
        self.limit = limit
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case cursor
        case limit
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.cursor = try c.decodeIfPresent(String.self, forKey: .cursor)
        self.limit = try c.decodeIfPresent(Int.self, forKey: .limit)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.cursor, forKey: .cursor)
        try c.encodeIfPresent(self.limit, forKey: .limit)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

/// `codex_account.add`: the home (`CODEX_HOME`) another Codex account signs
/// in to. Agent Relay watches it once it holds the login, as a `.codex-<n>`
/// beside the default, shared unless turned off.
public struct CodexAccountAdded: Codable, Equatable, Hashable, Sendable {
    public let path: String

    public init(path: String) {
        self.path = path
    }

    enum CodingKeys: String, CodingKey {
        case path
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.path = try c.decode(String.self, forKey: .path)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.path, forKey: .path)
    }
}

/// One watched Codex home (`CODEX_HOME`).
public struct CodexHome: Codable, Equatable, Hashable, Sendable {
    /// Why it is watched: `default` (`CODEX_HOME`, else `~/.codex`),
    /// `sibling` (a `.codex-<name>` folder beside it holding Codex state or
    /// a login), `environment` (`AGENT_RELAY_CODEX_HOMES`), `added` (in
    /// Settings) or `running` (a running Codex's `CODEX_HOME`).
    public let origin: String
    public let path: String
    /// Its sessions may be put on the relay. On unless turned off.
    public let shared: Bool

    public init(origin: String, path: String, shared: Bool) {
        self.origin = origin
        self.path = path
        self.shared = shared
    }

    enum CodingKeys: String, CodingKey {
        case origin
        case path
        case shared
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.origin = try c.decode(String.self, forKey: .origin)
        self.path = try c.decode(String.self, forKey: .path)
        self.shared = try c.decode(Bool.self, forKey: .shared)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.origin, forKey: .origin)
        try c.encode(self.path, forKey: .path)
        try c.encode(self.shared, forKey: .shared)
    }
}

/// A change to one watched Codex home. Each choice is optional; one left
/// out is unchanged.
public struct CodexHomeChange: Codable, Equatable, Hashable, Sendable {
    /// The home, as `codex_homes` lists it.
    public let path: String
    public let shared: Bool?

    public init(path: String, shared: Bool? = nil) {
        self.path = path
        self.shared = shared
    }

    enum CodingKeys: String, CodingKey {
        case path
        case shared
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.path = try c.decode(String.self, forKey: .path)
        self.shared = try c.decodeIfPresent(Bool.self, forKey: .shared)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.path, forKey: .path)
        try c.encodeIfPresent(self.shared, forKey: .shared)
    }
}

public struct ConnectWorkspaceParams: Codable, Equatable, Hashable, Sendable {
    /// The Agent Relay (Cloud) workspace, a UUID.
    public let workspaceId: String

    public init(workspaceId: String) {
        self.workspaceId = workspaceId
    }

    enum CodingKeys: String, CodingKey {
        case workspaceId = "workspace_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.workspaceId = try c.decode(String.self, forKey: .workspaceId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.workspaceId, forKey: .workspaceId)
    }
}

/// What the cache shows.
public enum ContractorAvailability: String, Codable, CaseIterable, Hashable, Sendable {
    case ready
    /// Nobody is signed in.
    case dormant
    /// Cloud has not been asked yet.
    case unloaded
    /// Cloud has no access routes yet.
    case unsupported
    /// The last refresh failed; `failure` says why.
    case failed

    /// A value this build does not know reads as `dormant`.
    public init(from decoder: Decoder) throws {
        self = ContractorAvailability(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .dormant
    }
}

/// `contractors.status`: the cache of what Cloud last said. Owner-only
/// lists are empty for everyone else.
public struct ContractorStatus: Codable, Equatable, Hashable, Sendable {
    public let availability: ContractorAvailability
    public let enabled: Bool
    /// Why the last refresh failed.
    public let failure: RpcError?
    /// This person's own grant.
    public let grant: AccessGrant?
    public let grants: [AccessGrant]
    /// Members without a grant, not dismissed here.
    public let pendingSeats: [PendingSeat]
    public let provisioning: Provisioning
    public let role: Role?
    public let services: [Service]

    public init(availability: ContractorAvailability, enabled: Bool, failure: RpcError? = nil, grant: AccessGrant? = nil, grants: [AccessGrant], pendingSeats: [PendingSeat], provisioning: Provisioning, role: Role? = nil, services: [Service]) {
        self.availability = availability
        self.enabled = enabled
        self.failure = failure
        self.grant = grant
        self.grants = grants
        self.pendingSeats = pendingSeats
        self.provisioning = provisioning
        self.role = role
        self.services = services
    }

    enum CodingKeys: String, CodingKey {
        case availability
        case enabled
        case failure
        case grant
        case grants
        case pendingSeats = "pending_seats"
        case provisioning
        case role
        case services
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.availability = try c.decode(ContractorAvailability.self, forKey: .availability)
        self.enabled = try c.decode(Bool.self, forKey: .enabled)
        self.failure = try c.decodeIfPresent(RpcError.self, forKey: .failure)
        self.grant = try c.decodeIfPresent(AccessGrant.self, forKey: .grant)
        self.grants = try c.decode([AccessGrant].self, forKey: .grants)
        self.pendingSeats = try c.decode([PendingSeat].self, forKey: .pendingSeats)
        self.provisioning = try c.decode(Provisioning.self, forKey: .provisioning)
        self.role = try c.decodeIfPresent(Role.self, forKey: .role)
        self.services = try c.decode([Service].self, forKey: .services)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.availability, forKey: .availability)
        try c.encode(self.enabled, forKey: .enabled)
        try c.encode(self.failure, forKey: .failure)
        try c.encode(self.grant, forKey: .grant)
        try c.encode(self.grants, forKey: .grants)
        try c.encode(self.pendingSeats, forKey: .pendingSeats)
        try c.encode(self.provisioning, forKey: .provisioning)
        try c.encode(self.role, forKey: .role)
        try c.encode(self.services, forKey: .services)
    }
}

/// One of your 1:1 conversations, as Relaycast lists it.
public struct Conversation: Codable, Equatable, Hashable, Sendable {
    public let id: String
    /// Relaycast's own summary of the last message.
    public let lastMessage: JSONValue
    public let peer: ConversationPeer?
    public let unreadCount: Int?

    public init(id: String, lastMessage: JSONValue, peer: ConversationPeer? = nil, unreadCount: Int? = nil) {
        self.id = id
        self.lastMessage = lastMessage
        self.peer = peer
        self.unreadCount = unreadCount
    }

    enum CodingKeys: String, CodingKey {
        case id
        case lastMessage = "last_message"
        case peer
        case unreadCount = "unread_count"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.lastMessage = try c.decode(JSONValue.self, forKey: .lastMessage)
        self.peer = try c.decodeIfPresent(ConversationPeer.self, forKey: .peer)
        self.unreadCount = try c.decodeIfPresent(Int.self, forKey: .unreadCount)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.lastMessage, forKey: .lastMessage)
        try c.encode(self.peer, forKey: .peer)
        try c.encode(self.unreadCount, forKey: .unreadCount)
    }
}

public struct ConversationPeer: Codable, Equatable, Hashable, Sendable {
    public let agentId: String?
    public let name: String

    public init(agentId: String? = nil, name: String) {
        self.agentId = agentId
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decodeIfPresent(String.self, forKey: .agentId)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.name, forKey: .name)
    }
}

public struct ConversationTurn: Codable, Equatable, Hashable, Sendable {
    public let actions: [TurnAction]
    public let content: String
    public let id: String
    public let references: [TurnReference]
    /// `user` or `assistant`.
    public let role: String

    public init(actions: [TurnAction], content: String, id: String, references: [TurnReference], role: String) {
        self.actions = actions
        self.content = content
        self.id = id
        self.references = references
        self.role = role
    }

    enum CodingKeys: String, CodingKey {
        case actions
        case content
        case id
        case references
        case role
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.actions = try c.decode([TurnAction].self, forKey: .actions)
        self.content = try c.decode(String.self, forKey: .content)
        self.id = try c.decode(String.self, forKey: .id)
        self.references = try c.decode([TurnReference].self, forKey: .references)
        self.role = try c.decode(String.self, forKey: .role)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.actions, forKey: .actions)
        try c.encode(self.content, forKey: .content)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.references, forKey: .references)
        try c.encode(self.role, forKey: .role)
    }
}

/// `messages.conversations`'s result.
public struct Conversations: Codable, Equatable, Hashable, Sendable {
    public let conversations: [Conversation]
    /// Your relay identity's name.
    public let identity: String

    public init(conversations: [Conversation], identity: String) {
        self.conversations = conversations
        self.identity = identity
    }

    enum CodingKeys: String, CodingKey {
        case conversations
        case identity
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.conversations = try c.decode([Conversation].self, forKey: .conversations)
        self.identity = try c.decode(String.self, forKey: .identity)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.conversations, forKey: .conversations)
        try c.encode(self.identity, forKey: .identity)
    }
}

public struct CoordinationAdvisoriesParams: Codable, Equatable, Hashable, Sendable {
    public let enabled: Bool

    public init(enabled: Bool) {
        self.enabled = enabled
    }

    enum CodingKeys: String, CodingKey {
        case enabled
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.enabled = try c.decode(Bool.self, forKey: .enabled)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.enabled, forKey: .enabled)
    }
}

/// Whether sessions are shown teammates' overlapping work as their turn
/// ends. Off by default.
public struct CoordinationAdvisoriesState: Codable, Equatable, Hashable, Sendable {
    public let enabled: Bool
    /// Requests/availability, never a claim that the OS displayed a banner.
    public let notificationStatus: String
    /// A separate opt-in; upgrades of a turn-end-only setting stay quiet.
    public let notificationsEnabled: Bool

    public init(enabled: Bool, notificationStatus: String, notificationsEnabled: Bool) {
        self.enabled = enabled
        self.notificationStatus = notificationStatus
        self.notificationsEnabled = notificationsEnabled
    }

    enum CodingKeys: String, CodingKey {
        case enabled
        case notificationStatus = "notification_status"
        case notificationsEnabled = "notifications_enabled"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.enabled = try c.decode(Bool.self, forKey: .enabled)
        self.notificationStatus = try c.decode(String.self, forKey: .notificationStatus)
        self.notificationsEnabled = try c.decode(Bool.self, forKey: .notificationsEnabled)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.enabled, forKey: .enabled)
        try c.encode(self.notificationStatus, forKey: .notificationStatus)
        try c.encode(self.notificationsEnabled, forKey: .notificationsEnabled)
    }
}

/// The app's report that it can show a system notification, and whether
/// the OS allows it.
public struct CoordinationNotificationsDisplayParams: Codable, Equatable, Hashable, Sendable {
    public let permission: NotificationPermission

    public init(permission: NotificationPermission) {
        self.permission = permission
    }

    enum CodingKeys: String, CodingKey {
        case permission
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.permission = try c.decode(NotificationPermission.self, forKey: .permission)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.permission, forKey: .permission)
    }
}

/// The `notify` topic: a notification for the UI to show.
public struct CoreNotification: Codable, Equatable, Hashable, Sendable {
    public let body: String
    /// Opens on click, e.g. a provider's connect page.
    public let link: String?
    public let title: String

    public init(body: String, link: String? = nil, title: String) {
        self.body = body
        self.link = link
        self.title = title
    }

    enum CodingKeys: String, CodingKey {
        case body
        case link
        case title
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.body = try c.decode(String.self, forKey: .body)
        self.link = try c.decodeIfPresent(String.self, forKey: .link)
        self.title = try c.decode(String.self, forKey: .title)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.body, forKey: .body)
        try c.encode(self.link, forKey: .link)
        try c.encode(self.title, forKey: .title)
    }
}

public struct CreatedWebhook: Codable, Equatable, Hashable, Sendable {
    /// Whether this call created it.
    public let created: Bool
    public let id: String
    /// Only to the call that created the webhook.
    public let secret: String?
    public let url: String

    public init(created: Bool, id: String, secret: String? = nil, url: String) {
        self.created = created
        self.id = id
        self.secret = secret
        self.url = url
    }

    enum CodingKeys: String, CodingKey {
        case created
        case id
        case secret
        case url
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.created = try c.decode(Bool.self, forKey: .created)
        self.id = try c.decode(String.self, forKey: .id)
        self.secret = try c.decodeIfPresent(String.self, forKey: .secret)
        self.url = try c.decode(String.self, forKey: .url)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.created, forKey: .created)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.secret, forKey: .secret)
        try c.encode(self.url, forKey: .url)
    }
}

public struct CursorCloudAgent: Codable, Equatable, Hashable, Sendable {
    public let binding: CursorCloudBinding
    public let createdAt: String
    public let id: String
    public let latestRunId: String?
    public let name: String
    public let repositories: [CursorCloudRepository]
    /// Cursor's durable agent state: `ACTIVE`, `IDLE`, or `ARCHIVED`.
    public let status: String
    public let updatedAt: String
    public let url: String

    public init(binding: CursorCloudBinding, createdAt: String, id: String, latestRunId: String? = nil, name: String, repositories: [CursorCloudRepository] = [], status: String, updatedAt: String, url: String) {
        self.binding = binding
        self.createdAt = createdAt
        self.id = id
        self.latestRunId = latestRunId
        self.name = name
        self.repositories = repositories
        self.status = status
        self.updatedAt = updatedAt
        self.url = url
    }

    enum CodingKeys: String, CodingKey {
        case binding
        case createdAt = "created_at"
        case id
        case latestRunId = "latest_run_id"
        case name
        case repositories
        case status
        case updatedAt = "updated_at"
        case url
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.binding = try c.decode(CursorCloudBinding.self, forKey: .binding)
        self.createdAt = try c.decode(String.self, forKey: .createdAt)
        self.id = try c.decode(String.self, forKey: .id)
        self.latestRunId = try c.decodeIfPresent(String.self, forKey: .latestRunId)
        self.name = try c.decode(String.self, forKey: .name)
        self.repositories = try c.decodeIfPresent([CursorCloudRepository].self, forKey: .repositories) ?? []
        self.status = try c.decode(String.self, forKey: .status)
        self.updatedAt = try c.decode(String.self, forKey: .updatedAt)
        self.url = try c.decode(String.self, forKey: .url)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.binding, forKey: .binding)
        try c.encode(self.createdAt, forKey: .createdAt)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.latestRunId, forKey: .latestRunId)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.repositories, forKey: .repositories)
        try c.encode(self.status, forKey: .status)
        try c.encode(self.updatedAt, forKey: .updatedAt)
        try c.encode(self.url, forKey: .url)
    }
}

public struct CursorCloudAgentParams: Codable, Equatable, Hashable, Sendable {
    public let agentId: String

    public init(agentId: String) {
        self.agentId = agentId
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decode(String.self, forKey: .agentId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
    }
}

public struct CursorCloudAgentSpawnParams: Codable, Equatable, Hashable, Sendable {
    public let autoCreatePullRequest: Bool?
    /// Durable idempotency key generated by the caller and reused on retry.
    public let clientRequestId: String
    public let environment: String?
    /// A Cursor model id returned by `cursor_cloud.models.list`.
    public let model: String?
    public let name: String?
    public let repositories: [CursorCloudRepositoryInput]
    public let task: String
    public let workOnCurrentBranch: Bool?

    public init(autoCreatePullRequest: Bool? = nil, clientRequestId: String, environment: String? = nil, model: String? = nil, name: String? = nil, repositories: [CursorCloudRepositoryInput] = [], task: String, workOnCurrentBranch: Bool? = nil) {
        self.autoCreatePullRequest = autoCreatePullRequest
        self.clientRequestId = clientRequestId
        self.environment = environment
        self.model = model
        self.name = name
        self.repositories = repositories
        self.task = task
        self.workOnCurrentBranch = workOnCurrentBranch
    }

    enum CodingKeys: String, CodingKey {
        case autoCreatePullRequest = "auto_create_pull_request"
        case clientRequestId = "client_request_id"
        case environment
        case model
        case name
        case repositories
        case task
        case workOnCurrentBranch = "work_on_current_branch"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.autoCreatePullRequest = try c.decodeIfPresent(Bool.self, forKey: .autoCreatePullRequest)
        self.clientRequestId = try c.decode(String.self, forKey: .clientRequestId)
        self.environment = try c.decodeIfPresent(String.self, forKey: .environment)
        self.model = try c.decodeIfPresent(String.self, forKey: .model)
        self.name = try c.decodeIfPresent(String.self, forKey: .name)
        self.repositories = try c.decodeIfPresent([CursorCloudRepositoryInput].self, forKey: .repositories) ?? []
        self.task = try c.decode(String.self, forKey: .task)
        self.workOnCurrentBranch = try c.decodeIfPresent(Bool.self, forKey: .workOnCurrentBranch)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.autoCreatePullRequest, forKey: .autoCreatePullRequest)
        try c.encode(self.clientRequestId, forKey: .clientRequestId)
        try c.encodeIfPresent(self.environment, forKey: .environment)
        try c.encodeIfPresent(self.model, forKey: .model)
        try c.encodeIfPresent(self.name, forKey: .name)
        try c.encode(self.repositories, forKey: .repositories)
        try c.encode(self.task, forKey: .task)
        try c.encodeIfPresent(self.workOnCurrentBranch, forKey: .workOnCurrentBranch)
    }
}

public struct CursorCloudAgents: Codable, Equatable, Hashable, Sendable {
    public let agents: [CursorCloudAgent]
    public let nextCursor: String?

    public init(agents: [CursorCloudAgent], nextCursor: String? = nil) {
        self.agents = agents
        self.nextCursor = nextCursor
    }

    enum CodingKeys: String, CodingKey {
        case agents
        case nextCursor = "next_cursor"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agents = try c.decode([CursorCloudAgent].self, forKey: .agents)
        self.nextCursor = try c.decodeIfPresent(String.self, forKey: .nextCursor)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agents, forKey: .agents)
        try c.encode(self.nextCursor, forKey: .nextCursor)
    }
}

public struct CursorCloudAgentsListParams: Codable, Equatable, Hashable, Sendable {
    public let cursor: String?
    public let includeArchived: Bool?
    public let limit: Int?

    public init(cursor: String? = nil, includeArchived: Bool? = nil, limit: Int? = nil) {
        self.cursor = cursor
        self.includeArchived = includeArchived
        self.limit = limit
    }

    enum CodingKeys: String, CodingKey {
        case cursor
        case includeArchived = "include_archived"
        case limit
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.cursor = try c.decodeIfPresent(String.self, forKey: .cursor)
        self.includeArchived = try c.decodeIfPresent(Bool.self, forKey: .includeArchived)
        self.limit = try c.decodeIfPresent(Int.self, forKey: .limit)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.cursor, forKey: .cursor)
        try c.encodeIfPresent(self.includeArchived, forKey: .includeArchived)
        try c.encodeIfPresent(self.limit, forKey: .limit)
    }
}

public struct CursorCloudBinding: Codable, Equatable, Hashable, Sendable {
    /// The Relay agent name once the Cloud Agent is registered.
    public let agent: String?
    /// `pending`, `bound`, or `unbound`.
    public let state: String

    public init(agent: String? = nil, state: String) {
        self.agent = agent
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case agent
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agent = try c.decodeIfPresent(String.self, forKey: .agent)
        self.state = try c.decode(String.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agent, forKey: .agent)
        try c.encode(self.state, forKey: .state)
    }
}

public enum CursorCloudDelivery: String, Codable, CaseIterable, Hashable, Sendable {
    /// Add the prompt to the running turn, or queue it as the next run.
    case steer
    /// Start a new run and fail if the agent is already busy.
    case run
}

public struct CursorCloudEnvironment: Codable, Equatable, Hashable, Sendable {
    public let createdAt: String
    public let id: String
    public let name: String?
    public let owner: String
    public let repositories: [CursorCloudRepository]
    public let repositoryFile: CursorCloudRepositoryFile?
    public let updatedAt: String

    public init(createdAt: String, id: String, name: String? = nil, owner: String, repositories: [CursorCloudRepository] = [], repositoryFile: CursorCloudRepositoryFile? = nil, updatedAt: String) {
        self.createdAt = createdAt
        self.id = id
        self.name = name
        self.owner = owner
        self.repositories = repositories
        self.repositoryFile = repositoryFile
        self.updatedAt = updatedAt
    }

    enum CodingKeys: String, CodingKey {
        case createdAt = "created_at"
        case id
        case name
        case owner
        case repositories
        case repositoryFile = "repository_file"
        case updatedAt = "updated_at"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.createdAt = try c.decode(String.self, forKey: .createdAt)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decodeIfPresent(String.self, forKey: .name)
        self.owner = try c.decode(String.self, forKey: .owner)
        self.repositories = try c.decodeIfPresent([CursorCloudRepository].self, forKey: .repositories) ?? []
        self.repositoryFile = try c.decodeIfPresent(CursorCloudRepositoryFile.self, forKey: .repositoryFile)
        self.updatedAt = try c.decode(String.self, forKey: .updatedAt)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.createdAt, forKey: .createdAt)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.owner, forKey: .owner)
        try c.encode(self.repositories, forKey: .repositories)
        try c.encode(self.repositoryFile, forKey: .repositoryFile)
        try c.encode(self.updatedAt, forKey: .updatedAt)
    }
}

public struct CursorCloudEnvironments: Codable, Equatable, Hashable, Sendable {
    public let environments: [CursorCloudEnvironment]
    public let nextCursor: String?

    public init(environments: [CursorCloudEnvironment], nextCursor: String? = nil) {
        self.environments = environments
        self.nextCursor = nextCursor
    }

    enum CodingKeys: String, CodingKey {
        case environments
        case nextCursor = "next_cursor"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.environments = try c.decode([CursorCloudEnvironment].self, forKey: .environments)
        self.nextCursor = try c.decodeIfPresent(String.self, forKey: .nextCursor)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.environments, forKey: .environments)
        try c.encode(self.nextCursor, forKey: .nextCursor)
    }
}

public struct CursorCloudEnvironmentsListParams: Codable, Equatable, Hashable, Sendable {
    public let cursor: String?
    public let limit: Int?
    public let named: Bool?
    public let owner: String?
    public let query: String?
    public let repo: [String]
    public let userId: String?

    public init(cursor: String? = nil, limit: Int? = nil, named: Bool? = nil, owner: String? = nil, query: String? = nil, repo: [String] = [], userId: String? = nil) {
        self.cursor = cursor
        self.limit = limit
        self.named = named
        self.owner = owner
        self.query = query
        self.repo = repo
        self.userId = userId
    }

    enum CodingKeys: String, CodingKey {
        case cursor
        case limit
        case named
        case owner
        case query
        case repo
        case userId = "user_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.cursor = try c.decodeIfPresent(String.self, forKey: .cursor)
        self.limit = try c.decodeIfPresent(Int.self, forKey: .limit)
        self.named = try c.decodeIfPresent(Bool.self, forKey: .named)
        self.owner = try c.decodeIfPresent(String.self, forKey: .owner)
        self.query = try c.decodeIfPresent(String.self, forKey: .query)
        self.repo = try c.decodeIfPresent([String].self, forKey: .repo) ?? []
        self.userId = try c.decodeIfPresent(String.self, forKey: .userId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.cursor, forKey: .cursor)
        try c.encodeIfPresent(self.limit, forKey: .limit)
        try c.encodeIfPresent(self.named, forKey: .named)
        try c.encodeIfPresent(self.owner, forKey: .owner)
        try c.encodeIfPresent(self.query, forKey: .query)
        try c.encode(self.repo, forKey: .repo)
        try c.encodeIfPresent(self.userId, forKey: .userId)
    }
}

public struct CursorCloudGitBranch: Codable, Equatable, Hashable, Sendable {
    public let branch: String?
    public let pullRequestUrl: String?
    public let repositoryUrl: String

    public init(branch: String? = nil, pullRequestUrl: String? = nil, repositoryUrl: String) {
        self.branch = branch
        self.pullRequestUrl = pullRequestUrl
        self.repositoryUrl = repositoryUrl
    }

    enum CodingKeys: String, CodingKey {
        case branch
        case pullRequestUrl = "pull_request_url"
        case repositoryUrl = "repository_url"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.branch = try c.decodeIfPresent(String.self, forKey: .branch)
        self.pullRequestUrl = try c.decodeIfPresent(String.self, forKey: .pullRequestUrl)
        self.repositoryUrl = try c.decode(String.self, forKey: .repositoryUrl)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.branch, forKey: .branch)
        try c.encode(self.pullRequestUrl, forKey: .pullRequestUrl)
        try c.encode(self.repositoryUrl, forKey: .repositoryUrl)
    }
}

public struct CursorCloudLifecycle: Codable, Equatable, Hashable, Sendable {
    public let agentId: String
    public let binding: CursorCloudBinding
    public let status: String

    public init(agentId: String, binding: CursorCloudBinding, status: String) {
        self.agentId = agentId
        self.binding = binding
        self.status = status
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case binding
        case status
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decode(String.self, forKey: .agentId)
        self.binding = try c.decode(CursorCloudBinding.self, forKey: .binding)
        self.status = try c.decode(String.self, forKey: .status)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.binding, forKey: .binding)
        try c.encode(self.status, forKey: .status)
    }
}

public struct CursorCloudModel: Codable, Equatable, Hashable, Sendable {
    public let description: String?
    public let displayName: String
    public let id: String
    public let isDefault: Bool?

    public init(description: String? = nil, displayName: String, id: String, isDefault: Bool? = nil) {
        self.description = description
        self.displayName = displayName
        self.id = id
        self.isDefault = isDefault
    }

    enum CodingKeys: String, CodingKey {
        case description
        case displayName = "display_name"
        case id
        case isDefault = "is_default"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.description = try c.decodeIfPresent(String.self, forKey: .description)
        self.displayName = try c.decode(String.self, forKey: .displayName)
        self.id = try c.decode(String.self, forKey: .id)
        self.isDefault = try c.decodeIfPresent(Bool.self, forKey: .isDefault)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.description, forKey: .description)
        try c.encode(self.displayName, forKey: .displayName)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.isDefault, forKey: .isDefault)
    }
}

public struct CursorCloudModels: Codable, Equatable, Hashable, Sendable {
    public let models: [CursorCloudModel]

    public init(models: [CursorCloudModel]) {
        self.models = models
    }

    enum CodingKeys: String, CodingKey {
        case models
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.models = try c.decode([CursorCloudModel].self, forKey: .models)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.models, forKey: .models)
    }
}

public struct CursorCloudRepositories: Codable, Equatable, Hashable, Sendable {
    public let cachedAt: String
    public let repositories: [CursorCloudRepository]
    public let stale: Bool

    public init(cachedAt: String, repositories: [CursorCloudRepository], stale: Bool) {
        self.cachedAt = cachedAt
        self.repositories = repositories
        self.stale = stale
    }

    enum CodingKeys: String, CodingKey {
        case cachedAt = "cached_at"
        case repositories
        case stale
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.cachedAt = try c.decode(String.self, forKey: .cachedAt)
        self.repositories = try c.decode([CursorCloudRepository].self, forKey: .repositories)
        self.stale = try c.decode(Bool.self, forKey: .stale)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.cachedAt, forKey: .cachedAt)
        try c.encode(self.repositories, forKey: .repositories)
        try c.encode(self.stale, forKey: .stale)
    }
}

public struct CursorCloudRepository: Codable, Equatable, Hashable, Sendable {
    public let pullRequestUrl: String?
    public let startingRef: String?
    public let url: String

    public init(pullRequestUrl: String? = nil, startingRef: String? = nil, url: String) {
        self.pullRequestUrl = pullRequestUrl
        self.startingRef = startingRef
        self.url = url
    }

    enum CodingKeys: String, CodingKey {
        case pullRequestUrl = "pull_request_url"
        case startingRef = "starting_ref"
        case url
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.pullRequestUrl = try c.decodeIfPresent(String.self, forKey: .pullRequestUrl)
        self.startingRef = try c.decodeIfPresent(String.self, forKey: .startingRef)
        self.url = try c.decode(String.self, forKey: .url)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.pullRequestUrl, forKey: .pullRequestUrl)
        try c.encode(self.startingRef, forKey: .startingRef)
        try c.encode(self.url, forKey: .url)
    }
}

public struct CursorCloudRepositoryFile: Codable, Equatable, Hashable, Sendable {
    public let path: String
    public let url: String

    public init(path: String, url: String) {
        self.path = path
        self.url = url
    }

    enum CodingKeys: String, CodingKey {
        case path
        case url
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.path = try c.decode(String.self, forKey: .path)
        self.url = try c.decode(String.self, forKey: .url)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.path, forKey: .path)
        try c.encode(self.url, forKey: .url)
    }
}

/// A repository requested for a new Cloud Agent. Kept separate from the
/// result shape so Swift can encode omitted provider options correctly.
public struct CursorCloudRepositoryInput: Codable, Equatable, Hashable, Sendable {
    public let pullRequestUrl: String?
    public let startingRef: String?
    public let url: String

    public init(pullRequestUrl: String? = nil, startingRef: String? = nil, url: String) {
        self.pullRequestUrl = pullRequestUrl
        self.startingRef = startingRef
        self.url = url
    }

    enum CodingKeys: String, CodingKey {
        case pullRequestUrl = "pull_request_url"
        case startingRef = "starting_ref"
        case url
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.pullRequestUrl = try c.decodeIfPresent(String.self, forKey: .pullRequestUrl)
        self.startingRef = try c.decodeIfPresent(String.self, forKey: .startingRef)
        self.url = try c.decode(String.self, forKey: .url)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.pullRequestUrl, forKey: .pullRequestUrl)
        try c.encodeIfPresent(self.startingRef, forKey: .startingRef)
        try c.encode(self.url, forKey: .url)
    }
}

public struct CursorCloudRun: Codable, Equatable, Hashable, Sendable {
    public let agentId: String
    public let branches: [CursorCloudGitBranch]
    public let createdAt: String?
    public let durationMs: Int?
    public let id: String?
    public let result: String?
    /// Cursor run state, or `STEERED` / `QUEUED` for an injected follow-up.
    public let status: String
    public let updatedAt: String?

    public init(agentId: String, branches: [CursorCloudGitBranch] = [], createdAt: String? = nil, durationMs: Int? = nil, id: String? = nil, result: String? = nil, status: String, updatedAt: String? = nil) {
        self.agentId = agentId
        self.branches = branches
        self.createdAt = createdAt
        self.durationMs = durationMs
        self.id = id
        self.result = result
        self.status = status
        self.updatedAt = updatedAt
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case branches
        case createdAt = "created_at"
        case durationMs = "duration_ms"
        case id
        case result
        case status
        case updatedAt = "updated_at"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decode(String.self, forKey: .agentId)
        self.branches = try c.decodeIfPresent([CursorCloudGitBranch].self, forKey: .branches) ?? []
        self.createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt)
        self.durationMs = try c.decodeIfPresent(Int.self, forKey: .durationMs)
        self.id = try c.decodeIfPresent(String.self, forKey: .id)
        self.result = try c.decodeIfPresent(String.self, forKey: .result)
        self.status = try c.decode(String.self, forKey: .status)
        self.updatedAt = try c.decodeIfPresent(String.self, forKey: .updatedAt)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.branches, forKey: .branches)
        try c.encode(self.createdAt, forKey: .createdAt)
        try c.encode(self.durationMs, forKey: .durationMs)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.result, forKey: .result)
        try c.encode(self.status, forKey: .status)
        try c.encode(self.updatedAt, forKey: .updatedAt)
    }
}

public struct CursorCloudRunCreateParams: Codable, Equatable, Hashable, Sendable {
    public let agentId: String
    public let clientRequestId: String
    /// Omit for `steer`, which injects now or queues the next run.
    public let delivery: CursorCloudDelivery?
    public let task: String

    public init(agentId: String, clientRequestId: String, delivery: CursorCloudDelivery? = nil, task: String) {
        self.agentId = agentId
        self.clientRequestId = clientRequestId
        self.delivery = delivery
        self.task = task
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case clientRequestId = "client_request_id"
        case delivery
        case task
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decode(String.self, forKey: .agentId)
        self.clientRequestId = try c.decode(String.self, forKey: .clientRequestId)
        self.delivery = try c.decodeIfPresent(CursorCloudDelivery.self, forKey: .delivery)
        self.task = try c.decode(String.self, forKey: .task)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.clientRequestId, forKey: .clientRequestId)
        try c.encodeIfPresent(self.delivery, forKey: .delivery)
        try c.encode(self.task, forKey: .task)
    }
}

public struct CursorCloudRunParams: Codable, Equatable, Hashable, Sendable {
    public let agentId: String
    public let runId: String

    public init(agentId: String, runId: String) {
        self.agentId = agentId
        self.runId = runId
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case runId = "run_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decode(String.self, forKey: .agentId)
        self.runId = try c.decode(String.self, forKey: .runId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.runId, forKey: .runId)
    }
}

public struct CursorCloudRuns: Codable, Equatable, Hashable, Sendable {
    public let nextCursor: String?
    public let runs: [CursorCloudRun]

    public init(nextCursor: String? = nil, runs: [CursorCloudRun]) {
        self.nextCursor = nextCursor
        self.runs = runs
    }

    enum CodingKeys: String, CodingKey {
        case nextCursor = "next_cursor"
        case runs
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.nextCursor = try c.decodeIfPresent(String.self, forKey: .nextCursor)
        self.runs = try c.decode([CursorCloudRun].self, forKey: .runs)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.nextCursor, forKey: .nextCursor)
        try c.encode(self.runs, forKey: .runs)
    }
}

public struct CursorCloudRunsListParams: Codable, Equatable, Hashable, Sendable {
    public let agentId: String
    public let cursor: String?
    public let limit: Int?

    public init(agentId: String, cursor: String? = nil, limit: Int? = nil) {
        self.agentId = agentId
        self.cursor = cursor
        self.limit = limit
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case cursor
        case limit
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decode(String.self, forKey: .agentId)
        self.cursor = try c.decodeIfPresent(String.self, forKey: .cursor)
        self.limit = try c.decodeIfPresent(Int.self, forKey: .limit)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encodeIfPresent(self.cursor, forKey: .cursor)
        try c.encodeIfPresent(self.limit, forKey: .limit)
    }
}

public struct DaemonInfo: Codable, Equatable, Hashable, Sendable {
    public let bridgeVersion: Int
    /// Git revision of the service build; absent in older cores.
    public let buildRevision: String?
    /// The session-history library release this build carries
    /// (`Plugins::history_version`); absent without one.
    public let historyVersion: String?
    public let pid: Int
    public let socket: String
    public let startedAtMs: Int64
    public let version: String

    public init(bridgeVersion: Int, buildRevision: String? = nil, historyVersion: String? = nil, pid: Int, socket: String, startedAtMs: Int64, version: String) {
        self.bridgeVersion = bridgeVersion
        self.buildRevision = buildRevision
        self.historyVersion = historyVersion
        self.pid = pid
        self.socket = socket
        self.startedAtMs = startedAtMs
        self.version = version
    }

    enum CodingKeys: String, CodingKey {
        case bridgeVersion = "bridge_version"
        case buildRevision = "build_revision"
        case historyVersion = "history_version"
        case pid
        case socket
        case startedAtMs = "started_at_ms"
        case version
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.bridgeVersion = try c.decode(Int.self, forKey: .bridgeVersion)
        self.buildRevision = try c.decodeIfPresent(String.self, forKey: .buildRevision)
        self.historyVersion = try c.decodeIfPresent(String.self, forKey: .historyVersion)
        self.pid = try c.decode(Int.self, forKey: .pid)
        self.socket = try c.decode(String.self, forKey: .socket)
        self.startedAtMs = try c.decode(Int64.self, forKey: .startedAtMs)
        self.version = try c.decode(String.self, forKey: .version)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.bridgeVersion, forKey: .bridgeVersion)
        try c.encode(self.buildRevision, forKey: .buildRevision)
        try c.encode(self.historyVersion, forKey: .historyVersion)
        try c.encode(self.pid, forKey: .pid)
        try c.encode(self.socket, forKey: .socket)
        try c.encode(self.startedAtMs, forKey: .startedAtMs)
        try c.encode(self.version, forKey: .version)
    }
}

/// What a deep link asks for.
public enum DeepLink: Codable, Hashable, Sendable {
    /// Connect this computer to an Agent Relay account and workspace.
    case connect(accountId: String, siteUrl: String, workspaceId: String)
    /// Open the composer to this endpoint.
    case message(address: Bool, endpoint: String)
    /// A variant this build does not know, by the `kind` the core sent.
    case unknown(String)

    enum CodingKeys: String, CodingKey {
        case accountId = "account_id"
        case address
        case endpoint
        case kind
        case siteUrl = "site_url"
        case workspaceId = "workspace_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        switch try c.decode(String.self, forKey: .kind) {
        case "connect": self = .connect(accountId: try c.decode(String.self, forKey: .accountId), siteUrl: try c.decode(String.self, forKey: .siteUrl), workspaceId: try c.decode(String.self, forKey: .workspaceId))
        case "message": self = .message(address: try c.decode(Bool.self, forKey: .address), endpoint: try c.decode(String.self, forKey: .endpoint))
        case let other: self = .unknown(other)
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .connect(let accountId, let siteUrl, let workspaceId):
            try c.encode("connect", forKey: .kind)
            try c.encode(accountId, forKey: .accountId)
            try c.encode(siteUrl, forKey: .siteUrl)
            try c.encode(workspaceId, forKey: .workspaceId)
        case .message(let address, let endpoint):
            try c.encode("message", forKey: .kind)
            try c.encode(address, forKey: .address)
            try c.encode(endpoint, forKey: .endpoint)
        case .unknown(let value): try c.encode(value, forKey: .kind)
        }
    }
}

/// A message delivered to one of this computer's agents.
public struct DeliveryActivity: Codable, Equatable, Hashable, Sendable {
    public let agent: String
    public let atMs: Int64
    public let detail: String?
    public let outcome: DeliveryOutcome
    public let preview: String
    public let sender: String?
    /// Set for outcomes that place the message in the session.
    public let settlement: DeliverySettlement?

    public init(agent: String, atMs: Int64, detail: String? = nil, outcome: DeliveryOutcome, preview: String, sender: String? = nil, settlement: DeliverySettlement? = nil) {
        self.agent = agent
        self.atMs = atMs
        self.detail = detail
        self.outcome = outcome
        self.preview = preview
        self.sender = sender
        self.settlement = settlement
    }

    enum CodingKeys: String, CodingKey {
        case agent
        case atMs = "at_ms"
        case detail
        case outcome
        case preview
        case sender
        case settlement
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agent = try c.decode(String.self, forKey: .agent)
        self.atMs = try c.decode(Int64.self, forKey: .atMs)
        self.detail = try c.decodeIfPresent(String.self, forKey: .detail)
        self.outcome = try c.decode(DeliveryOutcome.self, forKey: .outcome)
        self.preview = try c.decode(String.self, forKey: .preview)
        self.sender = try c.decodeIfPresent(String.self, forKey: .sender)
        self.settlement = try c.decodeIfPresent(DeliverySettlement.self, forKey: .settlement)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agent, forKey: .agent)
        try c.encode(self.atMs, forKey: .atMs)
        try c.encode(self.detail, forKey: .detail)
        try c.encode(self.outcome, forKey: .outcome)
        try c.encode(self.preview, forKey: .preview)
        try c.encode(self.sender, forKey: .sender)
        try c.encode(self.settlement, forKey: .settlement)
    }
}

/// The allowlisted classes of a delivery failure.
public enum DeliveryFailureCode: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    case transient
    case rateLimited
    case authenticationRequired
    case permissionDenied
    case invalidPayload
    case receiverRejected
    case unsupportedEvidence
    case mappingVersionMismatch
    case deliveryConflict
    /// An older managed ai-hist uploader is scheduled on this computer.
    /// Retried: uploads resume by themselves once it is removed.
    case legacyUploaderActive
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [DeliveryFailureCode] = [.transient, .rateLimited, .authenticationRequired, .permissionDenied, .invalidPayload, .receiverRejected, .unsupportedEvidence, .mappingVersionMismatch, .deliveryConflict, .legacyUploaderActive]

    public init(rawValue: String) {
        switch rawValue {
        case "transient": self = .transient
        case "rate_limited": self = .rateLimited
        case "authentication_required": self = .authenticationRequired
        case "permission_denied": self = .permissionDenied
        case "invalid_payload": self = .invalidPayload
        case "receiver_rejected": self = .receiverRejected
        case "unsupported_evidence": self = .unsupportedEvidence
        case "mapping_version_mismatch": self = .mappingVersionMismatch
        case "delivery_conflict": self = .deliveryConflict
        case "legacy_uploader_active": self = .legacyUploaderActive
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .transient: return "transient"
        case .rateLimited: return "rate_limited"
        case .authenticationRequired: return "authentication_required"
        case .permissionDenied: return "permission_denied"
        case .invalidPayload: return "invalid_payload"
        case .receiverRejected: return "receiver_rejected"
        case .unsupportedEvidence: return "unsupported_evidence"
        case .mappingVersionMismatch: return "mapping_version_mismatch"
        case .deliveryConflict: return "delivery_conflict"
        case .legacyUploaderActive: return "legacy_uploader_active"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

/// What happened to one delivery, as `activity.list` reports it.
public enum DeliveryOutcome: String, Codable, CaseIterable, Hashable, Sendable {
    case injected
    case skipped
    case failed
    case waiting
    case inDoubt = "in_doubt"
    /// An automatic final answer was sent.
    case answered

    /// A value this build does not know reads as `skipped`.
    public init(from decoder: Decoder) throws {
        self = DeliveryOutcome(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .skipped
    }
}

/// Where a message stands in the session it was handed to. A message the
/// session's own queue accepted is `handed_off`, or `waiting_for_turn` while
/// the session runs a turn it must finish first; it is `visible` once the
/// session records it (for a Codex queue handoff, its rollout records the
/// message's turn). A message Claude Code holds for the person's approval
/// before the session sees it is `held_for_approval`.
public enum DeliverySettlement: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    case handedOff
    case waitingForTurn
    case visible
    case heldForApproval
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [DeliverySettlement] = [.handedOff, .waitingForTurn, .visible, .heldForApproval]

    public init(rawValue: String) {
        switch rawValue {
        case "handed_off": self = .handedOff
        case "waiting_for_turn": self = .waitingForTurn
        case "visible": self = .visible
        case "held_for_approval": self = .heldForApproval
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .handedOff: return "handed_off"
        case .waitingForTurn: return "waiting_for_turn"
        case .visible: return "visible"
        case .heldForApproval: return "held_for_approval"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

/// One message as a conversation shows it.
public struct DirectMessage: Codable, Equatable, Hashable, Sendable {
    public let createdAt: String?
    public let id: String
    public let mine: Bool
    public let sender: String
    public let senderAddress: String?
    public let senderId: String?
    public let text: String
    public let threadId: String?

    public init(createdAt: String? = nil, id: String, mine: Bool, sender: String, senderAddress: String? = nil, senderId: String? = nil, text: String, threadId: String? = nil) {
        self.createdAt = createdAt
        self.id = id
        self.mine = mine
        self.sender = sender
        self.senderAddress = senderAddress
        self.senderId = senderId
        self.text = text
        self.threadId = threadId
    }

    enum CodingKeys: String, CodingKey {
        case createdAt = "created_at"
        case id
        case mine
        case sender
        case senderAddress = "sender_address"
        case senderId = "sender_id"
        case text
        case threadId = "thread_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt)
        self.id = try c.decode(String.self, forKey: .id)
        self.mine = try c.decode(Bool.self, forKey: .mine)
        self.sender = try c.decode(String.self, forKey: .sender)
        self.senderAddress = try c.decodeIfPresent(String.self, forKey: .senderAddress)
        self.senderId = try c.decodeIfPresent(String.self, forKey: .senderId)
        self.text = try c.decode(String.self, forKey: .text)
        self.threadId = try c.decodeIfPresent(String.self, forKey: .threadId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.createdAt, forKey: .createdAt)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.mine, forKey: .mine)
        try c.encode(self.sender, forKey: .sender)
        try c.encode(self.senderAddress, forKey: .senderAddress)
        try c.encode(self.senderId, forKey: .senderId)
        try c.encode(self.text, forKey: .text)
        try c.encode(self.threadId, forKey: .threadId)
    }
}

/// One active directory group. Control lists active groups only: a retired
/// group is no longer listed.
public struct DirectoryGroup: Codable, Equatable, Hashable, Sendable {
    /// The group's name; older servers may omit it, and the id is shown.
    public let displayName: String?
    public let groupId: String
    /// How many people are in the group, when known.
    public let memberCount: Int?

    public init(displayName: String? = nil, groupId: String, memberCount: Int? = nil) {
        self.displayName = displayName
        self.groupId = groupId
        self.memberCount = memberCount
    }

    enum CodingKeys: String, CodingKey {
        case displayName = "display_name"
        case groupId = "group_id"
        case memberCount = "member_count"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.displayName = try c.decodeIfPresent(String.self, forKey: .displayName)
        self.groupId = try c.decode(String.self, forKey: .groupId)
        self.memberCount = try c.decodeIfPresent(Int.self, forKey: .memberCount)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.displayName, forKey: .displayName)
        try c.encode(self.groupId, forKey: .groupId)
        try c.encodeIfPresent(self.memberCount, forKey: .memberCount)
    }
}

/// `directory_groups.create`'s parameters.
public struct DirectoryGroupCreateParams: Codable, Equatable, Hashable, Sendable {
    /// Trimmed before it is sent; 1 to 80 characters.
    public let displayName: String

    public init(displayName: String) {
        self.displayName = displayName
    }

    enum CodingKeys: String, CodingKey {
        case displayName = "display_name"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.displayName = try c.decode(String.self, forKey: .displayName)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.displayName, forKey: .displayName)
    }
}

/// A person in, or available to, a group.
public struct DirectoryGroupMember: Codable, Equatable, Hashable, Sendable {
    /// The workspace member's name, else email; the user id when the
    /// person is not among the workspace's members.
    public let name: String
    public let userId: String

    public init(name: String, userId: String) {
        self.name = name
        self.userId = userId
    }

    enum CodingKeys: String, CodingKey {
        case name
        case userId = "user_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.name = try c.decode(String.self, forKey: .name)
        self.userId = try c.decode(String.self, forKey: .userId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.userId, forKey: .userId)
    }
}

/// `directory_groups.members.add`'s and `.remove`'s parameters.
public struct DirectoryGroupMemberParams: Codable, Equatable, Hashable, Sendable {
    public let groupId: String
    /// The workspace member's user id, as a listed member or candidate named it.
    public let userId: String

    public init(groupId: String, userId: String) {
        self.groupId = groupId
        self.userId = userId
    }

    enum CodingKeys: String, CodingKey {
        case groupId = "group_id"
        case userId = "user_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.groupId = try c.decode(String.self, forKey: .groupId)
        self.userId = try c.decode(String.self, forKey: .userId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.groupId, forKey: .groupId)
        try c.encode(self.userId, forKey: .userId)
    }
}

/// One group's members, and the workspace members who could be added.
public struct DirectoryGroupMembersAnswer: Codable, Equatable, Hashable, Sendable {
    public let canManage: Bool
    /// Workspace members not in the group, sorted by name; empty when they
    /// could not be read or this person may not add anyone.
    public let candidates: [DirectoryGroupMember]
    /// The group's members now, or `None` when they could not be read (keep
    /// those shown) or may not be read by this person (`admin_only`: keep the
    /// group's count and show `message`).
    public let members: [DirectoryGroupMember]?
    public let message: String?
    public let outcome: DirectoryGroupsOutcome

    public init(canManage: Bool, candidates: [DirectoryGroupMember], members: [DirectoryGroupMember]? = nil, message: String? = nil, outcome: DirectoryGroupsOutcome) {
        self.canManage = canManage
        self.candidates = candidates
        self.members = members
        self.message = message
        self.outcome = outcome
    }

    enum CodingKeys: String, CodingKey {
        case canManage = "can_manage"
        case candidates
        case members
        case message
        case outcome
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.canManage = try c.decode(Bool.self, forKey: .canManage)
        self.candidates = try c.decode([DirectoryGroupMember].self, forKey: .candidates)
        self.members = try c.decodeIfPresent([DirectoryGroupMember].self, forKey: .members)
        self.message = try c.decodeIfPresent(String.self, forKey: .message)
        self.outcome = try c.decode(DirectoryGroupsOutcome.self, forKey: .outcome)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.canManage, forKey: .canManage)
        try c.encode(self.candidates, forKey: .candidates)
        try c.encodeIfPresent(self.members, forKey: .members)
        try c.encodeIfPresent(self.message, forKey: .message)
        try c.encode(self.outcome, forKey: .outcome)
    }
}

/// `directory_groups.retire`'s and `directory_groups.members`' parameters.
public struct DirectoryGroupParams: Codable, Equatable, Hashable, Sendable {
    /// The group's id (a UUID) as a listed row named it.
    public let groupId: String

    public init(groupId: String) {
        self.groupId = groupId
    }

    enum CodingKeys: String, CodingKey {
        case groupId = "group_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.groupId = try c.decode(String.self, forKey: .groupId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.groupId, forKey: .groupId)
    }
}

/// `directory_groups.rename`'s parameters.
public struct DirectoryGroupRenameParams: Codable, Equatable, Hashable, Sendable {
    /// Trimmed before it is sent; 1 to 80 characters.
    public let displayName: String
    /// The group's id (a UUID) as a listed row named it.
    public let groupId: String

    public init(displayName: String, groupId: String) {
        self.displayName = displayName
        self.groupId = groupId
    }

    enum CodingKeys: String, CodingKey {
        case displayName = "display_name"
        case groupId = "group_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.displayName = try c.decode(String.self, forKey: .displayName)
        self.groupId = try c.decode(String.self, forKey: .groupId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.displayName, forKey: .displayName)
        try c.encode(self.groupId, forKey: .groupId)
    }
}

/// The workspace's groups, or what happened to a change.
public struct DirectoryGroupsAnswer: Codable, Equatable, Hashable, Sendable {
    /// Whether this person may create, rename and retire groups and change
    /// their members. `false` shows the groups read-only.
    public let canManage: Bool
    /// The groups as the server has them now, or `None` to keep the groups
    /// shown (they could not be read).
    public let groups: [DirectoryGroup]?
    /// A short line to show above the groups, as is.
    public let message: String?
    public let outcome: DirectoryGroupsOutcome

    public init(canManage: Bool, groups: [DirectoryGroup]? = nil, message: String? = nil, outcome: DirectoryGroupsOutcome) {
        self.canManage = canManage
        self.groups = groups
        self.message = message
        self.outcome = outcome
    }

    enum CodingKeys: String, CodingKey {
        case canManage = "can_manage"
        case groups
        case message
        case outcome
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.canManage = try c.decode(Bool.self, forKey: .canManage)
        self.groups = try c.decodeIfPresent([DirectoryGroup].self, forKey: .groups)
        self.message = try c.decodeIfPresent(String.self, forKey: .message)
        self.outcome = try c.decode(DirectoryGroupsOutcome.self, forKey: .outcome)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.canManage, forKey: .canManage)
        try c.encodeIfPresent(self.groups, forKey: .groups)
        try c.encodeIfPresent(self.message, forKey: .message)
        try c.encode(self.outcome, forKey: .outcome)
    }
}

/// How a directory-group answer should be shown.
public enum DirectoryGroupsOutcome: String, Codable, CaseIterable, Hashable, Sendable {
    /// Current; a change, if any, was made.
    case ok
    /// Refused as not an admin (401/403): show read-only, never as an error.
    case adminOnly = "admin_only"
    /// The groups changed elsewhere, are being updated, or the target is
    /// gone (404/409/stale): what is shown was read again; show `message`.
    case refreshed
    /// Not reachable or failed: keep what is shown and show `message`.
    case outage
    /// No workspace to ask (signed out, or no workspace attached).
    case unavailable

    /// A value this build does not know reads as `outage`.
    public init(from decoder: Decoder) throws {
        self = DirectoryGroupsOutcome(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .outage
    }
}

public struct DismissParams: Codable, Equatable, Hashable, Sendable {
    public let userId: String

    public init(userId: String) {
        self.userId = userId
    }

    enum CodingKeys: String, CodingKey {
        case userId = "user_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.userId = try c.decode(String.self, forKey: .userId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.userId, forKey: .userId)
    }
}

/// A result that carries nothing beyond success.
public struct Done: Codable, Equatable, Hashable, Sendable {
    public init() {
    }
}

public struct ErrorData: Codable, Equatable, Hashable, Sendable {
    public let kind: ErrorKind
    /// With `plan_limit_exceeded`: which cap was reached and how full it
    /// is, when Relaycast's refusal said. Absent on every other kind.
    public let planLimit: PlanLimitExceeded?
    /// With `refused`: why, when the refusal has a typed reason. Absent on
    /// every other kind and on refusals without one, so a client that does
    /// not know the field reads the error as before.
    public let reason: RefusalReason?
    /// Whether repeating the same request later can succeed.
    public let retryable: Bool

    public init(kind: ErrorKind, planLimit: PlanLimitExceeded? = nil, reason: RefusalReason? = nil, retryable: Bool) {
        self.kind = kind
        self.planLimit = planLimit
        self.reason = reason
        self.retryable = retryable
    }

    enum CodingKeys: String, CodingKey {
        case kind
        case planLimit = "plan_limit"
        case reason
        case retryable
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.kind = try c.decode(ErrorKind.self, forKey: .kind)
        self.planLimit = try c.decodeIfPresent(PlanLimitExceeded.self, forKey: .planLimit)
        self.reason = try c.decodeIfPresent(RefusalReason.self, forKey: .reason)
        self.retryable = try c.decode(Bool.self, forKey: .retryable)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.kind, forKey: .kind)
        try c.encodeIfPresent(self.planLimit, forKey: .planLimit)
        try c.encodeIfPresent(self.reason, forKey: .reason)
        try c.encode(self.retryable, forKey: .retryable)
    }
}

/// Every error a method can return.
public enum ErrorKind: String, Codable, CaseIterable, Hashable, Sendable {
    case parseError = "parse_error"
    case invalidRequest = "invalid_request"
    case methodNotFound = "method_not_found"
    case invalidParams = "invalid_params"
    case bridgeVersionMismatch = "bridge_version_mismatch"
    case rateLimited = "rate_limited"
    case conflict
    case shuttingDown = "shutting_down"
    case `internal`
    /// A method other than `hello` arrived before the handshake.
    case handshakeRequired = "handshake_required"
    /// No workspace key is known.
    case notSignedIn = "not_signed_in"
    /// A value the daemon refuses on principle (for example a non-https origin).
    case refused
    /// Relaycast could not be reached, failed on its side (5xx), or
    /// Cloudflare Access in front of the site turned the request away (its
    /// login redirect or block page). All are retryable; an Access block's
    /// message names the service-token setting or policy to fix.
    case relaycastUnreachable = "relaycast_unreachable"
    /// Relaycast refused the request as made (a 4xx other than those below);
    /// repeating it unchanged cannot succeed.
    case relaycastRefused = "relaycast_refused"
    /// Relaycast rejected the credential.
    case unauthorized
    /// The workspace's plan cap (devices, agents or humans) is reached;
    /// repeating the request cannot succeed until the plan changes.
    /// `data.plan_limit` carries the counters when Relaycast sent them.
    case planLimitExceeded = "plan_limit_exceeded"
    /// Relaycast, or this computer, has no such resource.
    case notFound = "not_found"
    /// Another change to the same agent or session is still running.
    case busy
    /// The agent store could not be saved; nothing was changed.
    case storeFailed = "store_failed"
    /// Agent Relay Cloud could not be reached or failed; worth retrying.
    case cloudFailed = "cloud_failed"
    /// Agent Relay Cloud refused the request; repeating it will not help.
    case cloudRefused = "cloud_refused"
    /// Whether this computer's relay already manages a session could not
    /// be read, so it is not given a second identity now.
    case fleetUnavailable = "fleet_unavailable"

    /// A value this build does not know reads as `internal`.
    public init(from decoder: Decoder) throws {
        self = ErrorKind(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .internal
    }
}

/// Registers an already-open Grok session. The probe finds the leader
/// itself; a process, socket, endpoint or credential is never accepted.
public struct ExistingRegisterParams: Codable, Equatable, Hashable, Sendable {
    /// The session's working directory, which `session/load` must accept.
    public let directory: String
    public let kind: SessionKind
    public let sessionId: String

    public init(directory: String, kind: SessionKind, sessionId: String) {
        self.directory = directory
        self.kind = kind
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case directory
        case kind
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.directory = try c.decode(String.self, forKey: .directory)
        self.kind = try c.decode(SessionKind.self, forKey: .kind)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.directory, forKey: .directory)
        try c.encode(self.kind, forKey: .kind)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

/// Sensitive response available only through the same-user local core socket:
/// `Authorization`, `X-Agent-Relay-Profile` and `X-Agent-Relay-Desktop`.
/// Never included in status, subscriptions, diagnostics or telemetry.
public struct FeedHeaders: Codable, Equatable, Hashable, Sendable {
    public let headers: [String: String]

    public init(headers: [String: String]) {
        self.headers = headers
    }

    enum CodingKeys: String, CodingKey {
        case headers
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.headers = try c.decode([String: String].self, forKey: .headers)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.headers, forKey: .headers)
    }
}

/// Pinned destination and site profile for the release feed header helper.
/// The feed itself is Cloud's proposed contract, not a stable one.
public struct FeedHeadersParams: Codable, Equatable, Hashable, Sendable {
    public let accountId: String
    /// The build's site profile id: 1 to 32 lowercase ASCII letters or digits.
    public let profileId: String
    public let siteUrl: String
    public let workspaceId: String

    public init(accountId: String, profileId: String, siteUrl: String, workspaceId: String) {
        self.accountId = accountId
        self.profileId = profileId
        self.siteUrl = siteUrl
        self.workspaceId = workspaceId
    }

    enum CodingKeys: String, CodingKey {
        case accountId = "account_id"
        case profileId = "profile_id"
        case siteUrl = "site_url"
        case workspaceId = "workspace_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.accountId = try c.decode(String.self, forKey: .accountId)
        self.profileId = try c.decode(String.self, forKey: .profileId)
        self.siteUrl = try c.decode(String.self, forKey: .siteUrl)
        self.workspaceId = try c.decode(String.self, forKey: .workspaceId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.accountId, forKey: .accountId)
        try c.encode(self.profileId, forKey: .profileId)
        try c.encode(self.siteUrl, forKey: .siteUrl)
        try c.encode(self.workspaceId, forKey: .workspaceId)
    }
}

/// `fleet.list`'s result.
public struct FleetListing: Codable, Equatable, Hashable, Sendable {
    public let brokers: [BrokerListing]

    public init(brokers: [BrokerListing]) {
        self.brokers = brokers
    }

    enum CodingKeys: String, CodingKey {
        case brokers
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.brokers = try c.decode([BrokerListing].self, forKey: .brokers)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.brokers, forKey: .brokers)
    }
}

/// How a sign-in gets its session.
public enum Flow: String, Codable, CaseIterable, Hashable, Sendable {
    /// The browser through Cloud's login page, back to a loopback receiver.
    case browser
    /// A device approval; a kept session is reused first.
    case device
    /// A single-use enrollment key an administrator minted, read from
    /// `enrollment_key_file`; for headless installs that nobody approves.
    case enrollmentKey = "enrollment_key"
}

/// A harness's full-access setting, shown as "<label>: full access".
public struct FullAccessDescriptor: Codable, Equatable, Hashable, Sendable {
    /// Its value until the person chooses.
    public let defaultOn: Bool
    /// What on and off mean for this harness.
    public let detail: String

    public init(defaultOn: Bool, detail: String) {
        self.defaultOn = defaultOn
        self.detail = detail
    }

    enum CodingKeys: String, CodingKey {
        case defaultOn = "default_on"
        case detail
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.defaultOn = try c.decode(Bool.self, forKey: .defaultOn)
        self.detail = try c.decode(String.self, forKey: .detail)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.defaultOn, forKey: .defaultOn)
        try c.encode(self.detail, forKey: .detail)
    }
}

public struct GrantResult: Codable, Equatable, Hashable, Sendable {
    public let grant: AccessGrant

    public init(grant: AccessGrant) {
        self.grant = grant
    }

    enum CodingKeys: String, CodingKey {
        case grant
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.grant = try c.decode(AccessGrant.self, forKey: .grant)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.grant, forKey: .grant)
    }
}

/// A harness this core knows, as the apps show its spawn settings
/// (`relay::harness::Descriptor`).
public struct HarnessDescriptor: Codable, Equatable, Hashable, Sendable {
    /// Whether how it is paid for may be stated
    /// (`spawn_harnesses.<id>.billing`).
    public let billing: Bool
    /// Its full-access setting (`spawn_harnesses.<id>.full_access`);
    /// absent when it has none.
    public let fullAccess: FullAccessDescriptor?
    /// Its id, as in `spawn:<id>` and `spawn_harnesses`.
    public let id: String
    /// Its product name, such as `Codex`.
    public let label: String

    public init(billing: Bool, fullAccess: FullAccessDescriptor? = nil, id: String, label: String) {
        self.billing = billing
        self.fullAccess = fullAccess
        self.id = id
        self.label = label
    }

    enum CodingKeys: String, CodingKey {
        case billing
        case fullAccess = "full_access"
        case id
        case label
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.billing = try c.decode(Bool.self, forKey: .billing)
        self.fullAccess = try c.decodeIfPresent(FullAccessDescriptor.self, forKey: .fullAccess)
        self.id = try c.decode(String.self, forKey: .id)
        self.label = try c.decode(String.self, forKey: .label)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.billing, forKey: .billing)
        try c.encodeIfPresent(self.fullAccess, forKey: .fullAccess)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.label, forKey: .label)
    }
}

public struct HelloParams: Codable, Equatable, Hashable, Sendable {
    /// The bridge version the client speaks.
    public let bridgeVersion: Int

    public init(bridgeVersion: Int) {
        self.bridgeVersion = bridgeVersion
    }

    enum CodingKeys: String, CodingKey {
        case bridgeVersion = "bridge_version"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.bridgeVersion = try c.decode(Int.self, forKey: .bridgeVersion)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.bridgeVersion, forKey: .bridgeVersion)
    }
}

public struct HelloResult: Codable, Equatable, Hashable, Sendable {
    public let bridgeVersion: Int
    public let daemonVersion: String
    /// Every method this core answers; clients feature-detect with it.
    public let methods: [String]
    public let pid: Int
    public let topics: [Topic]

    public init(bridgeVersion: Int, daemonVersion: String, methods: [String], pid: Int, topics: [Topic]) {
        self.bridgeVersion = bridgeVersion
        self.daemonVersion = daemonVersion
        self.methods = methods
        self.pid = pid
        self.topics = topics
    }

    enum CodingKeys: String, CodingKey {
        case bridgeVersion = "bridge_version"
        case daemonVersion = "daemon_version"
        case methods
        case pid
        case topics
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.bridgeVersion = try c.decode(Int.self, forKey: .bridgeVersion)
        self.daemonVersion = try c.decode(String.self, forKey: .daemonVersion)
        self.methods = try c.decode([String].self, forKey: .methods)
        self.pid = try c.decode(Int.self, forKey: .pid)
        self.topics = try c.decode([Topic].self, forKey: .topics)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.bridgeVersion, forKey: .bridgeVersion)
        try c.encode(self.daemonVersion, forKey: .daemonVersion)
        try c.encode(self.methods, forKey: .methods)
        try c.encode(self.pid, forKey: .pid)
        try c.encode(self.topics, forKey: .topics)
    }
}

/// `messages.history`'s result, in reading order (replies beneath their
/// parent).
public struct History: Codable, Equatable, Hashable, Sendable {
    public let identity: String
    public let messages: [DirectMessage]

    public init(identity: String, messages: [DirectMessage]) {
        self.identity = identity
        self.messages = messages
    }

    enum CodingKeys: String, CodingKey {
        case identity
        case messages
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.identity = try c.decode(String.self, forKey: .identity)
        self.messages = try c.decode([DirectMessage].self, forKey: .messages)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.identity, forKey: .identity)
        try c.encode(self.messages, forKey: .messages)
    }
}

public struct HistoryPage: Codable, Equatable, Hashable, Sendable {
    public let events: [SessionEvent]
    public let nextCursor: String?
    /// Present when the plan's session retention left older activity out.
    public let retention: HistoryRetention?

    public init(events: [SessionEvent], nextCursor: String? = nil, retention: HistoryRetention? = nil) {
        self.events = events
        self.nextCursor = nextCursor
        self.retention = retention
    }

    enum CodingKeys: String, CodingKey {
        case events
        case nextCursor = "next_cursor"
        case retention
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.events = try c.decode([SessionEvent].self, forKey: .events)
        self.nextCursor = try c.decodeIfPresent(String.self, forKey: .nextCursor)
        self.retention = try c.decodeIfPresent(HistoryRetention.self, forKey: .retention)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.events, forKey: .events)
        try c.encode(self.nextCursor, forKey: .nextCursor)
        try c.encodeIfPresent(self.retention, forKey: .retention)
    }
}

public struct HistoryParams: Codable, Equatable, Hashable, Sendable {
    /// Pages back from this message id.
    public let before: String?
    /// A name (`alice` or `@alice`) or an `agent@machine` address: the 1:1
    /// conversation with it.
    public let endpoint: String
    /// Read only as this account; see `MessagingOwner`.
    public let expect: MessagingOwner?

    public init(before: String? = nil, endpoint: String, expect: MessagingOwner? = nil) {
        self.before = before
        self.endpoint = endpoint
        self.expect = expect
    }

    enum CodingKeys: String, CodingKey {
        case before
        case endpoint
        case expect
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.before = try c.decodeIfPresent(String.self, forKey: .before)
        self.endpoint = try c.decode(String.self, forKey: .endpoint)
        self.expect = try c.decodeIfPresent(MessagingOwner.self, forKey: .expect)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.before, forKey: .before)
        try c.encode(self.endpoint, forKey: .endpoint)
        try c.encodeIfPresent(self.expect, forKey: .expect)
    }
}

/// What a history listing says when older sessions were left out: the
/// plan keeps `days` of history, from `cutoff` (ISO-8601) on.
public struct HistoryRetention: Codable, Equatable, Hashable, Sendable {
    public let cutoff: String
    public let days: Int

    public init(cutoff: String, days: Int) {
        self.cutoff = cutoff
        self.days = days
    }

    enum CodingKeys: String, CodingKey {
        case cutoff
        case days
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.cutoff = try c.decode(String.self, forKey: .cutoff)
        self.days = try c.decode(Int.self, forKey: .days)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.cutoff, forKey: .cutoff)
        try c.encode(self.days, forKey: .days)
    }
}

/// One invocation's terminal result: `text`, or `failure` and no text.
public struct InboxDelivery: Codable, Equatable, Hashable, Sendable {
    public let failure: InboxFailure?
    public let invocationId: String
    public let itemId: String
    public let messageId: String
    public let sender: InboxSender
    /// RFC 3339.
    public let sentAt: String
    public let text: String?

    public init(failure: InboxFailure? = nil, invocationId: String, itemId: String, messageId: String, sender: InboxSender, sentAt: String, text: String? = nil) {
        self.failure = failure
        self.invocationId = invocationId
        self.itemId = itemId
        self.messageId = messageId
        self.sender = sender
        self.sentAt = sentAt
        self.text = text
    }

    enum CodingKeys: String, CodingKey {
        case failure
        case invocationId = "invocation_id"
        case itemId = "item_id"
        case messageId = "message_id"
        case sender
        case sentAt = "sent_at"
        case text
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.failure = try c.decodeIfPresent(InboxFailure.self, forKey: .failure)
        self.invocationId = try c.decode(String.self, forKey: .invocationId)
        self.itemId = try c.decode(String.self, forKey: .itemId)
        self.messageId = try c.decode(String.self, forKey: .messageId)
        self.sender = try c.decode(InboxSender.self, forKey: .sender)
        self.sentAt = try c.decode(String.self, forKey: .sentAt)
        self.text = try c.decodeIfPresent(String.self, forKey: .text)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.failure, forKey: .failure)
        try c.encode(self.invocationId, forKey: .invocationId)
        try c.encode(self.itemId, forKey: .itemId)
        try c.encode(self.messageId, forKey: .messageId)
        try c.encode(self.sender, forKey: .sender)
        try c.encode(self.sentAt, forKey: .sentAt)
        try c.encodeIfPresent(self.text, forKey: .text)
    }
}

/// Why an invocation's terminal result is a failure, not text.
public struct InboxFailure: Codable, Equatable, Hashable, Sendable {
    public let bytes: Int
    public let code: InboxFailureCode
    public let limit: Int

    public init(bytes: Int, code: InboxFailureCode, limit: Int) {
        self.bytes = bytes
        self.code = code
        self.limit = limit
    }

    enum CodingKeys: String, CodingKey {
        case bytes
        case code
        case limit
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.bytes = try c.decode(Int.self, forKey: .bytes)
        self.code = try c.decode(InboxFailureCode.self, forKey: .code)
        self.limit = try c.decode(Int.self, forKey: .limit)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.bytes, forKey: .bytes)
        try c.encode(self.code, forKey: .code)
        try c.encode(self.limit, forKey: .limit)
    }
}

/// The typed code of a terminal failure delivery.
public enum InboxFailureCode: String, Codable, CaseIterable, Hashable, Sendable {
    /// The report was over the invocation's 512 KiB slot.
    case resultTooLarge = "result_too_large"
    /// The reserved slot could not be written.
    case resultWriteFailed = "result_write_failed"

    /// A value this build does not know reads as `result_write_failed`.
    public init(from decoder: Decoder) throws {
        self = InboxFailureCode(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .resultWriteFailed
    }
}

public struct InboxIteratorParams: Codable, Equatable, Hashable, Sendable {
    /// The per-request credential. Omitted on a connection bound by
    /// `spawn_callers.authenticate`, which refuses it.
    public let callerName: String
    public let callerSecret: String?
    public let iteratorId: String

    public init(callerName: String = "", callerSecret: String? = nil, iteratorId: String) {
        self.callerName = callerName
        self.callerSecret = callerSecret
        self.iteratorId = iteratorId
    }

    enum CodingKeys: String, CodingKey {
        case callerName = "caller_name"
        case callerSecret = "caller_secret"
        case iteratorId = "iterator_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerName = try c.decodeIfPresent(String.self, forKey: .callerName) ?? ""
        self.callerSecret = try c.decodeIfPresent(String.self, forKey: .callerSecret)
        self.iteratorId = try c.decode(String.self, forKey: .iteratorId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.callerName, forKey: .callerName)
        try c.encodeIfPresent(self.callerSecret, forKey: .callerSecret)
        try c.encode(self.iteratorId, forKey: .iteratorId)
    }
}

public struct InboxMessage: Codable, Equatable, Hashable, Sendable {
    public let createdAt: String?
    public let id: String
    public let text: String

    public init(createdAt: String? = nil, id: String, text: String) {
        self.createdAt = createdAt
        self.id = id
        self.text = text
    }

    enum CodingKeys: String, CodingKey {
        case createdAt = "created_at"
        case id
        case text
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt)
        self.id = try c.decode(String.self, forKey: .id)
        self.text = try c.decode(String.self, forKey: .text)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.createdAt, forKey: .createdAt)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.text, forKey: .text)
    }
}

public struct InboxNext: Codable, Equatable, Hashable, Sendable {
    public let delivery: InboxDelivery?

    public init(delivery: InboxDelivery? = nil) {
        self.delivery = delivery
    }

    enum CodingKeys: String, CodingKey {
        case delivery
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.delivery = try c.decodeIfPresent(InboxDelivery.self, forKey: .delivery)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.delivery, forKey: .delivery)
    }
}

public struct InboxNextParams: Codable, Equatable, Hashable, Sendable {
    /// The per-request credential. Omitted on a connection bound by
    /// `spawn_callers.authenticate`, which refuses it.
    public let callerName: String
    public let callerSecret: String?
    public let iteratorId: String
    /// At most 30000.
    public let timeoutMs: Int

    public init(callerName: String = "", callerSecret: String? = nil, iteratorId: String, timeoutMs: Int) {
        self.callerName = callerName
        self.callerSecret = callerSecret
        self.iteratorId = iteratorId
        self.timeoutMs = timeoutMs
    }

    enum CodingKeys: String, CodingKey {
        case callerName = "caller_name"
        case callerSecret = "caller_secret"
        case iteratorId = "iterator_id"
        case timeoutMs = "timeout_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerName = try c.decodeIfPresent(String.self, forKey: .callerName) ?? ""
        self.callerSecret = try c.decodeIfPresent(String.self, forKey: .callerSecret)
        self.iteratorId = try c.decode(String.self, forKey: .iteratorId)
        self.timeoutMs = try c.decode(Int.self, forKey: .timeoutMs)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.callerName, forKey: .callerName)
        try c.encodeIfPresent(self.callerSecret, forKey: .callerSecret)
        try c.encode(self.iteratorId, forKey: .iteratorId)
        try c.encode(self.timeoutMs, forKey: .timeoutMs)
    }
}

public struct InboxOpenParams: Codable, Equatable, Hashable, Sendable {
    /// The per-request credential. Omitted on a connection bound by
    /// `spawn_callers.authenticate`, which refuses it.
    public let callerName: String
    public let callerSecret: String?
    public let invocationId: String

    public init(callerName: String = "", callerSecret: String? = nil, invocationId: String) {
        self.callerName = callerName
        self.callerSecret = callerSecret
        self.invocationId = invocationId
    }

    enum CodingKeys: String, CodingKey {
        case callerName = "caller_name"
        case callerSecret = "caller_secret"
        case invocationId = "invocation_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerName = try c.decodeIfPresent(String.self, forKey: .callerName) ?? ""
        self.callerSecret = try c.decodeIfPresent(String.self, forKey: .callerSecret)
        self.invocationId = try c.decode(String.self, forKey: .invocationId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.callerName, forKey: .callerName)
        try c.encodeIfPresent(self.callerSecret, forKey: .callerSecret)
        try c.encode(self.invocationId, forKey: .invocationId)
    }
}

public struct InboxOpened: Codable, Equatable, Hashable, Sendable {
    public let iteratorId: String

    public init(iteratorId: String) {
        self.iteratorId = iteratorId
    }

    enum CodingKeys: String, CodingKey {
        case iteratorId = "iterator_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.iteratorId = try c.decode(String.self, forKey: .iteratorId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.iteratorId, forKey: .iteratorId)
    }
}

/// The sender of a result: the spawned agent.
public struct InboxSender: Codable, Equatable, Hashable, Sendable {
    public let id: String
    public let name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case id
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.name, forKey: .name)
    }
}

/// The method that settled an item.
public enum InboxSettleAction: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    case ack
    case fail
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [InboxSettleAction] = [.ack, .fail]

    public init(rawValue: String) {
        switch rawValue {
        case "ack": self = .ack
        case "fail": self = .fail
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .ack: return "ack"
        case .fail: return "fail"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

/// Exactly `{"relayflows_result": "journaled"}` (ack) or
/// `{"relayflows_result": "rejected"}` (fail).
public struct InboxSettleMetadata: Codable, Equatable, Hashable, Sendable {
    public let relayflowsResult: String

    public init(relayflowsResult: String) {
        self.relayflowsResult = relayflowsResult
    }

    enum CodingKeys: String, CodingKey {
        case relayflowsResult = "relayflows_result"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.relayflowsResult = try c.decode(String.self, forKey: .relayflowsResult)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.relayflowsResult, forKey: .relayflowsResult)
    }
}

public struct InboxSettleParams: Codable, Equatable, Hashable, Sendable {
    /// The per-request credential. Omitted on a connection bound by
    /// `spawn_callers.authenticate`, which refuses it.
    public let callerName: String
    public let callerSecret: String?
    public let itemId: String
    public let metadata: InboxSettleMetadata

    public init(callerName: String = "", callerSecret: String? = nil, itemId: String, metadata: InboxSettleMetadata) {
        self.callerName = callerName
        self.callerSecret = callerSecret
        self.itemId = itemId
        self.metadata = metadata
    }

    enum CodingKeys: String, CodingKey {
        case callerName = "caller_name"
        case callerSecret = "caller_secret"
        case itemId = "item_id"
        case metadata
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerName = try c.decodeIfPresent(String.self, forKey: .callerName) ?? ""
        self.callerSecret = try c.decodeIfPresent(String.self, forKey: .callerSecret)
        self.itemId = try c.decode(String.self, forKey: .itemId)
        self.metadata = try c.decode(InboxSettleMetadata.self, forKey: .metadata)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.callerName, forKey: .callerName)
        try c.encodeIfPresent(self.callerSecret, forKey: .callerSecret)
        try c.encode(self.itemId, forKey: .itemId)
        try c.encode(self.metadata, forKey: .metadata)
    }
}

/// The item's terminal state after a settlement: `ack` gives `acked`,
/// `fail` gives `failed`.
public enum InboxSettleState: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    case acked
    case failed
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [InboxSettleState] = [.acked, .failed]

    public init(rawValue: String) {
        switch rawValue {
        case "acked": self = .acked
        case "failed": self = .failed
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .acked: return "acked"
        case .failed: return "failed"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

/// The terminal settlement receipt of `spawn_callers.inbox.ack` and
/// `spawn_callers.inbox.fail`. An identical repeat (same caller, item,
/// action and metadata) returns the same receipt, `settled_at_ms`
/// included, for the item's 7-day tombstone.
public struct InboxSettled: Codable, Equatable, Hashable, Sendable {
    public let action: InboxSettleAction
    public let itemId: String
    public let messageId: String
    /// Unix epoch milliseconds of the first settlement.
    public let settledAtMs: Int64
    public let state: InboxSettleState

    public init(action: InboxSettleAction, itemId: String, messageId: String, settledAtMs: Int64, state: InboxSettleState) {
        self.action = action
        self.itemId = itemId
        self.messageId = messageId
        self.settledAtMs = settledAtMs
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case action
        case itemId = "item_id"
        case messageId = "message_id"
        case settledAtMs = "settled_at_ms"
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.action = try c.decode(InboxSettleAction.self, forKey: .action)
        self.itemId = try c.decode(String.self, forKey: .itemId)
        self.messageId = try c.decode(String.self, forKey: .messageId)
        self.settledAtMs = try c.decode(Int64.self, forKey: .settledAtMs)
        self.state = try c.decode(InboxSettleState.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.action, forKey: .action)
        try c.encode(self.itemId, forKey: .itemId)
        try c.encode(self.messageId, forKey: .messageId)
        try c.encode(self.settledAtMs, forKey: .settledAtMs)
        try c.encode(self.state, forKey: .state)
    }
}

/// A session holding relay messages it has not read, as `agents.list` and
/// the session socket's `GET /agents` report it.
public struct InboxStall: Codable, Equatable, Hashable, Sendable {
    /// How long the oldest of them has waited.
    public let oldestUndrainedAgeMs: Int64
    /// Relay messages still waiting for the session to consume them.
    public let undrainedCount: Int

    public init(oldestUndrainedAgeMs: Int64, undrainedCount: Int) {
        self.oldestUndrainedAgeMs = oldestUndrainedAgeMs
        self.undrainedCount = undrainedCount
    }

    enum CodingKeys: String, CodingKey {
        case oldestUndrainedAgeMs = "oldest_undrained_age_ms"
        case undrainedCount = "undrained_count"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.oldestUndrainedAgeMs = try c.decode(Int64.self, forKey: .oldestUndrainedAgeMs)
        self.undrainedCount = try c.decode(Int.self, forKey: .undrainedCount)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.oldestUndrainedAgeMs, forKey: .oldestUndrainedAgeMs)
        try c.encode(self.undrainedCount, forKey: .undrainedCount)
    }
}

/// A subscription made or undone.
public struct IntegrationChange: Codable, Equatable, Hashable, Sendable {
    /// Nothing was left to undo.
    public let alreadyUnsubscribed: Bool?
    /// Effective exact provider event filter; omitted means all events.
    public let eventTypes: [String]?
    /// The relayfile paths a subscription delivers.
    public let pathGlob: String?
    public let provider: String
    public let resource: String
    public let subscribed: Bool

    public init(alreadyUnsubscribed: Bool? = nil, eventTypes: [String]? = nil, pathGlob: String? = nil, provider: String, resource: String, subscribed: Bool) {
        self.alreadyUnsubscribed = alreadyUnsubscribed
        self.eventTypes = eventTypes
        self.pathGlob = pathGlob
        self.provider = provider
        self.resource = resource
        self.subscribed = subscribed
    }

    enum CodingKeys: String, CodingKey {
        case alreadyUnsubscribed = "already_unsubscribed"
        case eventTypes = "event_types"
        case pathGlob = "path_glob"
        case provider
        case resource
        case subscribed
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.alreadyUnsubscribed = try c.decodeIfPresent(Bool.self, forKey: .alreadyUnsubscribed)
        self.eventTypes = try c.decodeIfPresent([String].self, forKey: .eventTypes)
        self.pathGlob = try c.decodeIfPresent(String.self, forKey: .pathGlob)
        self.provider = try c.decode(String.self, forKey: .provider)
        self.resource = try c.decode(String.self, forKey: .resource)
        self.subscribed = try c.decode(Bool.self, forKey: .subscribed)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.alreadyUnsubscribed, forKey: .alreadyUnsubscribed)
        try c.encodeIfPresent(self.eventTypes, forKey: .eventTypes)
        try c.encodeIfPresent(self.pathGlob, forKey: .pathGlob)
        try c.encode(self.provider, forKey: .provider)
        try c.encode(self.resource, forKey: .resource)
        try c.encode(self.subscribed, forKey: .subscribed)
    }
}

public struct IntegrationParams: Codable, Equatable, Hashable, Sendable {
    /// Exact provider event names for subscribe; omitted means all events.
    public let eventTypes: [String]?
    public let name: String
    public let provider: String
    public let resource: String

    public init(eventTypes: [String]? = nil, name: String, provider: String, resource: String) {
        self.eventTypes = eventTypes
        self.name = name
        self.provider = provider
        self.resource = resource
    }

    enum CodingKeys: String, CodingKey {
        case eventTypes = "event_types"
        case name
        case provider
        case resource
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.eventTypes = try c.decodeIfPresent([String].self, forKey: .eventTypes)
        self.name = try c.decode(String.self, forKey: .name)
        self.provider = try c.decode(String.self, forKey: .provider)
        self.resource = try c.decode(String.self, forKey: .resource)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.eventTypes, forKey: .eventTypes)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.provider, forKey: .provider)
        try c.encode(self.resource, forKey: .resource)
    }
}

/// The `invalidated` topic: re-fetch `what`.
public struct Invalidation: Codable, Equatable, Hashable, Sendable {
    public let what: Listing

    public init(what: Listing) {
        self.what = what
    }

    enum CodingKeys: String, CodingKey {
        case what
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.what = try c.decode(Listing.self, forKey: .what)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.what, forKey: .what)
    }
}

public struct JournalCompacted: Codable, Equatable, Hashable, Sendable {
    public let removedRecords: Int

    public init(removedRecords: Int) {
        self.removedRecords = removedRecords
    }

    enum CodingKeys: String, CodingKey {
        case removedRecords = "removed_records"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.removedRecords = try c.decode(Int.self, forKey: .removedRecords)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.removedRecords, forKey: .removedRecords)
    }
}

/// What the last inspection of older ai-hist upload schedules found, as
/// fixed labels; never a path or scheduler output.
public enum LegacyScheduleJob: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    case launchdPlistStatusUnknown
    case launchdStatusUnknown
    case cronStatusUnknown
    case homeUnavailable
    case legacyInstallerUnsupported
    /// `~/Library/LaunchAgents/com.ai-hist.push.plist` exists.
    case launchdPlist
    /// launchd has `com.ai-hist.push` loaded.
    case launchdLoaded
    /// The crontab has the `# ai-hist push (managed)` line.
    case managedCron
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [LegacyScheduleJob] = [.launchdPlistStatusUnknown, .launchdStatusUnknown, .cronStatusUnknown, .homeUnavailable, .legacyInstallerUnsupported, .launchdPlist, .launchdLoaded, .managedCron]

    public init(rawValue: String) {
        switch rawValue {
        case "launchd-plist-status-unknown": self = .launchdPlistStatusUnknown
        case "launchd-status-unknown": self = .launchdStatusUnknown
        case "cron-status-unknown": self = .cronStatusUnknown
        case "home-unavailable": self = .homeUnavailable
        case "legacy-installer-unsupported": self = .legacyInstallerUnsupported
        case "launchd-plist": self = .launchdPlist
        case "launchd-loaded": self = .launchdLoaded
        case "managed-cron": self = .managedCron
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .launchdPlistStatusUnknown: return "launchd-plist-status-unknown"
        case .launchdStatusUnknown: return "launchd-status-unknown"
        case .cronStatusUnknown: return "cron-status-unknown"
        case .homeUnavailable: return "home-unavailable"
        case .legacyInstallerUnsupported: return "legacy-installer-unsupported"
        case .launchdPlist: return "launchd-plist"
        case .launchdLoaded: return "launchd-loaded"
        case .managedCron: return "managed-cron"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

/// The level of an activity line.
public enum Level: String, Codable, CaseIterable, Hashable, Sendable {
    case info
    case warning
    case error

    /// A value this build does not know reads as `info`.
    public init(from decoder: Decoder) throws {
        self = Level(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .info
    }
}

public struct LimitParams: Codable, Equatable, Hashable, Sendable {
    public let limit: Int?

    public init(limit: Int? = nil) {
        self.limit = limit
    }

    enum CodingKeys: String, CodingKey {
        case limit
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.limit = try c.decodeIfPresent(Int.self, forKey: .limit)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.limit, forKey: .limit)
    }
}

/// `links.parse`'s parameters. The link's scheme and, for a connect link,
/// its site are the build's own (`AGENT_RELAY_SITE_URL` and
/// `AGENT_RELAY_URL_SCHEME` when the core was built); nothing in the request
/// chooses them.
public struct LinkParams: Codable, Equatable, Hashable, Sendable {
    public let url: String

    public init(url: String) {
        self.url = url
    }

    enum CodingKeys: String, CodingKey {
        case url
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.url = try c.decode(String.self, forKey: .url)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.url, forKey: .url)
    }
}

/// A listing a client re-fetches on `invalidated`.
public enum Listing: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    case agents
    case roster
    case messages
    case people
    case activity
    case sessions
    case fleet
    /// Skip chat's saved conversation.
    case chat
    /// Skip's saved project view and its push receipts.
    case projects
    /// The uploader's status or sessions.
    case uploader
    /// The core's settings, changed from outside the app (an agent's
    /// `PATCH /settings`).
    case settings
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [Listing] = [.agents, .roster, .messages, .people, .activity, .sessions, .fleet, .chat, .projects, .uploader, .settings]

    public init(rawValue: String) {
        switch rawValue {
        case "agents": self = .agents
        case "roster": self = .roster
        case "messages": self = .messages
        case "people": self = .people
        case "activity": self = .activity
        case "sessions": self = .sessions
        case "fleet": self = .fleet
        case "chat": self = .chat
        case "projects": self = .projects
        case "uploader": self = .uploader
        case "settings": self = .settings
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .agents: return "agents"
        case .roster: return "roster"
        case .messages: return "messages"
        case .people: return "people"
        case .activity: return "activity"
        case .sessions: return "sessions"
        case .fleet: return "fleet"
        case .chat: return "chat"
        case .projects: return "projects"
        case .uploader: return "uploader"
        case .settings: return "settings"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

/// Whether a roster agent is running, as Relaycast's presence and this
/// computer's sessions say. A hint for whether a reply can come: what
/// happened to a message is its [`MessageState`].
public enum Liveness: String, Codable, CaseIterable, Hashable, Sendable {
    /// Working: Relaycast saw it within its liveness window; a session on
    /// this computer is running.
    case live
    /// Running, and reported itself idle, waiting or blocked within the
    /// window.
    case idle
    /// Not seen within the window, or a session on this computer that is
    /// not running.
    case offline

    /// A value this build does not know reads as `offline`.
    public init(from decoder: Decoder) throws {
        self = Liveness(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .offline
    }
}

/// An agent on the relay from this computer.
public struct LocalAgent: Codable, Equatable, Hashable, Sendable {
    public let addedBySession: Bool
    public let address: String
    /// The name it was renamed to, if any: another name that reaches it,
    /// shown in its place.
    public let alias: String?
    /// Why this agent's delivery queue could not be read.
    public let deliveryError: String?
    /// Relay messages waiting behind a silent Codex turn or unread in a
    /// terminal Claude Code inbox past the threshold. Absent otherwise and
    /// in older cores.
    public let inboxStall: InboxStall?
    public let integrations: [AgentIntegration]
    /// The name the agent was registered with, which it keeps while on the
    /// relay. Agent methods take this name.
    public let name: String
    public let push: PushState?
    /// ISO-8601, seconds precision.
    public let registeredAt: String
    /// `true` always answers, `false` never, `null` only when the session
    /// cannot answer itself; for Pi and Oh My Pi sessions `null` never.
    public let replyWithFinalAnswer: Bool?
    /// The repository (`owner/name`) the agent's session is in, when
    /// `auto_join_repositories` named it at registration.
    public let repository: String?
    /// For an agent Agent Relay spawned here: its place and lifecycle.
    /// Absent for every other agent and in older cores.
    public let spawn: SpawnedAgentState?
    public let target: Target
    public let title: String
    public let webhook: AgentWebhook?

    public init(addedBySession: Bool, address: String, alias: String? = nil, deliveryError: String? = nil, inboxStall: InboxStall? = nil, integrations: [AgentIntegration], name: String, push: PushState? = nil, registeredAt: String, replyWithFinalAnswer: Bool? = nil, repository: String? = nil, spawn: SpawnedAgentState? = nil, target: Target, title: String, webhook: AgentWebhook? = nil) {
        self.addedBySession = addedBySession
        self.address = address
        self.alias = alias
        self.deliveryError = deliveryError
        self.inboxStall = inboxStall
        self.integrations = integrations
        self.name = name
        self.push = push
        self.registeredAt = registeredAt
        self.replyWithFinalAnswer = replyWithFinalAnswer
        self.repository = repository
        self.spawn = spawn
        self.target = target
        self.title = title
        self.webhook = webhook
    }

    enum CodingKeys: String, CodingKey {
        case addedBySession = "added_by_session"
        case address
        case alias
        case deliveryError = "delivery_error"
        case inboxStall = "inbox_stall"
        case integrations
        case name
        case push
        case registeredAt = "registered_at"
        case replyWithFinalAnswer = "reply_with_final_answer"
        case repository
        case spawn
        case target
        case title
        case webhook
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.addedBySession = try c.decode(Bool.self, forKey: .addedBySession)
        self.address = try c.decode(String.self, forKey: .address)
        self.alias = try c.decodeIfPresent(String.self, forKey: .alias)
        self.deliveryError = try c.decodeIfPresent(String.self, forKey: .deliveryError)
        self.inboxStall = try c.decodeIfPresent(InboxStall.self, forKey: .inboxStall)
        self.integrations = try c.decode([AgentIntegration].self, forKey: .integrations)
        self.name = try c.decode(String.self, forKey: .name)
        self.push = try c.decodeIfPresent(PushState.self, forKey: .push)
        self.registeredAt = try c.decode(String.self, forKey: .registeredAt)
        self.replyWithFinalAnswer = try c.decodeIfPresent(Bool.self, forKey: .replyWithFinalAnswer)
        self.repository = try c.decodeIfPresent(String.self, forKey: .repository)
        self.spawn = try c.decodeIfPresent(SpawnedAgentState.self, forKey: .spawn)
        self.target = try c.decode(Target.self, forKey: .target)
        self.title = try c.decode(String.self, forKey: .title)
        self.webhook = try c.decodeIfPresent(AgentWebhook.self, forKey: .webhook)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.addedBySession, forKey: .addedBySession)
        try c.encode(self.address, forKey: .address)
        try c.encodeIfPresent(self.alias, forKey: .alias)
        try c.encode(self.deliveryError, forKey: .deliveryError)
        try c.encodeIfPresent(self.inboxStall, forKey: .inboxStall)
        try c.encode(self.integrations, forKey: .integrations)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.push, forKey: .push)
        try c.encode(self.registeredAt, forKey: .registeredAt)
        try c.encode(self.replyWithFinalAnswer, forKey: .replyWithFinalAnswer)
        try c.encodeIfPresent(self.repository, forKey: .repository)
        try c.encodeIfPresent(self.spawn, forKey: .spawn)
        try c.encode(self.target, forKey: .target)
        try c.encode(self.title, forKey: .title)
        try c.encode(self.webhook, forKey: .webhook)
    }
}

/// A session on this computer, with its registration when it has one.
public struct LocalSession: Codable, Equatable, Hashable, Sendable {
    /// Registration/transport presence is not proof that the model can
    /// receive a message. Absent on older cores and when no wait is known.
    public let deliveryWait: String?
    public let directory: String?
    /// What holds this session's transcript, for a session that can be
    /// held at all (see [`SessionHolder`]).
    public let holder: SessionHolder?
    /// The app a person chats with the session in, when it is not the
    /// provider's own: `conductor` or `paseo`.
    public let host: String?
    /// Whether the session can take a message now; a registered session
    /// discovery no longer finds is listed with `false`.
    public let live: Bool
    /// Git repository name when local metadata is available, otherwise a
    /// safe working-directory hint. Relay controller roots have no project.
    public let project: String?
    public let registration: SessionRegistration?
    /// Whether discovery found the session's process on this computer:
    /// `false` for a registered session that has ended. A session that runs
    /// but is not `live` cannot take a message yet (a Grok TUI without its
    /// leader, an OpenCode window opened before the plugin). Clients treat a
    /// missing value (an older core) as running.
    public let running: Bool?
    /// The name `agents.register` uses without one.
    public let suggestedName: String
    public let target: Target
    public let title: String
    public let updatedAtMs: Int64?

    public init(deliveryWait: String? = nil, directory: String? = nil, holder: SessionHolder? = nil, host: String? = nil, live: Bool, project: String? = nil, registration: SessionRegistration? = nil, running: Bool? = nil, suggestedName: String, target: Target, title: String, updatedAtMs: Int64? = nil) {
        self.deliveryWait = deliveryWait
        self.directory = directory
        self.holder = holder
        self.host = host
        self.live = live
        self.project = project
        self.registration = registration
        self.running = running
        self.suggestedName = suggestedName
        self.target = target
        self.title = title
        self.updatedAtMs = updatedAtMs
    }

    enum CodingKeys: String, CodingKey {
        case deliveryWait = "delivery_wait"
        case directory
        case holder
        case host
        case live
        case project
        case registration
        case running
        case suggestedName = "suggested_name"
        case target
        case title
        case updatedAtMs = "updated_at_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.deliveryWait = try c.decodeIfPresent(String.self, forKey: .deliveryWait)
        self.directory = try c.decodeIfPresent(String.self, forKey: .directory)
        self.holder = try c.decodeIfPresent(SessionHolder.self, forKey: .holder)
        self.host = try c.decodeIfPresent(String.self, forKey: .host)
        self.live = try c.decode(Bool.self, forKey: .live)
        self.project = try c.decodeIfPresent(String.self, forKey: .project)
        self.registration = try c.decodeIfPresent(SessionRegistration.self, forKey: .registration)
        self.running = try c.decodeIfPresent(Bool.self, forKey: .running)
        self.suggestedName = try c.decode(String.self, forKey: .suggestedName)
        self.target = try c.decode(Target.self, forKey: .target)
        self.title = try c.decode(String.self, forKey: .title)
        self.updatedAtMs = try c.decodeIfPresent(Int64.self, forKey: .updatedAtMs)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.deliveryWait, forKey: .deliveryWait)
        try c.encode(self.directory, forKey: .directory)
        try c.encodeIfPresent(self.holder, forKey: .holder)
        try c.encodeIfPresent(self.host, forKey: .host)
        try c.encode(self.live, forKey: .live)
        try c.encode(self.project, forKey: .project)
        try c.encode(self.registration, forKey: .registration)
        try c.encodeIfPresent(self.running, forKey: .running)
        try c.encode(self.suggestedName, forKey: .suggestedName)
        try c.encode(self.target, forKey: .target)
        try c.encode(self.title, forKey: .title)
        try c.encode(self.updatedAtMs, forKey: .updatedAtMs)
    }
}

/// `sessions.list`'s result.
public struct LocalSessions: Codable, Equatable, Hashable, Sendable {
    public let sessions: [LocalSession]

    public init(sessions: [LocalSession]) {
        self.sessions = sessions
    }

    enum CodingKeys: String, CodingKey {
        case sessions
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessions = try c.decode([LocalSession].self, forKey: .sessions)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessions, forKey: .sessions)
    }
}

public struct LocalTranscriptCursor: Codable, Equatable, Hashable, Sendable {
    public let id: Int64
    public let tsMs: Int64

    public init(id: Int64, tsMs: Int64) {
        self.id = id
        self.tsMs = tsMs
    }

    enum CodingKeys: String, CodingKey {
        case id
        case tsMs = "ts_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(Int64.self, forKey: .id)
        self.tsMs = try c.decode(Int64.self, forKey: .tsMs)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.tsMs, forKey: .tsMs)
    }
}

public struct LocalTranscriptEntry: Codable, Equatable, Hashable, Sendable {
    public let id: String
    /// A copy from embedded transcript bytes in the private reader cache.
    public let imagePath: String?
    /// text, thinking, tool_use, tool_result, or context.
    public let kind: String
    public let role: String
    public let text: String
    public let timestampMs: Int64
    public let truncated: Bool

    public init(id: String, imagePath: String? = nil, kind: String, role: String, text: String, timestampMs: Int64, truncated: Bool) {
        self.id = id
        self.imagePath = imagePath
        self.kind = kind
        self.role = role
        self.text = text
        self.timestampMs = timestampMs
        self.truncated = truncated
    }

    enum CodingKeys: String, CodingKey {
        case id
        case imagePath = "image_path"
        case kind
        case role
        case text
        case timestampMs = "timestamp_ms"
        case truncated
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.imagePath = try c.decodeIfPresent(String.self, forKey: .imagePath)
        self.kind = try c.decode(String.self, forKey: .kind)
        self.role = try c.decode(String.self, forKey: .role)
        self.text = try c.decode(String.self, forKey: .text)
        self.timestampMs = try c.decode(Int64.self, forKey: .timestampMs)
        self.truncated = try c.decode(Bool.self, forKey: .truncated)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.imagePath, forKey: .imagePath)
        try c.encode(self.kind, forKey: .kind)
        try c.encode(self.role, forKey: .role)
        try c.encode(self.text, forKey: .text)
        try c.encode(self.timestampMs, forKey: .timestampMs)
        try c.encode(self.truncated, forKey: .truncated)
    }
}

public struct LocalTranscriptPage: Codable, Equatable, Hashable, Sendable {
    public let entries: [LocalTranscriptEntry]
    /// Where what is written after this page starts: reading from it
    /// follows a transcript still being written. Only `agents.transcript`
    /// sets it.
    public let followCursor: LocalTranscriptCursor?
    public let nextCursor: LocalTranscriptCursor?

    public init(entries: [LocalTranscriptEntry], followCursor: LocalTranscriptCursor? = nil, nextCursor: LocalTranscriptCursor? = nil) {
        self.entries = entries
        self.followCursor = followCursor
        self.nextCursor = nextCursor
    }

    enum CodingKeys: String, CodingKey {
        case entries
        case followCursor = "follow_cursor"
        case nextCursor = "next_cursor"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.entries = try c.decode([LocalTranscriptEntry].self, forKey: .entries)
        self.followCursor = try c.decodeIfPresent(LocalTranscriptCursor.self, forKey: .followCursor)
        self.nextCursor = try c.decodeIfPresent(LocalTranscriptCursor.self, forKey: .nextCursor)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.entries, forKey: .entries)
        try c.encodeIfPresent(self.followCursor, forKey: .followCursor)
        try c.encode(self.nextCursor, forKey: .nextCursor)
    }
}

public struct LocalTranscriptParams: Codable, Equatable, Hashable, Sendable {
    public let cursor: LocalTranscriptCursor?
    /// Background follow read, even when there is no cursor yet.
    public let following: Bool
    public let sessionId: String
    public let source: String

    public init(cursor: LocalTranscriptCursor? = nil, following: Bool = false, sessionId: String, source: String) {
        self.cursor = cursor
        self.following = following
        self.sessionId = sessionId
        self.source = source
    }

    enum CodingKeys: String, CodingKey {
        case cursor
        case following
        case sessionId = "session_id"
        case source
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.cursor = try c.decodeIfPresent(LocalTranscriptCursor.self, forKey: .cursor)
        self.following = try c.decodeIfPresent(Bool.self, forKey: .following) ?? false
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
        self.source = try c.decode(String.self, forKey: .source)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.cursor, forKey: .cursor)
        try c.encode(self.following, forKey: .following)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.source, forKey: .source)
    }
}

/// `account.login_config`'s result: what a self-host site's sign-in page
/// offers, for the sign-in screen to show. `available` is false when the
/// build is for the production site or its site published none; the screen
/// is then shown as it always was. The password, when allowed, is typed on
/// the site's page in the browser, never in the Desktop.
public struct LoginConfig: Codable, Equatable, Hashable, Sendable {
    public let available: Bool
    public let emailLink: Bool
    /// The site's logo: an absolute https URL with no credentials.
    public let logoUrl: String?
    /// The allowed methods in one line, worded the same on every platform.
    public let methodsLine: String?
    /// The Microsoft sign-in's display name, when the site has it configured.
    public let microsoftName: String?
    /// The single sign-on provider's display name, when the site allows it.
    public let oidcName: String?
    /// The organisation's name, shown under the lockup, beside any logo.
    public let orgName: String?
    public let password: Bool

    public init(available: Bool, emailLink: Bool, logoUrl: String? = nil, methodsLine: String? = nil, microsoftName: String? = nil, oidcName: String? = nil, orgName: String? = nil, password: Bool) {
        self.available = available
        self.emailLink = emailLink
        self.logoUrl = logoUrl
        self.methodsLine = methodsLine
        self.microsoftName = microsoftName
        self.oidcName = oidcName
        self.orgName = orgName
        self.password = password
    }

    enum CodingKeys: String, CodingKey {
        case available
        case emailLink = "email_link"
        case logoUrl = "logo_url"
        case methodsLine = "methods_line"
        case microsoftName = "microsoft_name"
        case oidcName = "oidc_name"
        case orgName = "org_name"
        case password
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.available = try c.decode(Bool.self, forKey: .available)
        self.emailLink = try c.decode(Bool.self, forKey: .emailLink)
        self.logoUrl = try c.decodeIfPresent(String.self, forKey: .logoUrl)
        self.methodsLine = try c.decodeIfPresent(String.self, forKey: .methodsLine)
        self.microsoftName = try c.decodeIfPresent(String.self, forKey: .microsoftName)
        self.oidcName = try c.decodeIfPresent(String.self, forKey: .oidcName)
        self.orgName = try c.decodeIfPresent(String.self, forKey: .orgName)
        self.password = try c.decode(Bool.self, forKey: .password)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.available, forKey: .available)
        try c.encode(self.emailLink, forKey: .emailLink)
        try c.encode(self.logoUrl, forKey: .logoUrl)
        try c.encode(self.methodsLine, forKey: .methodsLine)
        try c.encode(self.microsoftName, forKey: .microsoftName)
        try c.encode(self.oidcName, forKey: .oidcName)
        try c.encode(self.orgName, forKey: .orgName)
        try c.encode(self.password, forKey: .password)
    }
}

public struct LoginItemParams: Codable, Equatable, Hashable, Sendable {
    public let enabled: Bool

    public init(enabled: Bool) {
        self.enabled = enabled
    }

    enum CodingKeys: String, CodingKey {
        case enabled
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.enabled = try c.decode(Bool.self, forKey: .enabled)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.enabled, forKey: .enabled)
    }
}

/// Whether the core starts at login (Linux; macOS answers `refused`).
public struct LoginItemState: Codable, Equatable, Hashable, Sendable {
    public let enabled: Bool

    public init(enabled: Bool) {
        self.enabled = enabled
    }

    enum CodingKeys: String, CodingKey {
        case enabled
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.enabled = try c.decode(Bool.self, forKey: .enabled)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.enabled, forKey: .enabled)
    }
}

public struct MachineInfo: Codable, Equatable, Hashable, Sendable {
    public let hostName: String
    /// The address prefix new registrations are issued with.
    public let machinePrefix: String

    public init(hostName: String, machinePrefix: String) {
        self.hostName = hostName
        self.machinePrefix = machinePrefix
    }

    enum CodingKeys: String, CodingKey {
        case hostName = "host_name"
        case machinePrefix = "machine_prefix"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.hostName = try c.decode(String.self, forKey: .hostName)
        self.machinePrefix = try c.decode(String.self, forKey: .machinePrefix)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.hostName, forKey: .hostName)
        try c.encode(self.machinePrefix, forKey: .machinePrefix)
    }
}

/// Launches a provider endpoint owned by the probe. Endpoint, process,
/// socket and credentials are intentionally not accepted from the caller.
public struct ManagedLaunchParams: Codable, Equatable, Hashable, Sendable {
    public let directory: String
    public let executable: String
    public let kind: SessionKind
    public let sessionId: String

    public init(directory: String, executable: String, kind: SessionKind, sessionId: String) {
        self.directory = directory
        self.executable = executable
        self.kind = kind
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case directory
        case executable
        case kind
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.directory = try c.decode(String.self, forKey: .directory)
        self.executable = try c.decode(String.self, forKey: .executable)
        self.kind = try c.decode(SessionKind.self, forKey: .kind)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.directory, forKey: .directory)
        try c.encode(self.executable, forKey: .executable)
        try c.encode(self.kind, forKey: .kind)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

public struct ManagedSessionStarted: Codable, Equatable, Hashable, Sendable {
    public let directory: String?
    public let target: Target
    public let title: String

    public init(directory: String? = nil, target: Target, title: String) {
        self.directory = directory
        self.target = target
        self.title = title
    }

    enum CodingKeys: String, CodingKey {
        case directory
        case target
        case title
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.directory = try c.decodeIfPresent(String.self, forKey: .directory)
        self.target = try c.decode(Target.self, forKey: .target)
        self.title = try c.decode(String.self, forKey: .title)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.directory, forKey: .directory)
        try c.encode(self.target, forKey: .target)
        try c.encode(self.title, forKey: .title)
    }
}

public struct MarkReadParams: Codable, Equatable, Hashable, Sendable {
    /// Mark read only as this account; see `MessagingOwner`.
    public let expect: MessagingOwner?
    /// A message in one of your conversations: it and everything before it
    /// there are read.
    public let messageId: String

    public init(expect: MessagingOwner? = nil, messageId: String) {
        self.expect = expect
        self.messageId = messageId
    }

    enum CodingKeys: String, CodingKey {
        case expect
        case messageId = "message_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.expect = try c.decodeIfPresent(MessagingOwner.self, forKey: .expect)
        self.messageId = try c.decode(String.self, forKey: .messageId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.expect, forKey: .expect)
        try c.encode(self.messageId, forKey: .messageId)
    }
}

/// Sensitive response available only through the same-user local core socket.
/// Never included in status, subscriptions, diagnostics or telemetry.
public struct McpHeaders: Codable, Equatable, Hashable, Sendable {
    public let headers: [String: String]

    public init(headers: [String: String]) {
        self.headers = headers
    }

    enum CodingKeys: String, CodingKey {
        case headers
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.headers = try c.decode([String: String].self, forKey: .headers)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.headers, forKey: .headers)
    }
}

/// Pinned destination for the credential-only hosted MCP header helper.
public struct McpHeadersParams: Codable, Equatable, Hashable, Sendable {
    public let accountId: String
    public let provider: String?
    public let siteUrl: String
    public let workspaceId: String

    public init(accountId: String, provider: String? = nil, siteUrl: String, workspaceId: String) {
        self.accountId = accountId
        self.provider = provider
        self.siteUrl = siteUrl
        self.workspaceId = workspaceId
    }

    enum CodingKeys: String, CodingKey {
        case accountId = "account_id"
        case provider
        case siteUrl = "site_url"
        case workspaceId = "workspace_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.accountId = try c.decode(String.self, forKey: .accountId)
        self.provider = try c.decodeIfPresent(String.self, forKey: .provider)
        self.siteUrl = try c.decode(String.self, forKey: .siteUrl)
        self.workspaceId = try c.decode(String.self, forKey: .workspaceId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.accountId, forKey: .accountId)
        try c.encodeIfPresent(self.provider, forKey: .provider)
        try c.encode(self.siteUrl, forKey: .siteUrl)
        try c.encode(self.workspaceId, forKey: .workspaceId)
    }
}

/// `messages.inbox`'s result: what Relaycast counts as unread for you.
/// The count is Relaycast's own read state, shared by every device you
/// read on (the desktop, the iOS app and the dashboard).
public struct MessageInbox: Codable, Equatable, Hashable, Sendable {
    /// Your relay identity's name.
    public let identity: String
    /// Direct conversations with messages from the other side you have not
    /// read; none when everything is read.
    public let unread: [UnreadConversation]
    /// Channels you are a member of with top-level messages you have not
    /// read.
    public let unreadChannels: [UnreadChannel]

    public init(identity: String, unread: [UnreadConversation], unreadChannels: [UnreadChannel]) {
        self.identity = identity
        self.unread = unread
        self.unreadChannels = unreadChannels
    }

    enum CodingKeys: String, CodingKey {
        case identity
        case unread
        case unreadChannels = "unread_channels"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.identity = try c.decode(String.self, forKey: .identity)
        self.unread = try c.decode([UnreadConversation].self, forKey: .unread)
        self.unreadChannels = try c.decode([UnreadChannel].self, forKey: .unreadChannels)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.identity, forKey: .identity)
        try c.encode(self.unread, forKey: .unread)
        try c.encode(self.unreadChannels, forKey: .unreadChannels)
    }
}

/// What Relaycast holds for one message to an agent: its delivery row in
/// the agent's `pending_deliveries`, or that it has none.
public enum MessageState: String, Codable, CaseIterable, Hashable, Sendable {
    /// Relaycast holds it: not yet handed to the agent's host.
    case queued
    /// Relaycast handed it to the agent's host, which has not acknowledged
    /// it yet.
    case delivered
    /// Relaycast no longer holds it: the agent acknowledged it (or refused
    /// it).
    case pickedUp = "picked_up"
    /// Picked up by an agent on this computer whose Claude Code holds it for
    /// the person's approval before the session sees it.
    case heldForApproval = "held_for_approval"
    /// No agent has that name or address.
    case noSuchAgent = "no_such_agent"

    /// A value this build does not know reads as `queued`.
    public init(from decoder: Decoder) throws {
        self = MessageState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .queued
    }
}

/// The signed-in account a call to read or send as yourself is meant for.
/// Given, the core refuses the call with `conflict` before it reaches
/// Relaycast unless this account is signed in and the identity it would use
/// was issued for it, so a call made just before an account switch never
/// reads or sends as the next account.
public struct MessagingOwner: Codable, Equatable, Hashable, Sendable {
    /// The Agent Relay site, as the state snapshot's account reports it.
    public let siteUrl: String
    /// The signed-in person's Cloud user id.
    public let userId: String
    public let workspaceId: String

    public init(siteUrl: String, userId: String, workspaceId: String) {
        self.siteUrl = siteUrl
        self.userId = userId
        self.workspaceId = workspaceId
    }

    enum CodingKeys: String, CodingKey {
        case siteUrl = "site_url"
        case userId = "user_id"
        case workspaceId = "workspace_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.siteUrl = try c.decode(String.self, forKey: .siteUrl)
        self.userId = try c.decode(String.self, forKey: .userId)
        self.workspaceId = try c.decode(String.self, forKey: .workspaceId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.siteUrl, forKey: .siteUrl)
        try c.encode(self.userId, forKey: .userId)
        try c.encode(self.workspaceId, forKey: .workspaceId)
    }
}

public struct NameParams: Codable, Equatable, Hashable, Sendable {
    public let name: String

    public init(name: String) {
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.name, forKey: .name)
    }
}

/// A method that takes no parameters: anything but an object is refused.
public struct NoParams: Codable, Equatable, Hashable, Sendable {
    public init() {
    }
}

/// The node's reachability, as of `at`.
public struct NodeEvidence: Codable, Equatable, Hashable, Sendable {
    /// When it was last seen (ISO-8601); kept when the evidence went stale.
    public let at: String?
    public let state: NodeReach

    public init(at: String? = nil, state: NodeReach) {
        self.at = at
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case at
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.at = try c.decodeIfPresent(String.self, forKey: .at)
        self.state = try c.decode(NodeReach.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.at, forKey: .at)
        try c.encode(self.state, forKey: .state)
    }
}

/// Whether this computer's spawn node reaches Agent Relay.
public enum NodeReach: String, Codable, CaseIterable, Hashable, Sendable {
    /// A heartbeat went out recently.
    case reachable
    /// The connection is down.
    case unreachable
    /// No recent evidence either way.
    case unknown

    /// A value this build does not know reads as `unknown`.
    public init(from decoder: Decoder) throws {
        self = NodeReach(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
    }
}

/// What the app last read of the OS's permission for its notifications;
/// it never asks for it to read it.
public enum NotificationPermission: String, Codable, CaseIterable, Hashable, Sendable {
    case allowed
    case denied
    /// The app cannot read it (Linux), or the person has not been asked.
    case unknown
}

/// `openclaw.relay_tools.connect`: `waiting` with the page the person
/// approves on, or `connected` (no URL) when OpenClaw was already signed in.
public struct OpenClawToolsConnect: Codable, Equatable, Hashable, Sendable {
    public let authorizationUrl: String?
    public let state: OpenClawToolsState

    public init(authorizationUrl: String? = nil, state: OpenClawToolsState) {
        self.authorizationUrl = authorizationUrl
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case authorizationUrl = "authorization_url"
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.authorizationUrl = try c.decodeIfPresent(String.self, forKey: .authorizationUrl)
        self.state = try c.decode(OpenClawToolsState.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.authorizationUrl, forKey: .authorizationUrl)
        try c.encode(self.state, forKey: .state)
    }
}

/// Whether the person's OpenClaw agents can use Agent Relay's tools.
public enum OpenClawToolsState: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    /// OpenClaw is off or not set up, its command-line tool cannot be
    /// found, or it cannot sign in to MCP servers; `detail` says which.
    case unavailable
    /// Not signed in yet (or the sign-in lapsed): Connect starts it.
    case notConnected
    /// `openclaw mcp login` is waiting for the person to approve in the
    /// browser.
    case waiting
    /// OpenClaw holds Agent Relay's MCP credentials.
    case connected
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [OpenClawToolsState] = [.unavailable, .notConnected, .waiting, .connected]

    public init(rawValue: String) {
        switch rawValue {
        case "unavailable": self = .unavailable
        case "not_connected": self = .notConnected
        case "waiting": self = .waiting
        case "connected": self = .connected
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .unavailable: return "unavailable"
        case .notConnected: return "not_connected"
        case .waiting: return "waiting"
        case .connected: return "connected"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

/// `openclaw.relay_tools.status`.
public struct OpenClawToolsStatus: Codable, Equatable, Hashable, Sendable {
    /// Why the tools are unavailable, or why the last sign-in failed, in
    /// words the apps show as they are.
    public let detail: String?
    public let state: OpenClawToolsState

    public init(detail: String? = nil, state: OpenClawToolsState) {
        self.detail = detail
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case detail
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.detail = try c.decodeIfPresent(String.self, forKey: .detail)
        self.state = try c.decode(OpenClawToolsState.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.detail, forKey: .detail)
        try c.encode(self.state, forKey: .state)
    }
}

/// What the organization's workspace policy does to this computer's
/// settings, by key, for Settings to label each row.
public struct OrganizationPolicyState: Codable, Equatable, Hashable, Sendable {
    /// Settings whose value came from the organization as a starting point
    /// the person may change. Settings labels each "Managed by your
    /// organization."
    public let defaults: [String]
    /// Settings the organization set: the person cannot change them. Settings
    /// labels each "This setting is set by your organization."
    public let locked: [String]
    /// Whether this computer was enrolled with the organization's consent.
    public let managed: Bool
    /// Settings the organization would turn on or widen but that only the
    /// person turns on: they apply only on a computer enrolled with the
    /// organization's consent for that setting, so here the person's own
    /// value stays and the organization sees the difference.
    public let mismatched: [String]

    public init(defaults: [String], locked: [String], managed: Bool, mismatched: [String]) {
        self.defaults = defaults
        self.locked = locked
        self.managed = managed
        self.mismatched = mismatched
    }

    enum CodingKeys: String, CodingKey {
        case defaults
        case locked
        case managed
        case mismatched
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.defaults = try c.decode([String].self, forKey: .defaults)
        self.locked = try c.decode([String].self, forKey: .locked)
        self.managed = try c.decode(Bool.self, forKey: .managed)
        self.mismatched = try c.decode([String].self, forKey: .mismatched)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.defaults, forKey: .defaults)
        try c.encode(self.locked, forKey: .locked)
        try c.encode(self.managed, forKey: .managed)
        try c.encode(self.mismatched, forKey: .mismatched)
    }
}

public struct OwnerInboxAnswerParams: Codable, Equatable, Hashable, Sendable {
    /// 1 to 4000 characters.
    public let answer: String
    /// The question's `huq_…` id.
    public let requestId: String

    public init(answer: String, requestId: String) {
        self.answer = answer
        self.requestId = requestId
    }

    enum CodingKeys: String, CodingKey {
        case answer
        case requestId = "request_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.answer = try c.decode(String.self, forKey: .answer)
        self.requestId = try c.decode(String.self, forKey: .requestId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.answer, forKey: .answer)
        try c.encode(self.requestId, forKey: .requestId)
    }
}

public struct OwnerInboxDecideParams: Codable, Equatable, Hashable, Sendable {
    public let decision: OwnerInboxDecision
    /// The approval request's `apq_…` id.
    public let requestId: String

    public init(decision: OwnerInboxDecision, requestId: String) {
        self.decision = decision
        self.requestId = requestId
    }

    enum CodingKeys: String, CodingKey {
        case decision
        case requestId = "request_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.decision = try c.decode(OwnerInboxDecision.self, forKey: .decision)
        self.requestId = try c.decode(String.self, forKey: .requestId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.decision, forKey: .decision)
        try c.encode(self.requestId, forKey: .requestId)
    }
}

/// An approval request decided from this app.
public struct OwnerInboxDecided: Codable, Equatable, Hashable, Sendable {
    /// The approval the agent now holds, when approved.
    public let approvalId: String?
    public let state: OwnerInboxState
    /// `approved` or `denied`, as the site reported it.
    public let status: String

    public init(approvalId: String? = nil, state: OwnerInboxState, status: String) {
        self.approvalId = approvalId
        self.state = state
        self.status = status
    }

    enum CodingKeys: String, CodingKey {
        case approvalId = "approval_id"
        case state
        case status
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.approvalId = try c.decodeIfPresent(String.self, forKey: .approvalId)
        self.state = try c.decode(OwnerInboxState.self, forKey: .state)
        self.status = try c.decode(String.self, forKey: .status)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.approvalId, forKey: .approvalId)
        try c.encode(self.state, forKey: .state)
        try c.encode(self.status, forKey: .status)
    }
}

public enum OwnerInboxDecision: String, Codable, CaseIterable, Hashable, Sendable {
    case approve
    case deny
}

/// One pending item.
public struct OwnerInboxItem: Codable, Equatable, Hashable, Sendable {
    /// An approval request's exact actions, as the site sent them.
    public let actions: [JSONValue]
    /// A system notification was requested for this item.
    public let alerted: Bool
    /// RFC 3339, as the site sent it.
    public let createdAt: String
    /// When an approval request expires (RFC 3339).
    public let expiresAt: String?
    public let kind: OwnerInboxKind
    /// An approval request's note from the agent.
    public let note: String?
    /// A question's text.
    public let question: String?
    /// `huq_…` for a question, `apq_…` for an approval request.
    public let requestId: String
    public let requesterAgentId: String?
    /// The agent that asked, as Agent Relay names it.
    public let requesterName: String?
    public let severity: OwnerInboxSeverity
    /// Whether an approval is used up by one action.
    public let singleUse: Bool?

    public init(actions: [JSONValue] = [], alerted: Bool, createdAt: String, expiresAt: String? = nil, kind: OwnerInboxKind, note: String? = nil, question: String? = nil, requestId: String, requesterAgentId: String? = nil, requesterName: String? = nil, severity: OwnerInboxSeverity, singleUse: Bool? = nil) {
        self.actions = actions
        self.alerted = alerted
        self.createdAt = createdAt
        self.expiresAt = expiresAt
        self.kind = kind
        self.note = note
        self.question = question
        self.requestId = requestId
        self.requesterAgentId = requesterAgentId
        self.requesterName = requesterName
        self.severity = severity
        self.singleUse = singleUse
    }

    enum CodingKeys: String, CodingKey {
        case actions
        case alerted
        case createdAt = "created_at"
        case expiresAt = "expires_at"
        case kind
        case note
        case question
        case requestId = "request_id"
        case requesterAgentId = "requester_agent_id"
        case requesterName = "requester_name"
        case severity
        case singleUse = "single_use"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.actions = try c.decodeIfPresent([JSONValue].self, forKey: .actions) ?? []
        self.alerted = try c.decode(Bool.self, forKey: .alerted)
        self.createdAt = try c.decode(String.self, forKey: .createdAt)
        self.expiresAt = try c.decodeIfPresent(String.self, forKey: .expiresAt)
        self.kind = try c.decode(OwnerInboxKind.self, forKey: .kind)
        self.note = try c.decodeIfPresent(String.self, forKey: .note)
        self.question = try c.decodeIfPresent(String.self, forKey: .question)
        self.requestId = try c.decode(String.self, forKey: .requestId)
        self.requesterAgentId = try c.decodeIfPresent(String.self, forKey: .requesterAgentId)
        self.requesterName = try c.decodeIfPresent(String.self, forKey: .requesterName)
        self.severity = try c.decode(OwnerInboxSeverity.self, forKey: .severity)
        self.singleUse = try c.decodeIfPresent(Bool.self, forKey: .singleUse)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.actions, forKey: .actions)
        try c.encode(self.alerted, forKey: .alerted)
        try c.encode(self.createdAt, forKey: .createdAt)
        try c.encode(self.expiresAt, forKey: .expiresAt)
        try c.encode(self.kind, forKey: .kind)
        try c.encode(self.note, forKey: .note)
        try c.encode(self.question, forKey: .question)
        try c.encode(self.requestId, forKey: .requestId)
        try c.encode(self.requesterAgentId, forKey: .requesterAgentId)
        try c.encode(self.requesterName, forKey: .requesterName)
        try c.encode(self.severity, forKey: .severity)
        try c.encode(self.singleUse, forKey: .singleUse)
    }
}

/// What an item asks for.
public enum OwnerInboxKind: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    /// An agent's question, answered in words.
    case question
    /// An agent's request to run exact actions, approved or denied.
    case approval
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [OwnerInboxKind] = [.question, .approval]

    public init(rawValue: String) {
        switch rawValue {
        case "question": self = .question
        case "approval": self = .approval
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .question: return "question"
        case .approval: return "approval"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

/// How soon the owner is needed. Blocking and urgent items raise a system
/// notification once; normal items only count.
public enum OwnerInboxSeverity: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    case blocking
    case urgent
    case normal
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [OwnerInboxSeverity] = [.blocking, .urgent, .normal]

    public init(rawValue: String) {
        switch rawValue {
        case "blocking": self = .blocking
        case "urgent": self = .urgent
        case "normal": self = .normal
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .blocking: return "blocking"
        case .urgent: return "urgent"
        case .normal: return "normal"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

/// The inbox of the person signed in, in the active workspace: pending
/// items, most severe first, then oldest.
public struct OwnerInboxState: Codable, Equatable, Hashable, Sendable {
    /// How many items are pending (all severities).
    public let count: Int
    public let items: [OwnerInboxItem]
    /// Whether blocking and urgent items get a system notification:
    /// `ready` (they are requested), `no_app` (no app reported lately that
    /// it can show one), `denied`, `unsupported`, `store_failed` (held until
    /// the record of notified items can be saved) or `failed`. Never a
    /// claim that the OS displayed a banner.
    public let notificationStatus: String
    /// Changes whenever `items`, `count` or `withdrawn` change.
    public let revision: Int
    /// Someone is signed in.
    public let signedIn: Bool
    /// `signed_out`, `loading`, `ready`, `offline` (the items shown may be
    /// stale), `sign_in_again` or `unavailable` (the site has no inbox for
    /// this sign-in).
    public let status: String
    /// The site holds more than these.
    public let truncated: Bool
    /// Request ids whose notification was requested and that are no longer
    /// pending, newest last, kept a few minutes: an app may remove a
    /// notification it still shows for them.
    public let withdrawn: [String]

    public init(count: Int, items: [OwnerInboxItem], notificationStatus: String, revision: Int, signedIn: Bool, status: String, truncated: Bool, withdrawn: [String]) {
        self.count = count
        self.items = items
        self.notificationStatus = notificationStatus
        self.revision = revision
        self.signedIn = signedIn
        self.status = status
        self.truncated = truncated
        self.withdrawn = withdrawn
    }

    enum CodingKeys: String, CodingKey {
        case count
        case items
        case notificationStatus = "notification_status"
        case revision
        case signedIn = "signed_in"
        case status
        case truncated
        case withdrawn
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.count = try c.decode(Int.self, forKey: .count)
        self.items = try c.decode([OwnerInboxItem].self, forKey: .items)
        self.notificationStatus = try c.decode(String.self, forKey: .notificationStatus)
        self.revision = try c.decode(Int.self, forKey: .revision)
        self.signedIn = try c.decode(Bool.self, forKey: .signedIn)
        self.status = try c.decode(String.self, forKey: .status)
        self.truncated = try c.decode(Bool.self, forKey: .truncated)
        self.withdrawn = try c.decode([String].self, forKey: .withdrawn)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.count, forKey: .count)
        try c.encode(self.items, forKey: .items)
        try c.encode(self.notificationStatus, forKey: .notificationStatus)
        try c.encode(self.revision, forKey: .revision)
        try c.encode(self.signedIn, forKey: .signedIn)
        try c.encode(self.status, forKey: .status)
        try c.encode(self.truncated, forKey: .truncated)
        try c.encode(self.withdrawn, forKey: .withdrawn)
    }
}

/// A workspace member who could be granted access.
public struct PendingSeat: Codable, Equatable, Hashable, Sendable {
    public let avatarUrl: String?
    public let identityHash: String
    public let joinedAtMs: Int64?
    public let name: String
    /// Cloud's role, lowercased.
    public let role: String
    public let userId: String

    public init(avatarUrl: String? = nil, identityHash: String, joinedAtMs: Int64? = nil, name: String, role: String, userId: String) {
        self.avatarUrl = avatarUrl
        self.identityHash = identityHash
        self.joinedAtMs = joinedAtMs
        self.name = name
        self.role = role
        self.userId = userId
    }

    enum CodingKeys: String, CodingKey {
        case avatarUrl = "avatar_url"
        case identityHash = "identity_hash"
        case joinedAtMs = "joined_at_ms"
        case name
        case role
        case userId = "user_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.avatarUrl = try c.decodeIfPresent(String.self, forKey: .avatarUrl)
        self.identityHash = try c.decode(String.self, forKey: .identityHash)
        self.joinedAtMs = try c.decodeIfPresent(Int64.self, forKey: .joinedAtMs)
        self.name = try c.decode(String.self, forKey: .name)
        self.role = try c.decode(String.self, forKey: .role)
        self.userId = try c.decode(String.self, forKey: .userId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.avatarUrl, forKey: .avatarUrl)
        try c.encode(self.identityHash, forKey: .identityHash)
        try c.encode(self.joinedAtMs, forKey: .joinedAtMs)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.role, forKey: .role)
        try c.encode(self.userId, forKey: .userId)
    }
}

/// `people.list`'s result, sorted by name.
public struct People: Codable, Equatable, Hashable, Sendable {
    public let people: [WorkspacePerson]

    public init(people: [WorkspacePerson]) {
        self.people = people
    }

    enum CodingKeys: String, CodingKey {
        case people
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.people = try c.decode([WorkspacePerson].self, forKey: .people)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.people, forKey: .people)
    }
}

/// Relaycast refused something because the plan's cap is reached.
public struct PlanLimitExceeded: Codable, Equatable, Hashable, Sendable {
    /// How many the workspace has now.
    public let current: Int
    public let limit: PlanLimitKind
    /// The cap.
    public let max: Int
    /// The plan's key (`intro`).
    public let plan: String

    public init(current: Int, limit: PlanLimitKind, max: Int, plan: String) {
        self.current = current
        self.limit = limit
        self.max = max
        self.plan = plan
    }

    enum CodingKeys: String, CodingKey {
        case current
        case limit
        case max
        case plan
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.current = try c.decode(Int.self, forKey: .current)
        self.limit = try c.decode(PlanLimitKind.self, forKey: .limit)
        self.max = try c.decode(Int.self, forKey: .max)
        self.plan = try c.decode(String.self, forKey: .plan)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.current, forKey: .current)
        try c.encode(self.limit, forKey: .limit)
        try c.encode(self.max, forKey: .max)
        try c.encode(self.plan, forKey: .plan)
    }
}

/// Which cap a refusal names.
public enum PlanLimitKind: String, Codable, CaseIterable, Hashable, Sendable {
    case devices
    case agents
    case humans
    /// A cap this build does not know.
    case other

    /// A value this build does not know reads as `other`.
    public init(from decoder: Decoder) throws {
        self = PlanLimitKind(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .other
    }
}

/// A plan's caps; `null` is unlimited.
public struct PlanLimits: Codable, Equatable, Hashable, Sendable {
    public let agents: Int?
    public let devices: Int?
    public let humans: Int?
    public let sessionRetentionDays: Int?

    public init(agents: Int? = nil, devices: Int? = nil, humans: Int? = nil, sessionRetentionDays: Int? = nil) {
        self.agents = agents
        self.devices = devices
        self.humans = humans
        self.sessionRetentionDays = sessionRetentionDays
    }

    enum CodingKeys: String, CodingKey {
        case agents
        case devices
        case humans
        case sessionRetentionDays = "session_retention_days"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agents = try c.decodeIfPresent(Int.self, forKey: .agents)
        self.devices = try c.decodeIfPresent(Int.self, forKey: .devices)
        self.humans = try c.decodeIfPresent(Int.self, forKey: .humans)
        self.sessionRetentionDays = try c.decodeIfPresent(Int.self, forKey: .sessionRetentionDays)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agents, forKey: .agents)
        try c.encode(self.devices, forKey: .devices)
        try c.encode(self.humans, forKey: .humans)
        try c.encode(self.sessionRetentionDays, forKey: .sessionRetentionDays)
    }
}

public struct PreviewParams: Codable, Equatable, Hashable, Sendable {
    /// At most 100.
    public let limit: Int?
    /// Re-read local history rather than the probe's cache.
    public let refresh: Bool

    public init(limit: Int? = nil, refresh: Bool = false) {
        self.limit = limit
        self.refresh = refresh
    }

    enum CodingKeys: String, CodingKey {
        case limit
        case refresh
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.limit = try c.decodeIfPresent(Int.self, forKey: .limit)
        self.refresh = try c.decodeIfPresent(Bool.self, forKey: .refresh) ?? false
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.limit, forKey: .limit)
        try c.encode(self.refresh, forKey: .refresh)
    }
}

/// A spawned agent's process liveness, as of `at`.
public struct ProcessEvidence: Codable, Equatable, Hashable, Sendable {
    public let at: String?
    public let state: ProcessLiveness

    public init(at: String? = nil, state: ProcessLiveness) {
        self.at = at
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case at
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.at = try c.decodeIfPresent(String.self, forKey: .at)
        self.state = try c.decode(ProcessLiveness.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.at, forKey: .at)
        try c.encode(self.state, forKey: .state)
    }
}

/// Whether a spawned agent's session runs.
public enum ProcessLiveness: String, Codable, CaseIterable, Hashable, Sendable {
    case running
    case unknown
    /// Seen to have ended: crashed, finished, or a Codex thread no longer
    /// loaded anywhere.
    case exited

    /// A value this build does not know reads as `unknown`.
    public init(from decoder: Decoder) throws {
        self = ProcessLiveness(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
    }
}

public struct Project: Codable, Equatable, Hashable, Sendable {
    public let id: String
    public let lastActiveAt: String?
    public let name: String
    public let next: String?
    public let repositories: [String]
    public let sessions: [ProjectSession]
    public let state: SkipWorkState
    public let summary: String

    public init(id: String, lastActiveAt: String? = nil, name: String, next: String? = nil, repositories: [String], sessions: [ProjectSession], state: SkipWorkState, summary: String) {
        self.id = id
        self.lastActiveAt = lastActiveAt
        self.name = name
        self.next = next
        self.repositories = repositories
        self.sessions = sessions
        self.state = state
        self.summary = summary
    }

    enum CodingKeys: String, CodingKey {
        case id
        case lastActiveAt = "last_active_at"
        case name
        case next
        case repositories
        case sessions
        case state
        case summary
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.lastActiveAt = try c.decodeIfPresent(String.self, forKey: .lastActiveAt)
        self.name = try c.decode(String.self, forKey: .name)
        self.next = try c.decodeIfPresent(String.self, forKey: .next)
        self.repositories = try c.decode([String].self, forKey: .repositories)
        self.sessions = try c.decode([ProjectSession].self, forKey: .sessions)
        self.state = try c.decode(SkipWorkState.self, forKey: .state)
        self.summary = try c.decode(String.self, forKey: .summary)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.lastActiveAt, forKey: .lastActiveAt)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.next, forKey: .next)
        try c.encode(self.repositories, forKey: .repositories)
        try c.encode(self.sessions, forKey: .sessions)
        try c.encode(self.state, forKey: .state)
        try c.encode(self.summary, forKey: .summary)
    }
}

public struct ProjectSession: Codable, Equatable, Hashable, Sendable {
    /// `SOURCE:ID`.
    public let key: String
    public let lastActiveAt: String?
    /// The message Skip sends to move a ready session along.
    public let nudge: String?
    /// What `chat.push` takes; null when there is nothing to push.
    public let pushKey: String?
    public let reason: String
    public let receipt: SendReceipt?
    public let sessionId: String
    public let source: String
    public let state: SkipWorkState
    public let title: String

    public init(key: String, lastActiveAt: String? = nil, nudge: String? = nil, pushKey: String? = nil, reason: String, receipt: SendReceipt? = nil, sessionId: String, source: String, state: SkipWorkState, title: String) {
        self.key = key
        self.lastActiveAt = lastActiveAt
        self.nudge = nudge
        self.pushKey = pushKey
        self.reason = reason
        self.receipt = receipt
        self.sessionId = sessionId
        self.source = source
        self.state = state
        self.title = title
    }

    enum CodingKeys: String, CodingKey {
        case key
        case lastActiveAt = "last_active_at"
        case nudge
        case pushKey = "push_key"
        case reason
        case receipt
        case sessionId = "session_id"
        case source
        case state
        case title
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.key = try c.decode(String.self, forKey: .key)
        self.lastActiveAt = try c.decodeIfPresent(String.self, forKey: .lastActiveAt)
        self.nudge = try c.decodeIfPresent(String.self, forKey: .nudge)
        self.pushKey = try c.decodeIfPresent(String.self, forKey: .pushKey)
        self.reason = try c.decode(String.self, forKey: .reason)
        self.receipt = try c.decodeIfPresent(SendReceipt.self, forKey: .receipt)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
        self.source = try c.decode(String.self, forKey: .source)
        self.state = try c.decode(SkipWorkState.self, forKey: .state)
        self.title = try c.decode(String.self, forKey: .title)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.key, forKey: .key)
        try c.encode(self.lastActiveAt, forKey: .lastActiveAt)
        try c.encode(self.nudge, forKey: .nudge)
        try c.encode(self.pushKey, forKey: .pushKey)
        try c.encode(self.reason, forKey: .reason)
        try c.encode(self.receipt, forKey: .receipt)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.source, forKey: .source)
        try c.encode(self.state, forKey: .state)
        try c.encode(self.title, forKey: .title)
    }
}

public struct ProjectsReport: Codable, Equatable, Hashable, Sendable {
    public let briefing: SkipBriefing
    /// ISO-8601.
    public let generatedAt: String
    public let projects: [Project]

    public init(briefing: SkipBriefing, generatedAt: String, projects: [Project]) {
        self.briefing = briefing
        self.generatedAt = generatedAt
        self.projects = projects
    }

    enum CodingKeys: String, CodingKey {
        case briefing
        case generatedAt = "generated_at"
        case projects
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.briefing = try c.decode(SkipBriefing.self, forKey: .briefing)
        self.generatedAt = try c.decode(String.self, forKey: .generatedAt)
        self.projects = try c.decode([Project].self, forKey: .projects)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.briefing, forKey: .briefing)
        try c.encode(self.generatedAt, forKey: .generatedAt)
        try c.encode(self.projects, forKey: .projects)
    }
}

/// `chat.projects`'s result.
public struct ProjectsState: Codable, Equatable, Hashable, Sendable {
    /// Cloud owns durable generation; false identifies the legacy refresh-on-view API.
    public let durable: Bool?
    /// Saved content is available, but the latest Cloud read failed.
    public let error: String?
    /// A rebuild is running.
    public let refreshing: Bool
    /// Null before the first view is built.
    public let report: ProjectsReport?
    /// Older than 15 minutes.
    public let stale: Bool

    public init(durable: Bool? = nil, error: String? = nil, refreshing: Bool, report: ProjectsReport? = nil, stale: Bool) {
        self.durable = durable
        self.error = error
        self.refreshing = refreshing
        self.report = report
        self.stale = stale
    }

    enum CodingKeys: String, CodingKey {
        case durable
        case error
        case refreshing
        case report
        case stale
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.durable = try c.decodeIfPresent(Bool.self, forKey: .durable)
        self.error = try c.decodeIfPresent(String.self, forKey: .error)
        self.refreshing = try c.decode(Bool.self, forKey: .refreshing)
        self.report = try c.decodeIfPresent(ProjectsReport.self, forKey: .report)
        self.stale = try c.decode(Bool.self, forKey: .stale)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.durable, forKey: .durable)
        try c.encode(self.error, forKey: .error)
        try c.encode(self.refreshing, forKey: .refreshing)
        try c.encode(self.report, forKey: .report)
        try c.encode(self.stale, forKey: .stale)
    }
}

/// A suggestion for the owner to review, one row per catalogue service; it
/// grants nothing by itself.
public struct Proposal: Codable, Equatable, Hashable, Sendable {
    /// Cloud's own reasoning, when it sent one.
    public let rationale: String?
    public let scopes: [Scope]
    public let source: ProposalSource

    public init(rationale: String? = nil, scopes: [Scope], source: ProposalSource) {
        self.rationale = rationale
        self.scopes = scopes
        self.source = source
    }

    enum CodingKeys: String, CodingKey {
        case rationale
        case scopes
        case source
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.rationale = try c.decodeIfPresent(String.self, forKey: .rationale)
        self.scopes = try c.decode([Scope].self, forKey: .scopes)
        self.source = try c.decode(ProposalSource.self, forKey: .source)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.rationale, forKey: .rationale)
        try c.encode(self.scopes, forKey: .scopes)
        try c.encode(self.source, forKey: .source)
    }
}

/// Where the proposal came from.
public enum ProposalSource: String, Codable, CaseIterable, Hashable, Sendable {
    case cloud
    /// Cloud has no proposal agent; [`heuristic`] drafted it.
    case heuristic

    /// A value this build does not know reads as `heuristic`.
    public init(from decoder: Decoder) throws {
        self = ProposalSource(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .heuristic
    }
}

public struct ProposeParams: Codable, Equatable, Hashable, Sendable {
    public let description: String
    public let userId: String

    public init(description: String, userId: String) {
        self.description = description
        self.userId = userId
    }

    enum CodingKeys: String, CodingKey {
        case description
        case userId = "user_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.description = try c.decode(String.self, forKey: .description)
        self.userId = try c.decode(String.self, forKey: .userId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.description, forKey: .description)
        try c.encode(self.userId, forKey: .userId)
    }
}

/// `provider_account.add`: the folder the new account signs in to, and the
/// command that uses it (`GROK_HOME=… grok`).
public struct ProviderAccountAdded: Codable, Equatable, Hashable, Sendable {
    public let path: String
    public let run: String

    public init(path: String, run: String) {
        self.path = path
        self.run = run
    }

    enum CodingKeys: String, CodingKey {
        case path
        case run
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.path = try c.decode(String.self, forKey: .path)
        self.run = try c.decode(String.self, forKey: .run)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.path, forKey: .path)
        try c.encode(self.run, forKey: .run)
    }
}

/// `provider_account.add`: the provider (`grok`, `copilot`, `pi`) to add
/// another account for.
public struct ProviderAccountParams: Codable, Equatable, Hashable, Sendable {
    public let provider: String

    public init(provider: String) {
        self.provider = provider
    }

    enum CodingKeys: String, CodingKey {
        case provider
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.provider = try c.decode(String.self, forKey: .provider)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.provider, forKey: .provider)
    }
}

/// What the seat-scoped token provider holds for this person's grant.
public struct Provisioning: Codable, Equatable, Hashable, Sendable {
    public let failed: Bool
    public let grantId: String?

    public init(failed: Bool, grantId: String? = nil) {
        self.failed = failed
        self.grantId = grantId
    }

    enum CodingKeys: String, CodingKey {
        case failed
        case grantId = "grant_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.failed = try c.decode(Bool.self, forKey: .failed)
        self.grantId = try c.decodeIfPresent(String.self, forKey: .grantId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.failed, forKey: .failed)
        try c.encode(self.grantId, forKey: .grantId)
    }
}

public struct PushOutcome: Codable, Equatable, Hashable, Sendable {
    /// Why it did not send, when there is more to say.
    public let detail: String?
    public let outcome: PushOutcomeKind
    public let pushKey: String

    public init(detail: String? = nil, outcome: PushOutcomeKind, pushKey: String) {
        self.detail = detail
        self.outcome = outcome
        self.pushKey = pushKey
    }

    enum CodingKeys: String, CodingKey {
        case detail
        case outcome
        case pushKey = "push_key"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.detail = try c.decodeIfPresent(String.self, forKey: .detail)
        self.outcome = try c.decode(PushOutcomeKind.self, forKey: .outcome)
        self.pushKey = try c.decode(String.self, forKey: .pushKey)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.detail, forKey: .detail)
        try c.encode(self.outcome, forKey: .outcome)
        try c.encode(self.pushKey, forKey: .pushKey)
    }
}

/// What one push did.
public enum PushOutcomeKind: String, Codable, CaseIterable, Hashable, Sendable {
    case sent
    case alreadyPushed = "already_pushed"
    case notOnThisComputer = "not_on_this_computer"
    case accountWorkspaceNotConnected = "account_workspace_not_connected"
    case registerFailed = "register_failed"
    /// The send failed or its outcome is unknown.
    case unconfirmed
    /// The current report has nothing to send for it.
    case notPushable = "not_pushable"
    /// The session is on another Relaycast workspace than the account's.
    case otherWorkspace = "other_workspace"

    /// A value this build does not know reads as `unconfirmed`.
    public init(from decoder: Decoder) throws {
        self = PushOutcomeKind(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unconfirmed
    }
}

public struct PushParams: Codable, Equatable, Hashable, Sendable {
    public let pushKeys: [String]

    public init(pushKeys: [String]) {
        self.pushKeys = pushKeys
    }

    enum CodingKeys: String, CodingKey {
        case pushKeys = "push_keys"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.pushKeys = try c.decode([String].self, forKey: .pushKeys)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.pushKeys, forKey: .pushKeys)
    }
}

public struct PushResult: Codable, Equatable, Hashable, Sendable {
    public let projects: ProjectsState
    public let results: [PushOutcome]

    public init(projects: ProjectsState, results: [PushOutcome]) {
        self.projects = projects
        self.results = results
    }

    enum CodingKeys: String, CodingKey {
        case projects
        case results
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.projects = try c.decode(ProjectsState.self, forKey: .projects)
        self.results = try c.decode([PushOutcome].self, forKey: .results)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.projects, forKey: .projects)
        try c.encode(self.results, forKey: .results)
    }
}

/// A channel's connection state, as the status snapshot reports it.
public enum PushState: Codable, Hashable, Sendable {
    case connecting
    case live
    case waiting(retryInMs: Int)

    enum CodingKeys: String, CodingKey {
        case retryInMs = "retry_in_ms"
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        switch try c.decode(String.self, forKey: .state) {
        case "connecting": self = .connecting
        case "live": self = .live
        case "waiting": self = .waiting(retryInMs: try c.decode(Int.self, forKey: .retryInMs))
        default: self = .connecting
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .connecting: try c.encode("connecting", forKey: .state)
        case .live: try c.encode("live", forKey: .state)
        case .waiting(let retryInMs):
            try c.encode("waiting", forKey: .state)
            try c.encode(retryInMs, forKey: .retryInMs)
        }
    }
}

/// Question escalation's reach for one kind of session.
public struct QuestionCoverage: Codable, Equatable, Hashable, Sendable {
    /// Why, in words the apps may show as they are.
    public let reason: String
    public let state: QuestionCoverageState

    public init(reason: String, state: QuestionCoverageState) {
        self.reason = reason
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case reason
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.reason = try c.decode(String.self, forKey: .reason)
        self.state = try c.decode(QuestionCoverageState.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.reason, forKey: .reason)
        try c.encode(self.state, forKey: .state)
    }
}

/// Whether question escalation reaches one kind of session.
public enum QuestionCoverageState: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    /// Its questions go to the question inbox.
    case covered
    /// Some of its sessions or questions do; `reason` says which.
    case partial
    /// It can ask its person, but Agent Relay cannot take the question
    /// over yet; `reason` says why. Its questions are asked as usual.
    case notCovered
    /// It has no question for its person to take over.
    case notApplicable
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [QuestionCoverageState] = [.covered, .partial, .notCovered, .notApplicable]

    public init(rawValue: String) {
        switch rawValue {
        case "covered": self = .covered
        case "partial": self = .partial
        case "not_covered": self = .notCovered
        case "not_applicable": self = .notApplicable
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .covered: return "covered"
        case .partial: return "partial"
        case .notCovered: return "not_covered"
        case .notApplicable: return "not_applicable"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

/// What happened to one send Skip proposed or pushed.
public enum ReceiptState: String, Codable, CaseIterable, Hashable, Sendable {
    /// Recorded before dispatch; still so after a restart means in doubt.
    case sending
    /// Relaycast accepted the message.
    case sent
    /// The send failed or its outcome is unknown; `detail` says why.
    case unconfirmed

    /// A value this build does not know reads as `unconfirmed`.
    public init(from decoder: Decoder) throws {
        self = ReceiptState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unconfirmed
    }
}

/// `roster.get`'s result, also `messages.send`'s `recipient`.
public struct Recipient: Codable, Equatable, Hashable, Sendable {
    /// The roster's record; `null` when known and no agent has the name or
    /// address.
    public let agent: RosterAgent?
    /// Whether the roster was read in the workspace your messages go to.
    /// When not (no workspace key, another workspace, or not signed in),
    /// `agent` and `message` are `null` and say nothing.
    public let known: Bool
    /// With a message id: what Relaycast holds for that message; `null`
    /// when Relaycast's record cannot tell.
    public let message: MessageState?

    public init(agent: RosterAgent? = nil, known: Bool, message: MessageState? = nil) {
        self.agent = agent
        self.known = known
        self.message = message
    }

    enum CodingKeys: String, CodingKey {
        case agent
        case known
        case message
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agent = try c.decodeIfPresent(RosterAgent.self, forKey: .agent)
        self.known = try c.decode(Bool.self, forKey: .known)
        self.message = try c.decodeIfPresent(MessageState.self, forKey: .message)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agent, forKey: .agent)
        try c.encode(self.known, forKey: .known)
        try c.encode(self.message, forKey: .message)
    }
}

/// One endpoint to look up on the roster: give exactly one of `to` and
/// `address`, as `messages.send` takes them.
public struct RecipientParams: Codable, Equatable, Hashable, Sendable {
    /// An exact `agent@machine` address.
    public let address: String?
    /// A message sent to it, whose state is read too.
    public let messageId: String?
    /// A name (`alice` or `@alice`).
    public let to: String?

    public init(address: String? = nil, messageId: String? = nil, to: String? = nil) {
        self.address = address
        self.messageId = messageId
        self.to = to
    }

    enum CodingKeys: String, CodingKey {
        case address
        case messageId = "message_id"
        case to
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.address = try c.decodeIfPresent(String.self, forKey: .address)
        self.messageId = try c.decodeIfPresent(String.self, forKey: .messageId)
        self.to = try c.decodeIfPresent(String.self, forKey: .to)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.address, forKey: .address)
        try c.encodeIfPresent(self.messageId, forKey: .messageId)
        try c.encodeIfPresent(self.to, forKey: .to)
    }
}

/// Why a native spawn control refused its caller. `kind` stays `refused`;
/// this only says which rule refused it. None of them is retryable.
public enum RefusalReason: String, Codable, CaseIterable, Hashable, Sendable {
    /// No such caller, or its secret does not match; the two read alike so
    /// a name cannot be probed.
    case serviceUnknown = "service_unknown"
    /// The caller is turned off.
    case serviceDisabled = "service_disabled"
    /// The caller's credential expired; rotate it.
    case serviceExpired = "service_expired"
    /// The caller belongs to another workspace than the active one, or the
    /// active one has no workspace id.
    case workspaceMismatch = "workspace_mismatch"
    /// The invocation or agent was not started by this caller.
    case notOwner = "not_owner"
    /// The harness or folder is outside the caller's limits.
    case outsideScope = "outside_scope"
    /// A management call from a spawned or session process tree, or from a
    /// client whose process could not be read.
    case managementPeer = "management_peer"
    /// A reason this build does not know.
    case other

    /// A value this build does not know reads as `other`.
    public init(from decoder: Decoder) throws {
        self = RefusalReason(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .other
    }
}

public struct RegisterParams: Codable, Equatable, Hashable, Sendable {
    public let description: String?
    /// Without one, the session's suggested name.
    public let name: String?
    public let target: Target

    public init(description: String? = nil, name: String? = nil, target: Target) {
        self.description = description
        self.name = name
        self.target = target
    }

    enum CodingKeys: String, CodingKey {
        case description
        case name
        case target
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.description = try c.decodeIfPresent(String.self, forKey: .description)
        self.name = try c.decodeIfPresent(String.self, forKey: .name)
        self.target = try c.decode(Target.self, forKey: .target)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.description, forKey: .description)
        try c.encodeIfPresent(self.name, forKey: .name)
        try c.encode(self.target, forKey: .target)
    }
}

/// An agent on the relay, as `agents.register` reports it.
public struct Registered: Codable, Equatable, Hashable, Sendable {
    public let address: String
    /// The session was registered already; nothing changed.
    public let alreadyRegistered: Bool
    public let name: String

    public init(address: String, alreadyRegistered: Bool, name: String) {
        self.address = address
        self.alreadyRegistered = alreadyRegistered
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case address
        case alreadyRegistered = "already_registered"
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.address = try c.decode(String.self, forKey: .address)
        self.alreadyRegistered = try c.decode(Bool.self, forKey: .alreadyRegistered)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.address, forKey: .address)
        try c.encode(self.alreadyRegistered, forKey: .alreadyRegistered)
        try c.encode(self.name, forKey: .name)
    }
}

public struct ReleaseParams: Codable, Equatable, Hashable, Sendable {
    /// The generation `fleet.list` reported; another is `conflict`.
    public let generation: String
    public let name: String
    public let nodeId: String

    public init(generation: String, name: String, nodeId: String) {
        self.generation = generation
        self.name = name
        self.nodeId = nodeId
    }

    enum CodingKeys: String, CodingKey {
        case generation
        case name
        case nodeId = "node_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.generation = try c.decode(String.self, forKey: .generation)
        self.name = try c.decode(String.self, forKey: .name)
        self.nodeId = try c.decode(String.self, forKey: .nodeId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.generation, forKey: .generation)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.nodeId, forKey: .nodeId)
    }
}

public struct RenameParams: Codable, Equatable, Hashable, Sendable {
    public let name: String
    public let newName: String

    public init(name: String, newName: String) {
        self.name = name
        self.newName = newName
    }

    enum CodingKeys: String, CodingKey {
        case name
        case newName = "new_name"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.name = try c.decode(String.self, forKey: .name)
        self.newName = try c.decode(String.self, forKey: .newName)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.newName, forKey: .newName)
    }
}

public struct Renamed: Codable, Equatable, Hashable, Sendable {
    public let address: String
    /// The name asked for: the alias, or the agent's own name when the
    /// alias was removed.
    public let name: String
    /// The alias this rename replaced, if it had one. It keeps forwarding
    /// what is sent to it for 24 hours, then is released.
    public let released: String?

    public init(address: String, name: String, released: String? = nil) {
        self.address = address
        self.name = name
        self.released = released
    }

    enum CodingKeys: String, CodingKey {
        case address
        case name
        case released
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.address = try c.decode(String.self, forKey: .address)
        self.name = try c.decode(String.self, forKey: .name)
        self.released = try c.decodeIfPresent(String.self, forKey: .released)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.address, forKey: .address)
        try c.encode(self.name, forKey: .name)
        try c.encodeIfPresent(self.released, forKey: .released)
    }
}

/// Why the probe could not renew the upload sign-in.
public enum RenewalFailureCode: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    /// No Agent Relay sign-in with time left.
    case noCloudSession
    /// Cloud refused the person or workspace, or issued no usable session.
    case cloudRefused
    /// Cloud did not answer, was rate limiting or was failing.
    case cloudUnreachable
    /// Cloud issued a session for another destination.
    case wrongDestination
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [RenewalFailureCode] = [.noCloudSession, .cloudRefused, .cloudUnreachable, .wrongDestination]

    public init(rawValue: String) {
        switch rawValue {
        case "no_cloud_session": self = .noCloudSession
        case "cloud_refused": self = .cloudRefused
        case "cloud_unreachable": self = .cloudUnreachable
        case "wrong_destination": self = .wrongDestination
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .noCloudSession: return "no_cloud_session"
        case .cloudRefused: return "cloud_refused"
        case .cloudUnreachable: return "cloud_unreachable"
        case .wrongDestination: return "wrong_destination"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

public struct ReplicasBinding: Codable, Equatable, Hashable, Sendable {
    public let agent: String?
    public let state: String

    public init(agent: String? = nil, state: String) {
        self.agent = agent
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case agent
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agent = try c.decodeIfPresent(String.self, forKey: .agent)
        self.state = try c.decode(String.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agent, forKey: .agent)
        try c.encode(self.state, forKey: .state)
    }
}

public struct ReplicasEnvironment: Codable, Equatable, Hashable, Sendable {
    public let id: String
    public let name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case id
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.name, forKey: .name)
    }
}

public struct ReplicasEnvironments: Codable, Equatable, Hashable, Sendable {
    public let environments: [ReplicasEnvironment]

    public init(environments: [ReplicasEnvironment]) {
        self.environments = environments
    }

    enum CodingKeys: String, CodingKey {
        case environments
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.environments = try c.decode([ReplicasEnvironment].self, forKey: .environments)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.environments, forKey: .environments)
    }
}

public struct ReplicasReleased: Codable, Equatable, Hashable, Sendable {
    public let released: Bool
    public let replicaId: String?
    public let spawnId: String

    public init(released: Bool, replicaId: String? = nil, spawnId: String) {
        self.released = released
        self.replicaId = replicaId
        self.spawnId = spawnId
    }

    enum CodingKeys: String, CodingKey {
        case released
        case replicaId = "replica_id"
        case spawnId = "spawn_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.released = try c.decode(Bool.self, forKey: .released)
        self.replicaId = try c.decodeIfPresent(String.self, forKey: .replicaId)
        self.spawnId = try c.decode(String.self, forKey: .spawnId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.released, forKey: .released)
        try c.encode(self.replicaId, forKey: .replicaId)
        try c.encode(self.spawnId, forKey: .spawnId)
    }
}

public struct ReplicasSpawn: Codable, Equatable, Hashable, Sendable {
    public let binding: ReplicasBinding
    public let chatId: String?
    public let error: String?
    public let outcomeUnknown: Bool?
    public let recovery: String?
    public let replicaId: String?
    public let spawnId: String
    public let status: String

    public init(binding: ReplicasBinding, chatId: String? = nil, error: String? = nil, outcomeUnknown: Bool? = nil, recovery: String? = nil, replicaId: String? = nil, spawnId: String, status: String) {
        self.binding = binding
        self.chatId = chatId
        self.error = error
        self.outcomeUnknown = outcomeUnknown
        self.recovery = recovery
        self.replicaId = replicaId
        self.spawnId = spawnId
        self.status = status
    }

    enum CodingKeys: String, CodingKey {
        case binding
        case chatId = "chat_id"
        case error
        case outcomeUnknown = "outcome_unknown"
        case recovery
        case replicaId = "replica_id"
        case spawnId = "spawn_id"
        case status
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.binding = try c.decode(ReplicasBinding.self, forKey: .binding)
        self.chatId = try c.decodeIfPresent(String.self, forKey: .chatId)
        self.error = try c.decodeIfPresent(String.self, forKey: .error)
        self.outcomeUnknown = try c.decodeIfPresent(Bool.self, forKey: .outcomeUnknown)
        self.recovery = try c.decodeIfPresent(String.self, forKey: .recovery)
        self.replicaId = try c.decodeIfPresent(String.self, forKey: .replicaId)
        self.spawnId = try c.decode(String.self, forKey: .spawnId)
        self.status = try c.decode(String.self, forKey: .status)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.binding, forKey: .binding)
        try c.encode(self.chatId, forKey: .chatId)
        try c.encode(self.error, forKey: .error)
        try c.encode(self.outcomeUnknown, forKey: .outcomeUnknown)
        try c.encode(self.recovery, forKey: .recovery)
        try c.encode(self.replicaId, forKey: .replicaId)
        try c.encode(self.spawnId, forKey: .spawnId)
        try c.encode(self.status, forKey: .status)
    }
}

public struct ReplicasSpawnGetParams: Codable, Equatable, Hashable, Sendable {
    public let spawnId: String

    public init(spawnId: String) {
        self.spawnId = spawnId
    }

    enum CodingKeys: String, CodingKey {
        case spawnId = "spawn_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.spawnId = try c.decode(String.self, forKey: .spawnId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.spawnId, forKey: .spawnId)
    }
}

public struct ReplicasSpawnParams: Codable, Equatable, Hashable, Sendable {
    public let clientRequestId: String
    public let codingAgent: String?
    public let environmentId: String
    public let model: String?
    public let name: String
    public let reportTo: String?
    public let task: String

    public init(clientRequestId: String, codingAgent: String? = nil, environmentId: String, model: String? = nil, name: String, reportTo: String? = nil, task: String) {
        self.clientRequestId = clientRequestId
        self.codingAgent = codingAgent
        self.environmentId = environmentId
        self.model = model
        self.name = name
        self.reportTo = reportTo
        self.task = task
    }

    enum CodingKeys: String, CodingKey {
        case clientRequestId = "client_request_id"
        case codingAgent = "coding_agent"
        case environmentId = "environment_id"
        case model
        case name
        case reportTo = "report_to"
        case task
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.clientRequestId = try c.decode(String.self, forKey: .clientRequestId)
        self.codingAgent = try c.decodeIfPresent(String.self, forKey: .codingAgent)
        self.environmentId = try c.decode(String.self, forKey: .environmentId)
        self.model = try c.decodeIfPresent(String.self, forKey: .model)
        self.name = try c.decode(String.self, forKey: .name)
        self.reportTo = try c.decodeIfPresent(String.self, forKey: .reportTo)
        self.task = try c.decode(String.self, forKey: .task)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.clientRequestId, forKey: .clientRequestId)
        try c.encodeIfPresent(self.codingAgent, forKey: .codingAgent)
        try c.encode(self.environmentId, forKey: .environmentId)
        try c.encodeIfPresent(self.model, forKey: .model)
        try c.encode(self.name, forKey: .name)
        try c.encodeIfPresent(self.reportTo, forKey: .reportTo)
        try c.encode(self.task, forKey: .task)
    }
}

public struct ReplySettingParams: Codable, Equatable, Hashable, Sendable {
    /// `true` always answers, `false` never, `null` only when the session
    /// cannot answer itself; for Pi and Oh My Pi sessions `null` never.
    /// Required.
    public let enabled: Bool?
    public let name: String

    public init(enabled: Bool? = nil, name: String) {
        self.enabled = enabled
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case enabled
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.enabled, forKey: .enabled)
        try c.encode(self.name, forKey: .name)
    }
}

public struct RequestEntry: Codable, Equatable, Hashable, Sendable {
    /// Made with a Relay Connect room's credential: that room's workspace,
    /// not the team's, so its limits are not the team's to upgrade.
    public let connect: Bool?
    public let durationMs: Int?
    public let endpoint: String
    public let failed: Bool
    public let id: String
    public let method: String
    public let request: String
    public let response: String
    public let service: String
    public let startedAtMs: Int
    public let status: Int?

    public init(connect: Bool? = nil, durationMs: Int? = nil, endpoint: String, failed: Bool, id: String, method: String, request: String, response: String, service: String, startedAtMs: Int, status: Int? = nil) {
        self.connect = connect
        self.durationMs = durationMs
        self.endpoint = endpoint
        self.failed = failed
        self.id = id
        self.method = method
        self.request = request
        self.response = response
        self.service = service
        self.startedAtMs = startedAtMs
        self.status = status
    }

    enum CodingKeys: String, CodingKey {
        case connect
        case durationMs = "duration_ms"
        case endpoint
        case failed
        case id
        case method
        case request
        case response
        case service
        case startedAtMs = "started_at_ms"
        case status
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.connect = try c.decodeIfPresent(Bool.self, forKey: .connect)
        self.durationMs = try c.decodeIfPresent(Int.self, forKey: .durationMs)
        self.endpoint = try c.decode(String.self, forKey: .endpoint)
        self.failed = try c.decode(Bool.self, forKey: .failed)
        self.id = try c.decode(String.self, forKey: .id)
        self.method = try c.decode(String.self, forKey: .method)
        self.request = try c.decode(String.self, forKey: .request)
        self.response = try c.decode(String.self, forKey: .response)
        self.service = try c.decode(String.self, forKey: .service)
        self.startedAtMs = try c.decode(Int.self, forKey: .startedAtMs)
        self.status = try c.decodeIfPresent(Int.self, forKey: .status)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.connect, forKey: .connect)
        try c.encode(self.durationMs, forKey: .durationMs)
        try c.encode(self.endpoint, forKey: .endpoint)
        try c.encode(self.failed, forKey: .failed)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.method, forKey: .method)
        try c.encode(self.request, forKey: .request)
        try c.encode(self.response, forKey: .response)
        try c.encode(self.service, forKey: .service)
        try c.encode(self.startedAtMs, forKey: .startedAtMs)
        try c.encode(self.status, forKey: .status)
    }
}

public struct RequestLog: Codable, Equatable, Hashable, Sendable {
    public let entries: [RequestEntry]

    public init(entries: [RequestEntry]) {
        self.entries = entries
    }

    enum CodingKeys: String, CodingKey {
        case entries
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.entries = try c.decode([RequestEntry].self, forKey: .entries)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.entries, forKey: .entries)
    }
}

/// Exact typed consent is validated by the core, helper, and Cloud service.
public struct ResetSessionsParams: Codable, Equatable, Hashable, Sendable {
    public let confirmation: String

    public init(confirmation: String) {
        self.confirmation = confirmation
    }

    enum CodingKeys: String, CodingKey {
        case confirmation
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.confirmation = try c.decode(String.self, forKey: .confirmation)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.confirmation, forKey: .confirmation)
    }
}

public struct RevokeParams: Codable, Equatable, Hashable, Sendable {
    public let grantId: String

    public init(grantId: String) {
        self.grantId = grantId
    }

    enum CodingKeys: String, CodingKey {
        case grantId = "grant_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.grantId = try c.decode(String.self, forKey: .grantId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.grantId, forKey: .grantId)
    }
}

public struct RevokedWebhook: Codable, Equatable, Hashable, Sendable {
    public let alreadyDeleted: Bool

    public init(alreadyDeleted: Bool) {
        self.alreadyDeleted = alreadyDeleted
    }

    enum CodingKeys: String, CodingKey {
        case alreadyDeleted = "already_deleted"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.alreadyDeleted = try c.decode(Bool.self, forKey: .alreadyDeleted)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.alreadyDeleted, forKey: .alreadyDeleted)
    }
}

/// This person's standing in the workspace (`access/me`).
public enum Role: String, Codable, CaseIterable, Hashable, Sendable {
    case owner
    case member
    case contractor

    /// A value this build does not know reads as `contractor`.
    public init(from decoder: Decoder) throws {
        self = Role(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .contractor
    }
}

/// `roster.list`'s result: active first, then most recently seen.
public struct Roster: Codable, Equatable, Hashable, Sendable {
    public let agents: [RosterAgent]
    public let fetchedAtMs: Int64
    /// Relaycast statuses that could not be read; their agents are missing
    /// from `agents`.
    public let unreadStatuses: [String]

    public init(agents: [RosterAgent], fetchedAtMs: Int64, unreadStatuses: [String]) {
        self.agents = agents
        self.fetchedAtMs = fetchedAtMs
        self.unreadStatuses = unreadStatuses
    }

    enum CodingKeys: String, CodingKey {
        case agents
        case fetchedAtMs = "fetched_at_ms"
        case unreadStatuses = "unread_statuses"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agents = try c.decode([RosterAgent].self, forKey: .agents)
        self.fetchedAtMs = try c.decode(Int64.self, forKey: .fetchedAtMs)
        self.unreadStatuses = try c.decode([String].self, forKey: .unreadStatuses)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agents, forKey: .agents)
        try c.encode(self.fetchedAtMs, forKey: .fetchedAtMs)
        try c.encode(self.unreadStatuses, forKey: .unreadStatuses)
    }
}

/// One roster entry, reduced to what the UI and sessions may see.
public struct RosterAgent: Codable, Equatable, Hashable, Sendable {
    /// What it is doing, as the desktop it runs on derived it from the
    /// session's own records (`relay::activity`): only while it is live,
    /// and only for a session shared with the workspace.
    public let activity: AgentActivity?
    public let address: String?
    /// Its objective, else native title, role and project, or persona.
    public let description: String
    /// The desktop it runs on, as that desktop named itself.
    public let host: String?
    /// Owned by the signed-in person.
    public let isSelf: Bool
    /// `agent`, `human` or `service`.
    public let kind: String
    public let lastSeenMs: Int64?
    /// Whether it is running now: a hint for whether a reply can come.
    public let liveness: Liveness
    public let name: String
    /// Its owner's identity hash, for grouping under people.
    public let ownerHash: String?
    /// The harness behind it (`codex`, `claude`, `grok`, `opencode`,
    /// `cursor-cloud`, `capy`), from the registrar's `session_kind`, else the
    /// name's prefix; absent when neither says.
    public let provider: String?
    /// The uploaded session whose saved Cloud overview describes this agent.
    public let sessionId: String?
    /// `active` or `idle`: Relaycast's status, any other than `active`
    /// reading `idle`.
    public let status: String
    public let `where`: RosterWhere

    public init(activity: AgentActivity? = nil, address: String? = nil, description: String, host: String? = nil, isSelf: Bool, kind: String, lastSeenMs: Int64? = nil, liveness: Liveness, name: String, ownerHash: String? = nil, provider: String? = nil, sessionId: String? = nil, status: String, `where`: RosterWhere) {
        self.activity = activity
        self.address = address
        self.description = description
        self.host = host
        self.isSelf = isSelf
        self.kind = kind
        self.lastSeenMs = lastSeenMs
        self.liveness = liveness
        self.name = name
        self.ownerHash = ownerHash
        self.provider = provider
        self.sessionId = sessionId
        self.status = status
        self.where = `where`
    }

    enum CodingKeys: String, CodingKey {
        case activity
        case address
        case description
        case host
        case isSelf = "is_self"
        case kind
        case lastSeenMs = "last_seen_ms"
        case liveness
        case name
        case ownerHash = "owner_hash"
        case provider
        case sessionId = "session_id"
        case status
        case `where`
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.activity = try c.decodeIfPresent(AgentActivity.self, forKey: .activity)
        self.address = try c.decodeIfPresent(String.self, forKey: .address)
        self.description = try c.decode(String.self, forKey: .description)
        self.host = try c.decodeIfPresent(String.self, forKey: .host)
        self.isSelf = try c.decode(Bool.self, forKey: .isSelf)
        self.kind = try c.decode(String.self, forKey: .kind)
        self.lastSeenMs = try c.decodeIfPresent(Int64.self, forKey: .lastSeenMs)
        self.liveness = try c.decode(Liveness.self, forKey: .liveness)
        self.name = try c.decode(String.self, forKey: .name)
        self.ownerHash = try c.decodeIfPresent(String.self, forKey: .ownerHash)
        self.provider = try c.decodeIfPresent(String.self, forKey: .provider)
        self.sessionId = try c.decodeIfPresent(String.self, forKey: .sessionId)
        self.status = try c.decode(String.self, forKey: .status)
        self.where = try c.decode(RosterWhere.self, forKey: .where)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.activity, forKey: .activity)
        try c.encode(self.address, forKey: .address)
        try c.encode(self.description, forKey: .description)
        try c.encode(self.host, forKey: .host)
        try c.encode(self.isSelf, forKey: .isSelf)
        try c.encode(self.kind, forKey: .kind)
        try c.encode(self.lastSeenMs, forKey: .lastSeenMs)
        try c.encode(self.liveness, forKey: .liveness)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.ownerHash, forKey: .ownerHash)
        try c.encodeIfPresent(self.provider, forKey: .provider)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.status, forKey: .status)
        try c.encode(self.where, forKey: .where)
    }
}

public struct RosterParams: Codable, Equatable, Hashable, Sendable {
    /// Idle agents too: `all` can be thousands of rows.
    public let includeIdle: Bool
    /// Matches name, address or description.
    public let q: String?
    public let `where`: RosterWhere?

    public init(includeIdle: Bool = false, q: String? = nil, `where`: RosterWhere? = nil) {
        self.includeIdle = includeIdle
        self.q = q
        self.where = `where`
    }

    enum CodingKeys: String, CodingKey {
        case includeIdle = "include_idle"
        case q
        case `where`
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.includeIdle = try c.decodeIfPresent(Bool.self, forKey: .includeIdle) ?? false
        self.q = try c.decodeIfPresent(String.self, forKey: .q)
        self.where = try c.decodeIfPresent(RosterWhere.self, forKey: .where)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.includeIdle, forKey: .includeIdle)
        try c.encodeIfPresent(self.q, forKey: .q)
        try c.encodeIfPresent(self.where, forKey: .where)
    }
}

/// Where a roster agent runs.
public enum RosterWhere: String, Codable, CaseIterable, Hashable, Sendable {
    case cloud
    /// Registered from this computer.
    case thisComputer = "this_computer"
    /// Another desktop.
    case otherDesktop = "other_desktop"

    /// A value this build does not know reads as `other_desktop`.
    public init(from decoder: Decoder) throws {
        self = RosterWhere(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .otherDesktop
    }
}

/// A JSON-RPC error object. `data.kind` is the stable, machine-readable code
/// clients branch on; `message` is safe to show a person.
public struct RpcError: Codable, Equatable, Hashable, Sendable {
    public let code: Int64
    public let data: ErrorData
    public let message: String

    public init(code: Int64, data: ErrorData, message: String) {
        self.code = code
        self.data = data
        self.message = message
    }

    enum CodingKeys: String, CodingKey {
        case code
        case data
        case message
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.code = try c.decode(Int64.self, forKey: .code)
        self.data = try c.decode(ErrorData.self, forKey: .data)
        self.message = try c.decode(String.self, forKey: .message)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.code, forKey: .code)
        try c.encode(self.data, forKey: .data)
        try c.encode(self.message, forKey: .message)
    }
}

/// One service's access in a grant.
public struct Scope: Codable, Equatable, Hashable, Sendable {
    public let access: Access
    public let service: String

    public init(access: Access, service: String) {
        self.access = access
        self.service = service
    }

    enum CodingKeys: String, CodingKey {
        case access
        case service
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.access = try c.decode(Access.self, forKey: .access)
        self.service = try c.decode(String.self, forKey: .service)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.access, forKey: .access)
        try c.encode(self.service, forKey: .service)
    }
}

public struct SendParams: Codable, Equatable, Hashable, Sendable {
    /// An exact `agent@machine` address.
    public let address: String?
    /// Send only as this account; see `MessagingOwner`.
    public let expect: MessagingOwner?
    /// Answers beneath this message instead.
    public let replyTo: String?
    public let text: String
    /// A name or address; give exactly one of `to` and `address`.
    public let to: String?

    public init(address: String? = nil, expect: MessagingOwner? = nil, replyTo: String? = nil, text: String, to: String? = nil) {
        self.address = address
        self.expect = expect
        self.replyTo = replyTo
        self.text = text
        self.to = to
    }

    enum CodingKeys: String, CodingKey {
        case address
        case expect
        case replyTo = "reply_to"
        case text
        case to
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.address = try c.decodeIfPresent(String.self, forKey: .address)
        self.expect = try c.decodeIfPresent(MessagingOwner.self, forKey: .expect)
        self.replyTo = try c.decodeIfPresent(String.self, forKey: .replyTo)
        self.text = try c.decode(String.self, forKey: .text)
        self.to = try c.decodeIfPresent(String.self, forKey: .to)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.address, forKey: .address)
        try c.encodeIfPresent(self.expect, forKey: .expect)
        try c.encodeIfPresent(self.replyTo, forKey: .replyTo)
        try c.encode(self.text, forKey: .text)
        try c.encodeIfPresent(self.to, forKey: .to)
    }
}

/// A send's receipt, as saved and as the bridge reports it. A receipt
/// exists for every send ever started, so none is sent twice.
public struct SendReceipt: Codable, Equatable, Hashable, Sendable {
    /// The agent it went to.
    public let agent: String?
    public let atMs: Int64?
    public let detail: String?
    public let state: ReceiptState

    public init(agent: String? = nil, atMs: Int64? = nil, detail: String? = nil, state: ReceiptState) {
        self.agent = agent
        self.atMs = atMs
        self.detail = detail
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case agent
        case atMs = "at_ms"
        case detail
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agent = try c.decodeIfPresent(String.self, forKey: .agent)
        self.atMs = try c.decodeIfPresent(Int64.self, forKey: .atMs)
        self.detail = try c.decodeIfPresent(String.self, forKey: .detail)
        self.state = try c.decode(ReceiptState.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agent, forKey: .agent)
        try c.encode(self.atMs, forKey: .atMs)
        try c.encode(self.detail, forKey: .detail)
        try c.encode(self.state, forKey: .state)
    }
}

/// How a service's credential may be resolved.
public enum Sensitivity: String, Codable, CaseIterable, Hashable, Sendable {
    /// The local proxy may resolve it with seat-scoped material.
    case standard
    /// Always proxied through Cloud; the raw key never reaches a desktop.
    case high

    /// A value this build does not know reads as `high`.
    public init(from decoder: Decoder) throws {
        self = Sensitivity(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .high
    }
}

public struct SentMessage: Codable, Equatable, Hashable, Sendable {
    public let conversationId: String?
    public let messageId: String?
    /// The recipient and what Relaycast holds for this message, read just
    /// after the send.
    public let recipient: Recipient
    /// The name the endpoint resolved to.
    public let to: String?

    public init(conversationId: String? = nil, messageId: String? = nil, recipient: Recipient, to: String? = nil) {
        self.conversationId = conversationId
        self.messageId = messageId
        self.recipient = recipient
        self.to = to
    }

    enum CodingKeys: String, CodingKey {
        case conversationId = "conversation_id"
        case messageId = "message_id"
        case recipient
        case to
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.conversationId = try c.decodeIfPresent(String.self, forKey: .conversationId)
        self.messageId = try c.decodeIfPresent(String.self, forKey: .messageId)
        self.recipient = try c.decode(Recipient.self, forKey: .recipient)
        self.to = try c.decodeIfPresent(String.self, forKey: .to)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.conversationId, forKey: .conversationId)
        try c.encode(self.messageId, forKey: .messageId)
        try c.encode(self.recipient, forKey: .recipient)
        try c.encode(self.to, forKey: .to)
    }
}

/// A service whose credential lives in the workspace's Cloud store.
public struct Service: Codable, Equatable, Hashable, Sendable {
    public let id: String
    /// Words an owner might use for it ("billing" for Stripe).
    public let keywords: [String]
    public let name: String
    public let sensitivity: Sensitivity

    public init(id: String, keywords: [String], name: String, sensitivity: Sensitivity) {
        self.id = id
        self.keywords = keywords
        self.name = name
        self.sensitivity = sensitivity
    }

    enum CodingKeys: String, CodingKey {
        case id
        case keywords
        case name
        case sensitivity
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.keywords = try c.decode([String].self, forKey: .keywords)
        self.name = try c.decode(String.self, forKey: .name)
        self.sensitivity = try c.decode(Sensitivity.self, forKey: .sensitivity)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.keywords, forKey: .keywords)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.sensitivity, forKey: .sensitivity)
    }
}

/// One group the session is shared with. Its number on the server (`gid`)
/// is never kept: it is neither shown nor sent back.
public struct SessionAccessGroup: Codable, Equatable, Hashable, Sendable {
    /// Human-readable directory name; older servers may omit it.
    public let displayName: String?
    public let groupId: String
    /// `r`, `w` or `rw`, as the server sent it.
    public let perm: String
    /// `active` or `tombstoned`, as the server sent it. A tombstoned group is
    /// still on the session's access list, so it is shown like any other.
    public let state: String

    public init(displayName: String? = nil, groupId: String, perm: String, state: String) {
        self.displayName = displayName
        self.groupId = groupId
        self.perm = perm
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case displayName = "display_name"
        case groupId = "group_id"
        case perm
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.displayName = try c.decodeIfPresent(String.self, forKey: .displayName)
        self.groupId = try c.decode(String.self, forKey: .groupId)
        self.perm = try c.decode(String.self, forKey: .perm)
        self.state = try c.decode(String.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.displayName, forKey: .displayName)
        try c.encode(self.groupId, forKey: .groupId)
        try c.encode(self.perm, forKey: .perm)
        try c.encode(self.state, forKey: .state)
    }
}

/// `sessions.access_groups.add`'s parameters.
public struct SessionAccessGroupAddParams: Codable, Equatable, Hashable, Sendable {
    /// The directory group's UUID, never its display name.
    public let groupId: String
    public let sessionId: String

    public init(groupId: String, sessionId: String) {
        self.groupId = groupId
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case groupId = "group_id"
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.groupId = try c.decode(String.self, forKey: .groupId)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.groupId, forKey: .groupId)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

/// `sessions.access_groups.remove`'s parameters.
public struct SessionAccessGroupRemoveParams: Codable, Equatable, Hashable, Sendable {
    /// The group's id (a UUID) as a listed row named it.
    public let groupId: String
    public let sessionId: String

    public init(groupId: String, sessionId: String) {
        self.groupId = groupId
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case groupId = "group_id"
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.groupId = try c.decode(String.self, forKey: .groupId)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.groupId, forKey: .groupId)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

/// Current session groups, or available directory groups for the picker.
/// `sessions.access_groups.directory` uses the same session-scoped params
/// to resolve the upload workspace; it reads that workspace's directory.
public struct SessionAccessGroupsAnswer: Codable, Equatable, Hashable, Sendable {
    /// The session's groups when the outcome is `ok`; else empty.
    public let groups: [SessionAccessGroup]
    /// A short line to show beside the groups: why a remove failed, that it
    /// was read again instead, or that the groups are being updated.
    public let message: String?
    public let outcome: SessionAccessGroupsOutcome

    public init(groups: [SessionAccessGroup], message: String? = nil, outcome: SessionAccessGroupsOutcome) {
        self.groups = groups
        self.message = message
        self.outcome = outcome
    }

    enum CodingKeys: String, CodingKey {
        case groups
        case message
        case outcome
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.groups = try c.decode([SessionAccessGroup].self, forKey: .groups)
        self.message = try c.decodeIfPresent(String.self, forKey: .message)
        self.outcome = try c.decode(SessionAccessGroupsOutcome.self, forKey: .outcome)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.groups, forKey: .groups)
        try c.encode(self.message, forKey: .message)
        try c.encode(self.outcome, forKey: .outcome)
    }
}

/// Whether `groups` are the session's groups as the server has them now.
public enum SessionAccessGroupsOutcome: String, Codable, CaseIterable, Hashable, Sendable {
    /// `groups` are current: show one chip per group.
    case ok
    /// Not found, not served, not configured, not allowed for this person
    /// (which does not mean the session is unshared), or not reachable: show
    /// no chips, and say nothing.
    case unavailable
    /// A remove did not happen or could not be confirmed and the groups could
    /// not be read again, or the groups are being updated (a list or remove
    /// still `directory_stale` after one retry), or the picker's directory
    /// could not be read for an outage: keep the chips shown and show
    /// `message`.
    case failed

    /// A value this build does not know reads as `unavailable`.
    public init(from decoder: Decoder) throws {
        self = SessionAccessGroupsOutcome(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unavailable
    }
}

/// `sessions.access_groups.list`'s parameters.
public struct SessionAccessGroupsParams: Codable, Equatable, Hashable, Sendable {
    /// The uploaded session, as the roster names it. It is read in the
    /// workspace its upload was sent to (the attached history install's);
    /// while that is unknown, no groups are read.
    public let sessionId: String

    public init(sessionId: String) {
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

/// Who may read a session, ready to draw. The directory groups on it are the
/// group chips' (`sessions.access_groups.*`); `summary` names them too.
public struct SessionAudience: Codable, Equatable, Hashable, Sendable {
    /// False while a former member holds more than a read: the people list
    /// can't be sent back without losing it.
    public let canEditPeople: Bool
    public let canMakePrivate: Bool
    public let canShareWorkspace: Bool
    /// The short label the session's row and header show: "Private",
    /// "Shared with Design", "Shared with Design +2" or "Shared by workspace
    /// policy".
    public let label: String
    /// The people who may read it, in the card's order.
    public let people: [AudiencePerson]
    /// Readers the workspace's policy lets in beyond the named groups and
    /// people (a mode bit, or a group the directory does not name).
    public let policyReaders: Bool
    /// No group, person or policy reader may read it.
    public let `private`: Bool
    /// One sentence: "Private: …" or "Shared with Design and Finn.".
    public let summary: String
    /// Whether the workspace's team sync is on; `None` when unknown.
    public let teamSync: Bool?
    /// The access card's version the view was read at.
    public let version: Int

    public init(canEditPeople: Bool, canMakePrivate: Bool, canShareWorkspace: Bool, label: String, people: [AudiencePerson], policyReaders: Bool, `private`: Bool, summary: String, teamSync: Bool? = nil, version: Int) {
        self.canEditPeople = canEditPeople
        self.canMakePrivate = canMakePrivate
        self.canShareWorkspace = canShareWorkspace
        self.label = label
        self.people = people
        self.policyReaders = policyReaders
        self.private = `private`
        self.summary = summary
        self.teamSync = teamSync
        self.version = version
    }

    enum CodingKeys: String, CodingKey {
        case canEditPeople = "can_edit_people"
        case canMakePrivate = "can_make_private"
        case canShareWorkspace = "can_share_workspace"
        case label
        case people
        case policyReaders = "policy_readers"
        case `private`
        case summary
        case teamSync = "team_sync"
        case version
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.canEditPeople = try c.decode(Bool.self, forKey: .canEditPeople)
        self.canMakePrivate = try c.decode(Bool.self, forKey: .canMakePrivate)
        self.canShareWorkspace = try c.decode(Bool.self, forKey: .canShareWorkspace)
        self.label = try c.decode(String.self, forKey: .label)
        self.people = try c.decode([AudiencePerson].self, forKey: .people)
        self.policyReaders = try c.decode(Bool.self, forKey: .policyReaders)
        self.private = try c.decode(Bool.self, forKey: .private)
        self.summary = try c.decode(String.self, forKey: .summary)
        self.teamSync = try c.decodeIfPresent(Bool.self, forKey: .teamSync)
        self.version = try c.decode(Int.self, forKey: .version)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.canEditPeople, forKey: .canEditPeople)
        try c.encode(self.canMakePrivate, forKey: .canMakePrivate)
        try c.encode(self.canShareWorkspace, forKey: .canShareWorkspace)
        try c.encode(self.label, forKey: .label)
        try c.encode(self.people, forKey: .people)
        try c.encode(self.policyReaders, forKey: .policyReaders)
        try c.encode(self.private, forKey: .private)
        try c.encode(self.summary, forKey: .summary)
        try c.encodeIfPresent(self.teamSync, forKey: .teamSync)
        try c.encode(self.version, forKey: .version)
    }
}

/// One change the session's owner makes to who may read it. Each is planned
/// against a fresh read of the session's access.
public enum SessionAudienceAction: String, Codable, CaseIterable, Hashable, Sendable {
    /// Only the owner and the owner's own agents read it: every group and
    /// person is removed.
    case makePrivate = "make_private"
    /// Every internal member of the workspace reads it; offered only with
    /// the workspace's team sync on.
    case shareWorkspace = "share_workspace"
    /// One current member, by `email`, reads it.
    case addPerson = "add_person"
    /// One person (`user_id`, as `people` named them) no longer reads it.
    case removePerson = "remove_person"
}

/// `sessions.audience` and `sessions.audience.change`'s answer. `audience`
/// is the session's access after the call; a failed change still carries
/// it when it could be read again.
public struct SessionAudienceAnswer: Codable, Equatable, Hashable, Sendable {
    public let audience: SessionAudience?
    /// A stable code when `ok` is false: `not_owner`, `changed`,
    /// `unknown_member`, `not_configured`, `not_found`, `unavailable`,
    /// `outcome_unknown`, `refused`, `sign_in_required` or
    /// `invalid_request`.
    public let code: String?
    /// The sentence to show for `code`.
    public let message: String?
    public let ok: Bool

    public init(audience: SessionAudience? = nil, code: String? = nil, message: String? = nil, ok: Bool) {
        self.audience = audience
        self.code = code
        self.message = message
        self.ok = ok
    }

    enum CodingKeys: String, CodingKey {
        case audience
        case code
        case message
        case ok
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.audience = try c.decodeIfPresent(SessionAudience.self, forKey: .audience)
        self.code = try c.decodeIfPresent(String.self, forKey: .code)
        self.message = try c.decodeIfPresent(String.self, forKey: .message)
        self.ok = try c.decode(Bool.self, forKey: .ok)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.audience, forKey: .audience)
        try c.encodeIfPresent(self.code, forKey: .code)
        try c.encodeIfPresent(self.message, forKey: .message)
        try c.encode(self.ok, forKey: .ok)
    }
}

/// `sessions.audience.change`'s parameters.
public struct SessionAudienceChange: Codable, Equatable, Hashable, Sendable {
    public let action: SessionAudienceAction
    /// `add_person`'s email.
    public let email: String?
    public let sessionId: String
    /// `remove_person`'s person.
    public let userId: String?

    public init(action: SessionAudienceAction, email: String? = nil, sessionId: String, userId: String? = nil) {
        self.action = action
        self.email = email
        self.sessionId = sessionId
        self.userId = userId
    }

    enum CodingKeys: String, CodingKey {
        case action
        case email
        case sessionId = "session_id"
        case userId = "user_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.action = try c.decode(SessionAudienceAction.self, forKey: .action)
        self.email = try c.decodeIfPresent(String.self, forKey: .email)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
        self.userId = try c.decodeIfPresent(String.self, forKey: .userId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.action, forKey: .action)
        try c.encodeIfPresent(self.email, forKey: .email)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encodeIfPresent(self.userId, forKey: .userId)
    }
}

public struct SessionAudienceLabel: Codable, Equatable, Hashable, Sendable {
    /// `SessionAudience.label`; `None` when the person may not see who
    /// reads it (not theirs) or Cloud has no access list for it.
    public let label: String?
    public let sessionId: String

    public init(label: String? = nil, sessionId: String) {
        self.label = label
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case label
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.label = try c.decodeIfPresent(String.self, forKey: .label)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.label, forKey: .label)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

/// One label per session whose access was read. A session that could not
/// be read for an outage is left out, so asking again later may label it.
public struct SessionAudienceLabels: Codable, Equatable, Hashable, Sendable {
    public let labels: [SessionAudienceLabel]

    public init(labels: [SessionAudienceLabel]) {
        self.labels = labels
    }

    enum CodingKeys: String, CodingKey {
        case labels
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.labels = try c.decode([SessionAudienceLabel].self, forKey: .labels)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.labels, forKey: .labels)
    }
}

/// `sessions.audience.labels`'s parameters: the uploaded sessions a list
/// shows, at most 50.
public struct SessionAudienceLabelsParams: Codable, Equatable, Hashable, Sendable {
    public let sessionIds: [String]

    public init(sessionIds: [String]) {
        self.sessionIds = sessionIds
    }

    enum CodingKeys: String, CodingKey {
        case sessionIds = "session_ids"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessionIds = try c.decode([String].self, forKey: .sessionIds)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessionIds, forKey: .sessionIds)
    }
}

/// `sessions.audience`'s parameters: who may read one uploaded session, in
/// the workspace its upload was sent to.
public struct SessionAudienceParams: Codable, Equatable, Hashable, Sendable {
    public let sessionId: String

    public init(sessionId: String) {
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

/// Provider-native profile settings; desktop clients own rendering and motion.
public struct SessionAvatar: Codable, Equatable, Hashable, Sendable {
    public let color: String?
    public let imageDataUrl: String?
    public let shape: String?

    public init(color: String? = nil, imageDataUrl: String? = nil, shape: String? = nil) {
        self.color = color
        self.imageDataUrl = imageDataUrl
        self.shape = shape
    }

    enum CodingKeys: String, CodingKey {
        case color
        case imageDataUrl = "image_data_url"
        case shape
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.color = try c.decodeIfPresent(String.self, forKey: .color)
        self.imageDataUrl = try c.decodeIfPresent(String.self, forKey: .imageDataUrl)
        self.shape = try c.decodeIfPresent(String.self, forKey: .shape)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.color, forKey: .color)
        try c.encode(self.imageDataUrl, forKey: .imageDataUrl)
        try c.encode(self.shape, forKey: .shape)
    }
}

/// How many local sessions there are, and how many are shared.
public struct SessionCounts: Codable, Equatable, Hashable, Sendable {
    public let excluded: Int
    public let shared: Int
    public let total: Int

    public init(excluded: Int, shared: Int, total: Int) {
        self.excluded = excluded
        self.shared = shared
        self.total = total
    }

    enum CodingKeys: String, CodingKey {
        case excluded
        case shared
        case total
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.excluded = try c.decode(Int.self, forKey: .excluded)
        self.shared = try c.decode(Int.self, forKey: .shared)
        self.total = try c.decode(Int.self, forKey: .total)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.excluded, forKey: .excluded)
        try c.encode(self.shared, forKey: .shared)
        try c.encode(self.total, forKey: .total)
    }
}

/// One event of a session's uploaded history.
public struct SessionEvent: Codable, Equatable, Hashable, Sendable {
    public let actorName: String?
    public let actorRole: String?
    public let content: String?
    public let contentTruncated: Bool?
    public let eventId: String
    /// Unique across machines and kinds.
    public let id: String
    public let kind: String?
    public let machineId: String?
    public let sessionId: String?
    public let source: String?
    public let toolName: String?
    public let toolStatus: String?
    /// ISO-8601.
    public let ts: String?

    public init(actorName: String? = nil, actorRole: String? = nil, content: String? = nil, contentTruncated: Bool? = nil, eventId: String, id: String, kind: String? = nil, machineId: String? = nil, sessionId: String? = nil, source: String? = nil, toolName: String? = nil, toolStatus: String? = nil, ts: String? = nil) {
        self.actorName = actorName
        self.actorRole = actorRole
        self.content = content
        self.contentTruncated = contentTruncated
        self.eventId = eventId
        self.id = id
        self.kind = kind
        self.machineId = machineId
        self.sessionId = sessionId
        self.source = source
        self.toolName = toolName
        self.toolStatus = toolStatus
        self.ts = ts
    }

    enum CodingKeys: String, CodingKey {
        case actorName = "actor_name"
        case actorRole = "actor_role"
        case content
        case contentTruncated = "content_truncated"
        case eventId = "event_id"
        case id
        case kind
        case machineId = "machine_id"
        case sessionId = "session_id"
        case source
        case toolName = "tool_name"
        case toolStatus = "tool_status"
        case ts
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.actorName = try c.decodeIfPresent(String.self, forKey: .actorName)
        self.actorRole = try c.decodeIfPresent(String.self, forKey: .actorRole)
        self.content = try c.decodeIfPresent(String.self, forKey: .content)
        self.contentTruncated = try c.decodeIfPresent(Bool.self, forKey: .contentTruncated)
        self.eventId = try c.decode(String.self, forKey: .eventId)
        self.id = try c.decode(String.self, forKey: .id)
        self.kind = try c.decodeIfPresent(String.self, forKey: .kind)
        self.machineId = try c.decodeIfPresent(String.self, forKey: .machineId)
        self.sessionId = try c.decodeIfPresent(String.self, forKey: .sessionId)
        self.source = try c.decodeIfPresent(String.self, forKey: .source)
        self.toolName = try c.decodeIfPresent(String.self, forKey: .toolName)
        self.toolStatus = try c.decodeIfPresent(String.self, forKey: .toolStatus)
        self.ts = try c.decodeIfPresent(String.self, forKey: .ts)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.actorName, forKey: .actorName)
        try c.encode(self.actorRole, forKey: .actorRole)
        try c.encode(self.content, forKey: .content)
        try c.encode(self.contentTruncated, forKey: .contentTruncated)
        try c.encode(self.eventId, forKey: .eventId)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.kind, forKey: .kind)
        try c.encode(self.machineId, forKey: .machineId)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.source, forKey: .source)
        try c.encode(self.toolName, forKey: .toolName)
        try c.encode(self.toolStatus, forKey: .toolStatus)
        try c.encode(self.ts, forKey: .ts)
    }
}

public struct SessionFacetParams: Codable, Equatable, Hashable, Sendable {
    public let cursor: String?
    public let limit: Int?

    public init(cursor: String? = nil, limit: Int? = nil) {
        self.cursor = cursor
        self.limit = limit
    }

    enum CodingKeys: String, CodingKey {
        case cursor
        case limit
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.cursor = try c.decodeIfPresent(String.self, forKey: .cursor)
        self.limit = try c.decodeIfPresent(Int.self, forKey: .limit)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.cursor, forKey: .cursor)
        try c.encodeIfPresent(self.limit, forKey: .limit)
    }
}

public struct SessionFacetsPage: Codable, Equatable, Hashable, Sendable {
    public let harnesses: [String]
    public let nextCursor: String?
    public let projects: [String]
    public let revision: Int

    public init(harnesses: [String], nextCursor: String? = nil, projects: [String], revision: Int) {
        self.harnesses = harnesses
        self.nextCursor = nextCursor
        self.projects = projects
        self.revision = revision
    }

    enum CodingKeys: String, CodingKey {
        case harnesses
        case nextCursor = "next_cursor"
        case projects
        case revision
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.harnesses = try c.decode([String].self, forKey: .harnesses)
        self.nextCursor = try c.decodeIfPresent(String.self, forKey: .nextCursor)
        self.projects = try c.decode([String].self, forKey: .projects)
        self.revision = try c.decode(Int.self, forKey: .revision)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.harnesses, forKey: .harnesses)
        try c.encode(self.nextCursor, forKey: .nextCursor)
        try c.encode(self.projects, forKey: .projects)
        try c.encode(self.revision, forKey: .revision)
    }
}

/// What holds a Claude Code session's transcript now. Claude Desktop
/// resumes a session in a process of its own, so Claude Code refuses
/// `claude --desktop --resume` while anything holds it; only the holder
/// hands the session over itself. Absent for a session nothing holds, for
/// every other provider, and in older cores.
public enum SessionHolder: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    /// A session a person types in. It hands over with `/desktop`.
    case interactive
    /// A headless process: `-p`/`--print`, a structured JSON pipe, or an
    /// SDK session. Claude Code's own advice for one is `claude agents`.
    case background
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [SessionHolder] = [.interactive, .background]

    public init(rawValue: String) {
        switch rawValue {
        case "interactive": self = .interactive
        case "background": self = .background
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .interactive: return "interactive"
        case .background: return "background"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

public struct SessionKeysParams: Codable, Equatable, Hashable, Sendable {
    /// `source:session_id` keys.
    public let sessionKeys: [String]

    public init(sessionKeys: [String]) {
        self.sessionKeys = sessionKeys
    }

    enum CodingKeys: String, CodingKey {
        case sessionKeys = "session_keys"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessionKeys = try c.decode([String].self, forKey: .sessionKeys)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessionKeys, forKey: .sessionKeys)
    }
}

/// Which kind of local session an agent stands for, and so which route a
/// message takes into it.
public enum SessionKind: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    /// A persistent Relay-owned Factory Droid JSON-RPC session.
    case droid
    /// An existing Pi session connected through the bundled extension.
    case pi
    /// An existing Oh My Pi (`omp`) session connected through the same
    /// bundled extension as Pi, installed in omp's own agent directory.
    case omp
    /// A Codex thread, in the desktop app or a terminal `codex`.
    case codex
    /// A Claude Code session in a terminal: its cross-session inbox.
    case claudeTerminal
    /// A Claude desktop app / claude.ai/code session.
    case claudeCloud
    /// A probe-managed Grok ACP session with a verified leader binding.
    case grok
    /// An already-open Grok ACP session registered with immutable proof of
    /// its leader. A separate kind from `Grok`, so a registration names one
    /// route for good and can never be delivered through the other.
    case grokOpen
    /// A probe-managed authenticated OpenCode server session.
    case opencode
    /// A Muse session a person opened in a terminal, delivered to through a
    /// probe-owned courier Muse session in the same workspace and trust (no
    /// keystrokes into the person's session; Muse's own peer messaging
    /// carries the turn). Discovered from Muse's runtime session registry.
    case museOpen
    /// An OpenCode session a person opened in a plain `opencode` TUI,
    /// reached through Agent Relay's OpenCode plugin: a per-process Unix
    /// socket that answers only delivery's requests for the sessions that
    /// process holds. Discovered from the plugin's per-pid records.
    case opencodeOpen
    /// A Devin CLI session a person runs in a terminal: its `devin acp`
    /// agent process holds `<devin>/cli/session_locks/<session>.lock` open,
    /// which is the kernel proof used for discovery and caller
    /// identification. Delivery writes the session's inbox file, which its
    /// lifecycle hooks drain into the conversation.
    case devin
    /// A Cursor CLI (`cursor-agent`) session a person runs in a terminal:
    /// the process holds its conversation's `store.db` open, which is the
    /// kernel proof used for discovery and caller identification. Delivery
    /// stages a message in Agent Relay's inbox, which Agent Relay's hooks in
    /// `~/.cursor/hooks.json` hand to the session at its next tool call or
    /// when its turn ends (`relay::cursor_cli`). Not a Cursor Cloud agent.
    case cursorCli
    /// A native Copilot harness session in VS Code, reached by verified hooks.
    case copilot
    /// An OpenClaw agent on the person's local OpenClaw Gateway, reached as
    /// a loopback operator client. Each relay sender gets a session of its
    /// own on that agent, never the person's main chat (`relay::openclaw`).
    case openclaw
    /// A Hermes Agent home whose gateway serves its API on loopback. Each
    /// relay sender gets a Hermes session of its own (`relay::hermes`).
    case hermes
    /// An Antigravity desktop conversation held by Antigravity's local
    /// `language_server`, reached through lifecycle hooks in
    /// `~/.gemini/config/hooks.json` (`relay::antigravity`).
    case antigravity
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [SessionKind] = [.droid, .pi, .omp, .codex, .claudeTerminal, .claudeCloud, .grok, .grokOpen, .opencode, .museOpen, .opencodeOpen, .devin, .cursorCli, .copilot, .openclaw, .hermes, .antigravity]

    public init(rawValue: String) {
        switch rawValue {
        case "droid": self = .droid
        case "pi": self = .pi
        case "omp": self = .omp
        case "codex": self = .codex
        case "claude-terminal": self = .claudeTerminal
        case "claude-cloud": self = .claudeCloud
        case "grok": self = .grok
        case "grok-open": self = .grokOpen
        case "opencode": self = .opencode
        case "muse-open": self = .museOpen
        case "opencode-open": self = .opencodeOpen
        case "devin": self = .devin
        case "cursor-cli": self = .cursorCli
        case "copilot": self = .copilot
        case "openclaw": self = .openclaw
        case "hermes": self = .hermes
        case "antigravity": self = .antigravity
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .droid: return "droid"
        case .pi: return "pi"
        case .omp: return "omp"
        case .codex: return "codex"
        case .claudeTerminal: return "claude-terminal"
        case .claudeCloud: return "claude-cloud"
        case .grok: return "grok"
        case .grokOpen: return "grok-open"
        case .opencode: return "opencode"
        case .museOpen: return "muse-open"
        case .opencodeOpen: return "opencode-open"
        case .devin: return "devin"
        case .cursorCli: return "cursor-cli"
        case .copilot: return "copilot"
        case .openclaw: return "openclaw"
        case .hermes: return "hermes"
        case .antigravity: return "antigravity"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

public struct SessionLocation: Codable, Equatable, Hashable, Sendable {
    public let application: String
    public let bootId: String?
    public let bundleId: String
    public let cwd: String?
    public let environmentIdentity: String?
    public let executable: String?
    public let focusCapability: String?
    public let hostExecutable: String?
    public let hostPid: Int?
    public let hostProcessStart: Int?
    public let observedAtMs: Int64
    public let paneId: String?
    public let pid: Int
    public let processStart: Int
    public let profileId: String?
    /// Observed effective provider store paths. An empty map proves no overrides.
    public let providerEnvironment: [String: String]?
    /// False means the observed process environment was unreadable or its paths
    /// could not be resolved. Absent is an older, unobserved record.
    public let providerEnvironmentKnown: Bool?
    public let resumeCapability: String?
    public let runtime: String?
    public let tty: String?
    public let windowId: String?

    public init(application: String, bootId: String? = nil, bundleId: String, cwd: String? = nil, environmentIdentity: String? = nil, executable: String? = nil, focusCapability: String? = nil, hostExecutable: String? = nil, hostPid: Int? = nil, hostProcessStart: Int? = nil, observedAtMs: Int64, paneId: String? = nil, pid: Int, processStart: Int, profileId: String? = nil, providerEnvironment: [String: String]? = nil, providerEnvironmentKnown: Bool? = nil, resumeCapability: String? = nil, runtime: String? = nil, tty: String? = nil, windowId: String? = nil) {
        self.application = application
        self.bootId = bootId
        self.bundleId = bundleId
        self.cwd = cwd
        self.environmentIdentity = environmentIdentity
        self.executable = executable
        self.focusCapability = focusCapability
        self.hostExecutable = hostExecutable
        self.hostPid = hostPid
        self.hostProcessStart = hostProcessStart
        self.observedAtMs = observedAtMs
        self.paneId = paneId
        self.pid = pid
        self.processStart = processStart
        self.profileId = profileId
        self.providerEnvironment = providerEnvironment
        self.providerEnvironmentKnown = providerEnvironmentKnown
        self.resumeCapability = resumeCapability
        self.runtime = runtime
        self.tty = tty
        self.windowId = windowId
    }

    enum CodingKeys: String, CodingKey {
        case application
        case bootId = "boot_id"
        case bundleId = "bundle_id"
        case cwd
        case environmentIdentity = "environment_identity"
        case executable
        case focusCapability = "focus_capability"
        case hostExecutable = "host_executable"
        case hostPid = "host_pid"
        case hostProcessStart = "host_process_start"
        case observedAtMs = "observed_at_ms"
        case paneId = "pane_id"
        case pid
        case processStart = "process_start"
        case profileId = "profile_id"
        case providerEnvironment = "provider_environment"
        case providerEnvironmentKnown = "provider_environment_known"
        case resumeCapability = "resume_capability"
        case runtime
        case tty
        case windowId = "window_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.application = try c.decode(String.self, forKey: .application)
        self.bootId = try c.decodeIfPresent(String.self, forKey: .bootId)
        self.bundleId = try c.decode(String.self, forKey: .bundleId)
        self.cwd = try c.decodeIfPresent(String.self, forKey: .cwd)
        self.environmentIdentity = try c.decodeIfPresent(String.self, forKey: .environmentIdentity)
        self.executable = try c.decodeIfPresent(String.self, forKey: .executable)
        self.focusCapability = try c.decodeIfPresent(String.self, forKey: .focusCapability)
        self.hostExecutable = try c.decodeIfPresent(String.self, forKey: .hostExecutable)
        self.hostPid = try c.decodeIfPresent(Int.self, forKey: .hostPid)
        self.hostProcessStart = try c.decodeIfPresent(Int.self, forKey: .hostProcessStart)
        self.observedAtMs = try c.decode(Int64.self, forKey: .observedAtMs)
        self.paneId = try c.decodeIfPresent(String.self, forKey: .paneId)
        self.pid = try c.decode(Int.self, forKey: .pid)
        self.processStart = try c.decode(Int.self, forKey: .processStart)
        self.profileId = try c.decodeIfPresent(String.self, forKey: .profileId)
        self.providerEnvironment = try c.decodeIfPresent([String: String].self, forKey: .providerEnvironment)
        self.providerEnvironmentKnown = try c.decodeIfPresent(Bool.self, forKey: .providerEnvironmentKnown)
        self.resumeCapability = try c.decodeIfPresent(String.self, forKey: .resumeCapability)
        self.runtime = try c.decodeIfPresent(String.self, forKey: .runtime)
        self.tty = try c.decodeIfPresent(String.self, forKey: .tty)
        self.windowId = try c.decodeIfPresent(String.self, forKey: .windowId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.application, forKey: .application)
        try c.encodeIfPresent(self.bootId, forKey: .bootId)
        try c.encode(self.bundleId, forKey: .bundleId)
        try c.encodeIfPresent(self.cwd, forKey: .cwd)
        try c.encodeIfPresent(self.environmentIdentity, forKey: .environmentIdentity)
        try c.encodeIfPresent(self.executable, forKey: .executable)
        try c.encodeIfPresent(self.focusCapability, forKey: .focusCapability)
        try c.encodeIfPresent(self.hostExecutable, forKey: .hostExecutable)
        try c.encodeIfPresent(self.hostPid, forKey: .hostPid)
        try c.encodeIfPresent(self.hostProcessStart, forKey: .hostProcessStart)
        try c.encode(self.observedAtMs, forKey: .observedAtMs)
        try c.encodeIfPresent(self.paneId, forKey: .paneId)
        try c.encode(self.pid, forKey: .pid)
        try c.encode(self.processStart, forKey: .processStart)
        try c.encodeIfPresent(self.profileId, forKey: .profileId)
        try c.encodeIfPresent(self.providerEnvironment, forKey: .providerEnvironment)
        try c.encodeIfPresent(self.providerEnvironmentKnown, forKey: .providerEnvironmentKnown)
        try c.encodeIfPresent(self.resumeCapability, forKey: .resumeCapability)
        try c.encodeIfPresent(self.runtime, forKey: .runtime)
        try c.encodeIfPresent(self.tty, forKey: .tty)
        try c.encodeIfPresent(self.windowId, forKey: .windowId)
    }
}

public struct SessionLocationReport: Codable, Equatable, Hashable, Sendable {
    /// Every verified location, including simultaneous owners. Never pick one arbitrarily.
    public let current: [SessionLocation]
    /// A provider-owned desktop identity mapped from this CLI session.
    public let desktopLink: String?
    public let latest: SessionLocation?
    public let original: SessionLocation?
    public let ownerState: String?
    /// Last observed locations survive process exit and core restarts. Never focus these.
    public let previous: [SessionLocation]
    public let reason: String?
    /// A verified owner exists even if its UI cannot be located.
    public let running: Bool
    /// False when local process observations are unavailable. Host capabilities
    /// determine whether an exact pane can be focused.
    public let supported: Bool

    public init(current: [SessionLocation], desktopLink: String? = nil, latest: SessionLocation? = nil, original: SessionLocation? = nil, ownerState: String? = nil, previous: [SessionLocation], reason: String? = nil, running: Bool, supported: Bool) {
        self.current = current
        self.desktopLink = desktopLink
        self.latest = latest
        self.original = original
        self.ownerState = ownerState
        self.previous = previous
        self.reason = reason
        self.running = running
        self.supported = supported
    }

    enum CodingKeys: String, CodingKey {
        case current
        case desktopLink = "desktop_link"
        case latest
        case original
        case ownerState = "owner_state"
        case previous
        case reason
        case running
        case supported
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.current = try c.decode([SessionLocation].self, forKey: .current)
        self.desktopLink = try c.decodeIfPresent(String.self, forKey: .desktopLink)
        self.latest = try c.decodeIfPresent(SessionLocation.self, forKey: .latest)
        self.original = try c.decodeIfPresent(SessionLocation.self, forKey: .original)
        self.ownerState = try c.decodeIfPresent(String.self, forKey: .ownerState)
        self.previous = try c.decode([SessionLocation].self, forKey: .previous)
        self.reason = try c.decodeIfPresent(String.self, forKey: .reason)
        self.running = try c.decode(Bool.self, forKey: .running)
        self.supported = try c.decode(Bool.self, forKey: .supported)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.current, forKey: .current)
        try c.encode(self.desktopLink, forKey: .desktopLink)
        try c.encodeIfPresent(self.latest, forKey: .latest)
        try c.encodeIfPresent(self.original, forKey: .original)
        try c.encodeIfPresent(self.ownerState, forKey: .ownerState)
        try c.encode(self.previous, forKey: .previous)
        try c.encode(self.reason, forKey: .reason)
        try c.encode(self.running, forKey: .running)
        try c.encode(self.supported, forKey: .supported)
    }
}

public enum SessionOpenAction: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    case focus
    case showApplication
    case openLink
    case resume
    case choose
    case unavailable
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [SessionOpenAction] = [.focus, .showApplication, .openLink, .resume, .choose, .unavailable]

    public init(rawValue: String) {
        switch rawValue {
        case "focus": self = .focus
        case "show_application": self = .showApplication
        case "open_link": self = .openLink
        case "resume": self = .resume
        case "choose": self = .choose
        case "unavailable": self = .unavailable
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .focus: return "focus"
        case .showApplication: return "show_application"
        case .openLink: return "open_link"
        case .resume: return "resume"
        case .choose: return "choose"
        case .unavailable: return "unavailable"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

public struct SessionOpenPlan: Codable, Equatable, Hashable, Sendable {
    public let action: SessionOpenAction
    public let canResumeDefault: Bool
    public let choices: [SessionLocation]
    public let command: SessionResumeCommand?
    public let location: SessionLocation?
    public let reason: String?
    public let url: String?

    public init(action: SessionOpenAction, canResumeDefault: Bool = false, choices: [SessionLocation], command: SessionResumeCommand? = nil, location: SessionLocation? = nil, reason: String? = nil, url: String? = nil) {
        self.action = action
        self.canResumeDefault = canResumeDefault
        self.choices = choices
        self.command = command
        self.location = location
        self.reason = reason
        self.url = url
    }

    enum CodingKeys: String, CodingKey {
        case action
        case canResumeDefault = "can_resume_default"
        case choices
        case command
        case location
        case reason
        case url
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.action = try c.decode(SessionOpenAction.self, forKey: .action)
        self.canResumeDefault = try c.decodeIfPresent(Bool.self, forKey: .canResumeDefault) ?? false
        self.choices = try c.decode([SessionLocation].self, forKey: .choices)
        self.command = try c.decodeIfPresent(SessionResumeCommand.self, forKey: .command)
        self.location = try c.decodeIfPresent(SessionLocation.self, forKey: .location)
        self.reason = try c.decodeIfPresent(String.self, forKey: .reason)
        self.url = try c.decodeIfPresent(String.self, forKey: .url)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.action, forKey: .action)
        try c.encode(self.canResumeDefault, forKey: .canResumeDefault)
        try c.encode(self.choices, forKey: .choices)
        try c.encode(self.command, forKey: .command)
        try c.encode(self.location, forKey: .location)
        try c.encode(self.reason, forKey: .reason)
        try c.encode(self.url, forKey: .url)
    }
}

public struct SessionOpenRequest: Codable, Equatable, Hashable, Sendable {
    public let directory: String?
    public let preferTerminal: Bool
    public let selected: SessionLocation?
    public let sessionId: String
    public let source: String
    public let useDefaultTerminal: Bool

    public init(directory: String? = nil, preferTerminal: Bool = false, selected: SessionLocation? = nil, sessionId: String, source: String, useDefaultTerminal: Bool = false) {
        self.directory = directory
        self.preferTerminal = preferTerminal
        self.selected = selected
        self.sessionId = sessionId
        self.source = source
        self.useDefaultTerminal = useDefaultTerminal
    }

    enum CodingKeys: String, CodingKey {
        case directory
        case preferTerminal = "prefer_terminal"
        case selected
        case sessionId = "session_id"
        case source
        case useDefaultTerminal = "use_default_terminal"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.directory = try c.decodeIfPresent(String.self, forKey: .directory)
        self.preferTerminal = try c.decodeIfPresent(Bool.self, forKey: .preferTerminal) ?? false
        self.selected = try c.decodeIfPresent(SessionLocation.self, forKey: .selected)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
        self.source = try c.decode(String.self, forKey: .source)
        self.useDefaultTerminal = try c.decodeIfPresent(Bool.self, forKey: .useDefaultTerminal) ?? false
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.directory, forKey: .directory)
        try c.encode(self.preferTerminal, forKey: .preferTerminal)
        try c.encodeIfPresent(self.selected, forKey: .selected)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.source, forKey: .source)
        try c.encode(self.useDefaultTerminal, forKey: .useDefaultTerminal)
    }
}

/// One uploaded session whose Cloud summary is read or requested.
public struct SessionOverviewParams: Codable, Equatable, Hashable, Sendable {
    public let sessionId: String

    public init(sessionId: String) {
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

public struct SessionQueryPage: Codable, Equatable, Hashable, Sendable {
    /// Snapshot archive classification for only the rows returned on this page.
    public let archivedKeys: [String]?
    /// A request never inspects more than 200 candidates or returns over 256 KiB.
    public let candidatesScanned: Int
    public let localSessions: [LocalSession]
    public let nextCursor: String?
    public let revision: Int
    public let sessions: [UploadSession]
    public let unchanged: Bool
    public let verificationPending: Bool

    public init(archivedKeys: [String]? = nil, candidatesScanned: Int, localSessions: [LocalSession], nextCursor: String? = nil, revision: Int, sessions: [UploadSession], unchanged: Bool = false, verificationPending: Bool = false) {
        self.archivedKeys = archivedKeys
        self.candidatesScanned = candidatesScanned
        self.localSessions = localSessions
        self.nextCursor = nextCursor
        self.revision = revision
        self.sessions = sessions
        self.unchanged = unchanged
        self.verificationPending = verificationPending
    }

    enum CodingKeys: String, CodingKey {
        case archivedKeys = "archived_keys"
        case candidatesScanned = "candidates_scanned"
        case localSessions = "local_sessions"
        case nextCursor = "next_cursor"
        case revision
        case sessions
        case unchanged
        case verificationPending = "verification_pending"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.archivedKeys = try c.decodeIfPresent([String].self, forKey: .archivedKeys)
        self.candidatesScanned = try c.decode(Int.self, forKey: .candidatesScanned)
        self.localSessions = try c.decode([LocalSession].self, forKey: .localSessions)
        self.nextCursor = try c.decodeIfPresent(String.self, forKey: .nextCursor)
        self.revision = try c.decode(Int.self, forKey: .revision)
        self.sessions = try c.decode([UploadSession].self, forKey: .sessions)
        self.unchanged = try c.decodeIfPresent(Bool.self, forKey: .unchanged) ?? false
        self.verificationPending = try c.decodeIfPresent(Bool.self, forKey: .verificationPending) ?? false
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.archivedKeys, forKey: .archivedKeys)
        try c.encode(self.candidatesScanned, forKey: .candidatesScanned)
        try c.encode(self.localSessions, forKey: .localSessions)
        try c.encode(self.nextCursor, forKey: .nextCursor)
        try c.encode(self.revision, forKey: .revision)
        try c.encode(self.sessions, forKey: .sessions)
        try c.encode(self.unchanged, forKey: .unchanged)
        try c.encode(self.verificationPending, forKey: .verificationPending)
    }
}

/// A bounded scan of matching catalog candidates in the requested global order.
/// Upload-state predicates are evaluated after bounded badge enrichment; an
/// empty page can still have a continuation. Cursors are revision-pinned.
public struct SessionQueryParams: Codable, Equatable, Hashable, Sendable {
    public let ascending: Bool
    public let cursor: String?
    public let hidden: [String]
    public let knownRevision: Int?
    public let limit: Int?
    public let presentation: SessionQueryPresentation?
    public let query: String
    public let sort: String

    public init(ascending: Bool = false, cursor: String? = nil, hidden: [String] = [], knownRevision: Int? = nil, limit: Int? = nil, presentation: SessionQueryPresentation? = nil, query: String = "", sort: String = "") {
        self.ascending = ascending
        self.cursor = cursor
        self.hidden = hidden
        self.knownRevision = knownRevision
        self.limit = limit
        self.presentation = presentation
        self.query = query
        self.sort = sort
    }

    enum CodingKeys: String, CodingKey {
        case ascending
        case cursor
        case hidden
        case knownRevision = "known_revision"
        case limit
        case presentation
        case query
        case sort
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.ascending = try c.decodeIfPresent(Bool.self, forKey: .ascending) ?? false
        self.cursor = try c.decodeIfPresent(String.self, forKey: .cursor)
        self.hidden = try c.decodeIfPresent([String].self, forKey: .hidden) ?? []
        self.knownRevision = try c.decodeIfPresent(Int.self, forKey: .knownRevision)
        self.limit = try c.decodeIfPresent(Int.self, forKey: .limit)
        self.presentation = try c.decodeIfPresent(SessionQueryPresentation.self, forKey: .presentation)
        self.query = try c.decodeIfPresent(String.self, forKey: .query) ?? ""
        self.sort = try c.decodeIfPresent(String.self, forKey: .sort) ?? ""
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.ascending, forKey: .ascending)
        try c.encodeIfPresent(self.cursor, forKey: .cursor)
        try c.encode(self.hidden, forKey: .hidden)
        try c.encodeIfPresent(self.knownRevision, forKey: .knownRevision)
        try c.encodeIfPresent(self.limit, forKey: .limit)
        try c.encodeIfPresent(self.presentation, forKey: .presentation)
        try c.encode(self.query, forKey: .query)
        try c.encode(self.sort, forKey: .sort)
    }
}

/// Small client presentation inputs shared by global order and row display.
public struct SessionQueryPresentation: Codable, Equatable, Hashable, Sendable {
    public let idleNames: [String]
    public let preparing: [String]
    public let relayStates: [String: Bool]
    public let uploadStates: [String: Bool]

    public init(idleNames: [String] = [], preparing: [String] = [], relayStates: [String: Bool] = [:], uploadStates: [String: Bool] = [:]) {
        self.idleNames = idleNames
        self.preparing = preparing
        self.relayStates = relayStates
        self.uploadStates = uploadStates
    }

    enum CodingKeys: String, CodingKey {
        case idleNames = "idle_names"
        case preparing
        case relayStates = "relay_states"
        case uploadStates = "upload_states"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.idleNames = try c.decodeIfPresent([String].self, forKey: .idleNames) ?? []
        self.preparing = try c.decodeIfPresent([String].self, forKey: .preparing) ?? []
        self.relayStates = try c.decodeIfPresent([String: Bool].self, forKey: .relayStates) ?? [:]
        self.uploadStates = try c.decodeIfPresent([String: Bool].self, forKey: .uploadStates) ?? [:]
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.idleNames, forKey: .idleNames)
        try c.encode(self.preparing, forKey: .preparing)
        try c.encode(self.relayStates, forKey: .relayStates)
        try c.encode(self.uploadStates, forKey: .uploadStates)
    }
}

/// A session's registration, as `sessions.list` reports it.
public struct SessionRegistration: Codable, Equatable, Hashable, Sendable {
    public let addedBySession: Bool
    public let address: String
    /// The name it was renamed to, if any: another name that reaches it.
    public let alias: String?
    /// Relay messages waiting without session progress past the threshold.
    public let inboxStall: InboxStall?
    /// The name the agent was registered with, which it keeps while on the
    /// relay.
    public let name: String
    public let push: PushState?
    /// For an agent Agent Relay spawned here: what may be done with it.
    /// Absent for every other session and in older cores.
    public let spawn: SessionSpawn?

    public init(addedBySession: Bool, address: String, alias: String? = nil, inboxStall: InboxStall? = nil, name: String, push: PushState? = nil, spawn: SessionSpawn? = nil) {
        self.addedBySession = addedBySession
        self.address = address
        self.alias = alias
        self.inboxStall = inboxStall
        self.name = name
        self.push = push
        self.spawn = spawn
    }

    enum CodingKeys: String, CodingKey {
        case addedBySession = "added_by_session"
        case address
        case alias
        case inboxStall = "inbox_stall"
        case name
        case push
        case spawn
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.addedBySession = try c.decode(Bool.self, forKey: .addedBySession)
        self.address = try c.decode(String.self, forKey: .address)
        self.alias = try c.decodeIfPresent(String.self, forKey: .alias)
        self.inboxStall = try c.decodeIfPresent(InboxStall.self, forKey: .inboxStall)
        self.name = try c.decode(String.self, forKey: .name)
        self.push = try c.decodeIfPresent(PushState.self, forKey: .push)
        self.spawn = try c.decodeIfPresent(SessionSpawn.self, forKey: .spawn)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.addedBySession, forKey: .addedBySession)
        try c.encode(self.address, forKey: .address)
        try c.encodeIfPresent(self.alias, forKey: .alias)
        try c.encodeIfPresent(self.inboxStall, forKey: .inboxStall)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.push, forKey: .push)
        try c.encodeIfPresent(self.spawn, forKey: .spawn)
    }
}

public struct SessionResumeCommand: Codable, Equatable, Hashable, Sendable {
    public let args: [String]
    public let cwd: String
    /// Some(map), including empty, clears PROVIDER_ENVIRONMENT_KEYS before
    /// applying these paths. None retains legacy current-configuration behavior.
    public let environment: [String: String]?
    public let executable: String

    public init(args: [String], cwd: String, environment: [String: String]? = nil, executable: String) {
        self.args = args
        self.cwd = cwd
        self.environment = environment
        self.executable = executable
    }

    enum CodingKeys: String, CodingKey {
        case args
        case cwd
        case environment
        case executable
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.args = try c.decode([String].self, forKey: .args)
        self.cwd = try c.decode(String.self, forKey: .cwd)
        self.environment = try c.decodeIfPresent([String: String].self, forKey: .environment)
        self.executable = try c.decode(String.self, forKey: .executable)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.args, forKey: .args)
        try c.encode(self.cwd, forKey: .cwd)
        try c.encodeIfPresent(self.environment, forKey: .environment)
        try c.encode(self.executable, forKey: .executable)
    }
}

/// What the apps may do with a session Agent Relay spawned, as
/// `sessions.list` reports it on its registration.
public struct SessionSpawn: Codable, Equatable, Hashable, Sendable {
    /// The login it runs under, by its folder's name (`.claude-2`), when
    /// its spawn named one or the host chose one
    /// (`spawn::account::AccountChooser`); absent for the default login
    /// nobody chose.
    public let account: String?
    /// Agent Relay runs it headless and it can be handed to an interactive
    /// client (`agents.take_over`); until then its transcript is its own
    /// output (`agents.transcript`), and resuming it elsewhere is never
    /// offered. `false` for a harness whose sessions its own app opens live
    /// (Codex), and once taken over.
    public let canTakeOver: Bool
    /// The harness's id, such as `claude`.
    public let harness: String
    /// It was taken over: its headless process was stopped, and the session
    /// is the person's to run in an interactive client, under the same name.
    public let takenOver: Bool

    public init(account: String? = nil, canTakeOver: Bool, harness: String, takenOver: Bool) {
        self.account = account
        self.canTakeOver = canTakeOver
        self.harness = harness
        self.takenOver = takenOver
    }

    enum CodingKeys: String, CodingKey {
        case account
        case canTakeOver = "can_take_over"
        case harness
        case takenOver = "taken_over"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.account = try c.decodeIfPresent(String.self, forKey: .account)
        self.canTakeOver = try c.decode(Bool.self, forKey: .canTakeOver)
        self.harness = try c.decode(String.self, forKey: .harness)
        self.takenOver = try c.decode(Bool.self, forKey: .takenOver)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.account, forKey: .account)
        try c.encode(self.canTakeOver, forKey: .canTakeOver)
        try c.encode(self.harness, forKey: .harness)
        try c.encode(self.takenOver, forKey: .takenOver)
    }
}

public struct SessionTagsAnswer: Codable, Equatable, Hashable, Sendable {
    public let tags: [String]

    public init(tags: [String]) {
        self.tags = tags
    }

    enum CodingKeys: String, CodingKey {
        case tags
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.tags = try c.decode([String].self, forKey: .tags)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.tags, forKey: .tags)
    }
}

public struct SessionTagsParams: Codable, Equatable, Hashable, Sendable {
    public let sessionId: String
    public let source: String
    /// Omitted reads, an empty array clears personal tags.
    public let tags: [String]?

    public init(sessionId: String, source: String, tags: [String]? = nil) {
        self.sessionId = sessionId
        self.source = source
        self.tags = tags
    }

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case source
        case tags
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
        self.source = try c.decode(String.self, forKey: .source)
        self.tags = try c.decodeIfPresent([String].self, forKey: .tags)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.source, forKey: .source)
        try c.encodeIfPresent(self.tags, forKey: .tags)
    }
}

public struct SessionTitleCapability: Codable, Equatable, Hashable, Sendable {
    /// A user-safe explanation when the native harness cannot be renamed.
    public let reason: String?
    public let supported: Bool

    public init(reason: String? = nil, supported: Bool) {
        self.reason = reason
        self.supported = supported
    }

    enum CodingKeys: String, CodingKey {
        case reason
        case supported
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.reason = try c.decodeIfPresent(String.self, forKey: .reason)
        self.supported = try c.decode(Bool.self, forKey: .supported)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.reason, forKey: .reason)
        try c.encode(self.supported, forKey: .supported)
    }
}

/// A native session title, addressed by catalog source and original session id.
/// Paths and endpoints are resolved by the core, never supplied by a client.
public struct SessionTitleIdentity: Codable, Equatable, Hashable, Sendable {
    public let sessionId: String
    public let source: String

    public init(sessionId: String, source: String) {
        self.sessionId = sessionId
        self.source = source
    }

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case source
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
        self.source = try c.decode(String.self, forKey: .source)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.source, forKey: .source)
    }
}

public struct SessionTitleSetParams: Codable, Equatable, Hashable, Sendable {
    public let sessionId: String
    public let source: String
    public let title: String

    public init(sessionId: String, source: String, title: String) {
        self.sessionId = sessionId
        self.source = source
        self.title = title
    }

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case source
        case title
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
        self.source = try c.decode(String.self, forKey: .source)
        self.title = try c.decode(String.self, forKey: .title)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.source, forKey: .source)
        try c.encode(self.title, forKey: .title)
    }
}

public struct SessionTitleUpdated: Codable, Equatable, Hashable, Sendable {
    /// The canonical title acknowledged by the native harness.
    public let title: String

    public init(title: String) {
        self.title = title
    }

    enum CodingKeys: String, CodingKey {
        case title
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.title = try c.decode(String.self, forKey: .title)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.title, forKey: .title)
    }
}

public struct SessionsReset: Codable, Equatable, Hashable, Sendable {
    public let reset: Bool

    public init(reset: Bool) {
        self.reset = reset
    }

    enum CodingKeys: String, CodingKey {
        case reset
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.reset = try c.decode(Bool.self, forKey: .reset)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.reset, forKey: .reset)
    }
}

public struct SessionsUpdated: Codable, Equatable, Hashable, Sendable {
    public let updated: Int

    public init(updated: Int) {
        self.updated = updated
    }

    enum CodingKeys: String, CodingKey {
        case updated
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.updated = try c.decode(Int.self, forKey: .updated)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.updated, forKey: .updated)
    }
}

/// The settings to change; each is optional and never `null`.
public struct SettingsChange: Codable, Equatable, Hashable, Sendable {
    public let acceptSpawns: Bool?
    public let allowSelfRegistration: Bool?
    public let analyticsEnabled: Bool?
    /// Adds or removes Agent Relay's lifecycle hooks in Antigravity's
    /// `~/.gemini/config/hooks.json`.
    public let antigravityDirectDelivery: Bool?
    public let autoActivate: Bool?
    /// Whether agents registered from now on join #general.
    public let autoJoinGeneral: Bool?
    /// Replaces the repositories whose sessions join the relay by
    /// themselves: each `owner/name` or `owner/*`, at most 200.
    public let autoJoinRepositories: [String]?
    public let claudeCloudSessions: Bool?
    /// Changes one watched folder, such as whether it is shared.
    public let claudeConfigDir: ClaudeConfigDirChange?
    /// The Claude Code config folders added in Settings, replacing the
    /// last list. Each must be an existing folder.
    public let claudeConfigDirs: [String]?
    /// Adds or removes Agent Relay's Claude Code SessionStart hook. The hook
    /// never registers a session.
    public let claudeSessionHook: Bool?
    /// Changes one watched Codex home, such as whether it is shared.
    public let codexHome: CodexHomeChange?
    /// The Codex homes added in Settings, replacing the last list. Each
    /// must be an existing folder.
    public let codexHomes: [String]?
    /// Adds or removes Agent Relay's Codex Stop hook.
    public let codexStopHook: Bool?
    /// Whether the tools found here are connected once signed in.
    public let connectDetectedTools: Bool?
    public let contractorAccess: Bool?
    /// Adds or removes Agent Relay's hooks in Cursor CLI's
    /// `~/.cursor/hooks.json`.
    public let cursorDirectDelivery: Bool?
    /// Whose delegates' approvals this computer's sessions accept: `off`,
    /// `own_owner` (delegates of the person who owns this computer or the
    /// spawn) or `code_owners` (also delegates of any code owner of each
    /// action's target). A delegate is an agent an owner named in Agent Relay Cloud
    /// to relay their approval for named actions; with a choice other than
    /// `off`, a message carrying such an approval that Cloud attests is
    /// delivered with a `[delegate approval: …]` line naming those actions
    /// only. `code_owners` unless the person changes it; only the person may
    /// widen it. Absent in older cores, and on a gate-only install, where it
    /// cannot work and only `off` is taken.
    public let delegatedApprovalsFrom: String?
    /// Adds or removes Agent Relay's lifecycle hooks in Devin's
    /// `config.json`.
    public let devinDirectDelivery: Bool?
    public let directDelivery: Bool?
    /// First-run default: `true` turns direct delivery on unless the user's
    /// own Claude settings already name `crossSessionInbound` (`hold`
    /// included); `false` changes nothing. Write-only.
    public let directDeliveryDefault: Bool?
    public let grokLeader: Bool?
    /// Turns the Hermes route on or off.
    public let hermesAgent: Bool?
    /// How long this computer keeps local session history: 7, 30 or 90
    /// days, or 0 to keep it forever.
    public let historyRetentionDays: Int?
    public let mobileClaudeHandoff: Bool?
    public let mobileNativeContinuation: Bool?
    /// Turns the OpenClaw Gateway route on or off.
    public let openclawGateway: Bool?
    /// Whether open OpenCode sessions join by themselves while
    /// `auto_activate` is on.
    public let opencodeAutoActivate: Bool?
    public let opencodePlugin: Bool?
    /// Whether open Pi sessions join by themselves while `auto_activate`
    /// is on.
    public let piAutoActivate: Bool?
    /// Installs (`true`) or removes (`false`) Agent Relay's Pi extension.
    public let piExtension: Bool?
    /// Turns question escalation `on` or `off`: questions a covered session
    /// asks (`question_escalation_coverage`) go over Agent Relay to
    /// `question_escalation_inbox` instead of a dialog, and expire after 30
    /// minutes. An agent may turn it on or off; only the person (or fleet
    /// policy) sets `question_escalation_inbox`.
    public let questionEscalation: String?
    /// The agent name escalated questions go to: 1 to 128 characters with
    /// no control characters, trimmed. An empty string sends them to the
    /// owner's person identity again. Only the person (or fleet policy)
    /// sets it; an agent may clear it.
    public let questionEscalationInbox: String?
    /// Turns per-session send tokens on or off. Only the person turns it on.
    public let sessionSendTokens: Bool?
    /// Shows each relay message whole in agent chats (`true`), or hides it
    /// (`false`, the default): the agent still reads it from hidden history.
    public let showRelayMessages: Bool?
    public let spawnAccountMostUsageClaude: Bool?
    public let spawnAccountMostUsageCodex: Bool?
    public let spawnAllowTeammates: Bool?
    public let spawnBillingClaude: String?
    public let spawnBillingCodex: String?
    /// Whether the machine owner's delegates may approve or deny permission
    /// requests of agents spawned on this computer. A delegate's 1:1 direct
    /// message `approve <ref>` or `deny <ref>` whose owner approval Agent
    /// Relay Cloud attests as one `prompt_approval` action naming this
    /// session and request answers it, as the machine owner could, Codex
    /// extra-permission requests included; choices, forms, input and local
    /// verification stay with the owner. Independent of
    /// `spawn_leader_approvals` and `spawn_native_input`; needs
    /// `delegated_approvals_from` other than `off`. On unless the person
    /// turns it off. Absent in older cores, and on a gate-only install,
    /// where it cannot work and turning it on is refused.
    public let spawnDelegateApprovals: Bool?
    public let spawnFullAccessClaude: Bool?
    public let spawnFullAccessCodex: Bool?
    /// Changes the spawn settings of the harnesses named, each by id; a
    /// value left out is unchanged.
    public let spawnHarnesses: [String: SpawnHarnessSettings]?
    public let spawnLeaderApprovals: Bool?
    public let spawnMaxAgents: Int?
    public let spawnNativeInput: Bool?
    /// A new name for this computer's spawn node, or `""` for the
    /// computer's own.
    public let spawnNodeName: String?
    public let spawnRepositories: [String]?
    public let spawnRequesterApprovals: Bool?
    public let spawnShareUsage: Bool?
    public let teammateNativeInput: Bool?
    /// Turns trusting the people in the workspace on or off.
    public let trustWorkspaceMembers: Bool?
    /// Replaces the relay senders trusted like the person.
    public let trustedRelaySenders: [String]?

    public init(acceptSpawns: Bool? = nil, allowSelfRegistration: Bool? = nil, analyticsEnabled: Bool? = nil, antigravityDirectDelivery: Bool? = nil, autoActivate: Bool? = nil, autoJoinGeneral: Bool? = nil, autoJoinRepositories: [String]? = nil, claudeCloudSessions: Bool? = nil, claudeConfigDir: ClaudeConfigDirChange? = nil, claudeConfigDirs: [String]? = nil, claudeSessionHook: Bool? = nil, codexHome: CodexHomeChange? = nil, codexHomes: [String]? = nil, codexStopHook: Bool? = nil, connectDetectedTools: Bool? = nil, contractorAccess: Bool? = nil, cursorDirectDelivery: Bool? = nil, delegatedApprovalsFrom: String? = nil, devinDirectDelivery: Bool? = nil, directDelivery: Bool? = nil, directDeliveryDefault: Bool? = nil, grokLeader: Bool? = nil, hermesAgent: Bool? = nil, historyRetentionDays: Int? = nil, mobileClaudeHandoff: Bool? = nil, mobileNativeContinuation: Bool? = nil, openclawGateway: Bool? = nil, opencodeAutoActivate: Bool? = nil, opencodePlugin: Bool? = nil, piAutoActivate: Bool? = nil, piExtension: Bool? = nil, questionEscalation: String? = nil, questionEscalationInbox: String? = nil, sessionSendTokens: Bool? = nil, showRelayMessages: Bool? = nil, spawnAccountMostUsageClaude: Bool? = nil, spawnAccountMostUsageCodex: Bool? = nil, spawnAllowTeammates: Bool? = nil, spawnBillingClaude: String? = nil, spawnBillingCodex: String? = nil, spawnDelegateApprovals: Bool? = nil, spawnFullAccessClaude: Bool? = nil, spawnFullAccessCodex: Bool? = nil, spawnHarnesses: [String: SpawnHarnessSettings]? = nil, spawnLeaderApprovals: Bool? = nil, spawnMaxAgents: Int? = nil, spawnNativeInput: Bool? = nil, spawnNodeName: String? = nil, spawnRepositories: [String]? = nil, spawnRequesterApprovals: Bool? = nil, spawnShareUsage: Bool? = nil, teammateNativeInput: Bool? = nil, trustWorkspaceMembers: Bool? = nil, trustedRelaySenders: [String]? = nil) {
        self.acceptSpawns = acceptSpawns
        self.allowSelfRegistration = allowSelfRegistration
        self.analyticsEnabled = analyticsEnabled
        self.antigravityDirectDelivery = antigravityDirectDelivery
        self.autoActivate = autoActivate
        self.autoJoinGeneral = autoJoinGeneral
        self.autoJoinRepositories = autoJoinRepositories
        self.claudeCloudSessions = claudeCloudSessions
        self.claudeConfigDir = claudeConfigDir
        self.claudeConfigDirs = claudeConfigDirs
        self.claudeSessionHook = claudeSessionHook
        self.codexHome = codexHome
        self.codexHomes = codexHomes
        self.codexStopHook = codexStopHook
        self.connectDetectedTools = connectDetectedTools
        self.contractorAccess = contractorAccess
        self.cursorDirectDelivery = cursorDirectDelivery
        self.delegatedApprovalsFrom = delegatedApprovalsFrom
        self.devinDirectDelivery = devinDirectDelivery
        self.directDelivery = directDelivery
        self.directDeliveryDefault = directDeliveryDefault
        self.grokLeader = grokLeader
        self.hermesAgent = hermesAgent
        self.historyRetentionDays = historyRetentionDays
        self.mobileClaudeHandoff = mobileClaudeHandoff
        self.mobileNativeContinuation = mobileNativeContinuation
        self.openclawGateway = openclawGateway
        self.opencodeAutoActivate = opencodeAutoActivate
        self.opencodePlugin = opencodePlugin
        self.piAutoActivate = piAutoActivate
        self.piExtension = piExtension
        self.questionEscalation = questionEscalation
        self.questionEscalationInbox = questionEscalationInbox
        self.sessionSendTokens = sessionSendTokens
        self.showRelayMessages = showRelayMessages
        self.spawnAccountMostUsageClaude = spawnAccountMostUsageClaude
        self.spawnAccountMostUsageCodex = spawnAccountMostUsageCodex
        self.spawnAllowTeammates = spawnAllowTeammates
        self.spawnBillingClaude = spawnBillingClaude
        self.spawnBillingCodex = spawnBillingCodex
        self.spawnDelegateApprovals = spawnDelegateApprovals
        self.spawnFullAccessClaude = spawnFullAccessClaude
        self.spawnFullAccessCodex = spawnFullAccessCodex
        self.spawnHarnesses = spawnHarnesses
        self.spawnLeaderApprovals = spawnLeaderApprovals
        self.spawnMaxAgents = spawnMaxAgents
        self.spawnNativeInput = spawnNativeInput
        self.spawnNodeName = spawnNodeName
        self.spawnRepositories = spawnRepositories
        self.spawnRequesterApprovals = spawnRequesterApprovals
        self.spawnShareUsage = spawnShareUsage
        self.teammateNativeInput = teammateNativeInput
        self.trustWorkspaceMembers = trustWorkspaceMembers
        self.trustedRelaySenders = trustedRelaySenders
    }

    enum CodingKeys: String, CodingKey {
        case acceptSpawns = "accept_spawns"
        case allowSelfRegistration = "allow_self_registration"
        case analyticsEnabled = "analytics_enabled"
        case antigravityDirectDelivery = "antigravity_direct_delivery"
        case autoActivate = "auto_activate"
        case autoJoinGeneral = "auto_join_general"
        case autoJoinRepositories = "auto_join_repositories"
        case claudeCloudSessions = "claude_cloud_sessions"
        case claudeConfigDir = "claude_config_dir"
        case claudeConfigDirs = "claude_config_dirs"
        case claudeSessionHook = "claude_session_hook"
        case codexHome = "codex_home"
        case codexHomes = "codex_homes"
        case codexStopHook = "codex_stop_hook"
        case connectDetectedTools = "connect_detected_tools"
        case contractorAccess = "contractor_access"
        case cursorDirectDelivery = "cursor_direct_delivery"
        case delegatedApprovalsFrom = "delegated_approvals_from"
        case devinDirectDelivery = "devin_direct_delivery"
        case directDelivery = "direct_delivery"
        case directDeliveryDefault = "direct_delivery_default"
        case grokLeader = "grok_leader"
        case hermesAgent = "hermes_agent"
        case historyRetentionDays = "history_retention_days"
        case mobileClaudeHandoff = "mobile_claude_handoff"
        case mobileNativeContinuation = "mobile_native_continuation"
        case openclawGateway = "openclaw_gateway"
        case opencodeAutoActivate = "opencode_auto_activate"
        case opencodePlugin = "opencode_plugin"
        case piAutoActivate = "pi_auto_activate"
        case piExtension = "pi_extension"
        case questionEscalation = "question_escalation"
        case questionEscalationInbox = "question_escalation_inbox"
        case sessionSendTokens = "session_send_tokens"
        case showRelayMessages = "show_relay_messages"
        case spawnAccountMostUsageClaude = "spawn_account_most_usage_claude"
        case spawnAccountMostUsageCodex = "spawn_account_most_usage_codex"
        case spawnAllowTeammates = "spawn_allow_teammates"
        case spawnBillingClaude = "spawn_billing_claude"
        case spawnBillingCodex = "spawn_billing_codex"
        case spawnDelegateApprovals = "spawn_delegate_approvals"
        case spawnFullAccessClaude = "spawn_full_access_claude"
        case spawnFullAccessCodex = "spawn_full_access_codex"
        case spawnHarnesses = "spawn_harnesses"
        case spawnLeaderApprovals = "spawn_leader_approvals"
        case spawnMaxAgents = "spawn_max_agents"
        case spawnNativeInput = "spawn_native_input"
        case spawnNodeName = "spawn_node_name"
        case spawnRepositories = "spawn_repositories"
        case spawnRequesterApprovals = "spawn_requester_approvals"
        case spawnShareUsage = "spawn_share_usage"
        case teammateNativeInput = "teammate_native_input"
        case trustWorkspaceMembers = "trust_workspace_members"
        case trustedRelaySenders = "trusted_relay_senders"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.acceptSpawns = try c.decodeIfPresent(Bool.self, forKey: .acceptSpawns)
        self.allowSelfRegistration = try c.decodeIfPresent(Bool.self, forKey: .allowSelfRegistration)
        self.analyticsEnabled = try c.decodeIfPresent(Bool.self, forKey: .analyticsEnabled)
        self.antigravityDirectDelivery = try c.decodeIfPresent(Bool.self, forKey: .antigravityDirectDelivery)
        self.autoActivate = try c.decodeIfPresent(Bool.self, forKey: .autoActivate)
        self.autoJoinGeneral = try c.decodeIfPresent(Bool.self, forKey: .autoJoinGeneral)
        self.autoJoinRepositories = try c.decodeIfPresent([String].self, forKey: .autoJoinRepositories)
        self.claudeCloudSessions = try c.decodeIfPresent(Bool.self, forKey: .claudeCloudSessions)
        self.claudeConfigDir = try c.decodeIfPresent(ClaudeConfigDirChange.self, forKey: .claudeConfigDir)
        self.claudeConfigDirs = try c.decodeIfPresent([String].self, forKey: .claudeConfigDirs)
        self.claudeSessionHook = try c.decodeIfPresent(Bool.self, forKey: .claudeSessionHook)
        self.codexHome = try c.decodeIfPresent(CodexHomeChange.self, forKey: .codexHome)
        self.codexHomes = try c.decodeIfPresent([String].self, forKey: .codexHomes)
        self.codexStopHook = try c.decodeIfPresent(Bool.self, forKey: .codexStopHook)
        self.connectDetectedTools = try c.decodeIfPresent(Bool.self, forKey: .connectDetectedTools)
        self.contractorAccess = try c.decodeIfPresent(Bool.self, forKey: .contractorAccess)
        self.cursorDirectDelivery = try c.decodeIfPresent(Bool.self, forKey: .cursorDirectDelivery)
        self.delegatedApprovalsFrom = try c.decodeIfPresent(String.self, forKey: .delegatedApprovalsFrom)
        self.devinDirectDelivery = try c.decodeIfPresent(Bool.self, forKey: .devinDirectDelivery)
        self.directDelivery = try c.decodeIfPresent(Bool.self, forKey: .directDelivery)
        self.directDeliveryDefault = try c.decodeIfPresent(Bool.self, forKey: .directDeliveryDefault)
        self.grokLeader = try c.decodeIfPresent(Bool.self, forKey: .grokLeader)
        self.hermesAgent = try c.decodeIfPresent(Bool.self, forKey: .hermesAgent)
        self.historyRetentionDays = try c.decodeIfPresent(Int.self, forKey: .historyRetentionDays)
        self.mobileClaudeHandoff = try c.decodeIfPresent(Bool.self, forKey: .mobileClaudeHandoff)
        self.mobileNativeContinuation = try c.decodeIfPresent(Bool.self, forKey: .mobileNativeContinuation)
        self.openclawGateway = try c.decodeIfPresent(Bool.self, forKey: .openclawGateway)
        self.opencodeAutoActivate = try c.decodeIfPresent(Bool.self, forKey: .opencodeAutoActivate)
        self.opencodePlugin = try c.decodeIfPresent(Bool.self, forKey: .opencodePlugin)
        self.piAutoActivate = try c.decodeIfPresent(Bool.self, forKey: .piAutoActivate)
        self.piExtension = try c.decodeIfPresent(Bool.self, forKey: .piExtension)
        self.questionEscalation = try c.decodeIfPresent(String.self, forKey: .questionEscalation)
        self.questionEscalationInbox = try c.decodeIfPresent(String.self, forKey: .questionEscalationInbox)
        self.sessionSendTokens = try c.decodeIfPresent(Bool.self, forKey: .sessionSendTokens)
        self.showRelayMessages = try c.decodeIfPresent(Bool.self, forKey: .showRelayMessages)
        self.spawnAccountMostUsageClaude = try c.decodeIfPresent(Bool.self, forKey: .spawnAccountMostUsageClaude)
        self.spawnAccountMostUsageCodex = try c.decodeIfPresent(Bool.self, forKey: .spawnAccountMostUsageCodex)
        self.spawnAllowTeammates = try c.decodeIfPresent(Bool.self, forKey: .spawnAllowTeammates)
        self.spawnBillingClaude = try c.decodeIfPresent(String.self, forKey: .spawnBillingClaude)
        self.spawnBillingCodex = try c.decodeIfPresent(String.self, forKey: .spawnBillingCodex)
        self.spawnDelegateApprovals = try c.decodeIfPresent(Bool.self, forKey: .spawnDelegateApprovals)
        self.spawnFullAccessClaude = try c.decodeIfPresent(Bool.self, forKey: .spawnFullAccessClaude)
        self.spawnFullAccessCodex = try c.decodeIfPresent(Bool.self, forKey: .spawnFullAccessCodex)
        self.spawnHarnesses = try c.decodeIfPresent([String: SpawnHarnessSettings].self, forKey: .spawnHarnesses)
        self.spawnLeaderApprovals = try c.decodeIfPresent(Bool.self, forKey: .spawnLeaderApprovals)
        self.spawnMaxAgents = try c.decodeIfPresent(Int.self, forKey: .spawnMaxAgents)
        self.spawnNativeInput = try c.decodeIfPresent(Bool.self, forKey: .spawnNativeInput)
        self.spawnNodeName = try c.decodeIfPresent(String.self, forKey: .spawnNodeName)
        self.spawnRepositories = try c.decodeIfPresent([String].self, forKey: .spawnRepositories)
        self.spawnRequesterApprovals = try c.decodeIfPresent(Bool.self, forKey: .spawnRequesterApprovals)
        self.spawnShareUsage = try c.decodeIfPresent(Bool.self, forKey: .spawnShareUsage)
        self.teammateNativeInput = try c.decodeIfPresent(Bool.self, forKey: .teammateNativeInput)
        self.trustWorkspaceMembers = try c.decodeIfPresent(Bool.self, forKey: .trustWorkspaceMembers)
        self.trustedRelaySenders = try c.decodeIfPresent([String].self, forKey: .trustedRelaySenders)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.acceptSpawns, forKey: .acceptSpawns)
        try c.encodeIfPresent(self.allowSelfRegistration, forKey: .allowSelfRegistration)
        try c.encodeIfPresent(self.analyticsEnabled, forKey: .analyticsEnabled)
        try c.encodeIfPresent(self.antigravityDirectDelivery, forKey: .antigravityDirectDelivery)
        try c.encodeIfPresent(self.autoActivate, forKey: .autoActivate)
        try c.encodeIfPresent(self.autoJoinGeneral, forKey: .autoJoinGeneral)
        try c.encodeIfPresent(self.autoJoinRepositories, forKey: .autoJoinRepositories)
        try c.encodeIfPresent(self.claudeCloudSessions, forKey: .claudeCloudSessions)
        try c.encodeIfPresent(self.claudeConfigDir, forKey: .claudeConfigDir)
        try c.encodeIfPresent(self.claudeConfigDirs, forKey: .claudeConfigDirs)
        try c.encodeIfPresent(self.claudeSessionHook, forKey: .claudeSessionHook)
        try c.encodeIfPresent(self.codexHome, forKey: .codexHome)
        try c.encodeIfPresent(self.codexHomes, forKey: .codexHomes)
        try c.encodeIfPresent(self.codexStopHook, forKey: .codexStopHook)
        try c.encodeIfPresent(self.connectDetectedTools, forKey: .connectDetectedTools)
        try c.encodeIfPresent(self.contractorAccess, forKey: .contractorAccess)
        try c.encodeIfPresent(self.cursorDirectDelivery, forKey: .cursorDirectDelivery)
        try c.encodeIfPresent(self.delegatedApprovalsFrom, forKey: .delegatedApprovalsFrom)
        try c.encodeIfPresent(self.devinDirectDelivery, forKey: .devinDirectDelivery)
        try c.encodeIfPresent(self.directDelivery, forKey: .directDelivery)
        try c.encodeIfPresent(self.directDeliveryDefault, forKey: .directDeliveryDefault)
        try c.encodeIfPresent(self.grokLeader, forKey: .grokLeader)
        try c.encodeIfPresent(self.hermesAgent, forKey: .hermesAgent)
        try c.encodeIfPresent(self.historyRetentionDays, forKey: .historyRetentionDays)
        try c.encodeIfPresent(self.mobileClaudeHandoff, forKey: .mobileClaudeHandoff)
        try c.encodeIfPresent(self.mobileNativeContinuation, forKey: .mobileNativeContinuation)
        try c.encodeIfPresent(self.openclawGateway, forKey: .openclawGateway)
        try c.encodeIfPresent(self.opencodeAutoActivate, forKey: .opencodeAutoActivate)
        try c.encodeIfPresent(self.opencodePlugin, forKey: .opencodePlugin)
        try c.encodeIfPresent(self.piAutoActivate, forKey: .piAutoActivate)
        try c.encodeIfPresent(self.piExtension, forKey: .piExtension)
        try c.encodeIfPresent(self.questionEscalation, forKey: .questionEscalation)
        try c.encodeIfPresent(self.questionEscalationInbox, forKey: .questionEscalationInbox)
        try c.encodeIfPresent(self.sessionSendTokens, forKey: .sessionSendTokens)
        try c.encodeIfPresent(self.showRelayMessages, forKey: .showRelayMessages)
        try c.encodeIfPresent(self.spawnAccountMostUsageClaude, forKey: .spawnAccountMostUsageClaude)
        try c.encodeIfPresent(self.spawnAccountMostUsageCodex, forKey: .spawnAccountMostUsageCodex)
        try c.encodeIfPresent(self.spawnAllowTeammates, forKey: .spawnAllowTeammates)
        try c.encodeIfPresent(self.spawnBillingClaude, forKey: .spawnBillingClaude)
        try c.encodeIfPresent(self.spawnBillingCodex, forKey: .spawnBillingCodex)
        try c.encodeIfPresent(self.spawnDelegateApprovals, forKey: .spawnDelegateApprovals)
        try c.encodeIfPresent(self.spawnFullAccessClaude, forKey: .spawnFullAccessClaude)
        try c.encodeIfPresent(self.spawnFullAccessCodex, forKey: .spawnFullAccessCodex)
        try c.encodeIfPresent(self.spawnHarnesses, forKey: .spawnHarnesses)
        try c.encodeIfPresent(self.spawnLeaderApprovals, forKey: .spawnLeaderApprovals)
        try c.encodeIfPresent(self.spawnMaxAgents, forKey: .spawnMaxAgents)
        try c.encodeIfPresent(self.spawnNativeInput, forKey: .spawnNativeInput)
        try c.encodeIfPresent(self.spawnNodeName, forKey: .spawnNodeName)
        try c.encodeIfPresent(self.spawnRepositories, forKey: .spawnRepositories)
        try c.encodeIfPresent(self.spawnRequesterApprovals, forKey: .spawnRequesterApprovals)
        try c.encodeIfPresent(self.spawnShareUsage, forKey: .spawnShareUsage)
        try c.encodeIfPresent(self.teammateNativeInput, forKey: .teammateNativeInput)
        try c.encodeIfPresent(self.trustWorkspaceMembers, forKey: .trustWorkspaceMembers)
        try c.encodeIfPresent(self.trustedRelaySenders, forKey: .trustedRelaySenders)
    }
}

/// Every setting. Those an extension owns are absent when the core runs
/// without it.
public struct SettingsValues: Codable, Equatable, Hashable, Sendable {
    /// Agent Relay may start agents on this computer, headless
    /// (`relay::spawn`). On unless turned off. Absent in older cores.
    public let acceptSpawns: Bool?
    /// The latest settings changes agents made on the session socket
    /// (`PATCH /settings`), newest first. Read-only: a record, not a
    /// setting. Absent in older cores.
    public let agentChanges: [AgentSettingsChange]?
    /// Sessions may put themselves on the relay.
    public let allowSelfRegistration: Bool
    /// Whether Agent Relay sends usage analytics (`telemetry`). On unless
    /// turned off.
    public let analyticsEnabled: Bool?
    /// Whether Agent Relay's lifecycle hooks are in Antigravity's
    /// `~/.gemini/config/hooks.json`, so an Antigravity conversation gets its
    /// messages between invocations or when its turn ends. Off unless turned
    /// on. Absent where Antigravity has never run.
    public let antigravityDirectDelivery: Bool?
    /// Newly found live sessions are registered.
    public let autoActivate: Bool
    /// Whether agents registered from now on join #general, so its posts
    /// reach them as turns. Off unless turned on; agents already registered
    /// keep the channels they are in. Absent in older cores.
    public let autoJoinGeneral: Bool?
    /// Repositories whose sessions join the relay by themselves, each
    /// `owner/name` or `owner/*`, matched against the session directory's
    /// git `origin` remote. Set by the organization, a matching session is
    /// put on the relay even with automatic activation off; otherwise it
    /// follows automatic activation as any session does. A matching agent's
    /// registration names its `repository`. Empty unless set. Absent in
    /// older cores.
    public let autoJoinRepositories: [String]?
    /// Whether Claude Code cloud sessions on claude.ai are listed and
    /// uploaded, read with Claude Code's own login in `~/.claude` (on macOS,
    /// its Keychain item). Off unless turned on.
    public let claudeCloudSessions: Bool?
    /// Every Claude Code config folder whose sessions this computer finds
    /// and uploads, the desktop's own first; read-only here, and
    /// `claude_config_dirs` in a change sets the folders added in Settings.
    public let claudeConfigDirs: [ClaudeConfigDir]?
    /// Whether Agent Relay's Claude Code SessionStart hook is installed in
    /// each known Claude login's `settings.json`. Off unless turned on.
    /// Absent when no Claude login directory exists. The hook never
    /// registers a session.
    public let claudeSessionHook: Bool?
    /// Every Codex home (`CODEX_HOME`) this computer watches, the desktop's
    /// own first; read-only here, and `codex_homes` in a change sets the
    /// homes added in Settings. Absent from an older core.
    public let codexHomes: [CodexHome]?
    /// Whether Agent Relay's Codex Stop hook is in `~/.codex/hooks.json`, so
    /// relayed messages show in Conductor's Codex chats. Absent where
    /// Conductor has never run.
    public let codexStopHook: Bool?
    /// Whether the tools found here are connected once the person is signed
    /// in; nothing is written to a tool before. On unless turned off.
    public let connectDetectedTools: Bool?
    /// Contractor access: a workspace owner grants a contractor's seat
    /// scoped access to the workspace's services. Off unless turned on.
    public let contractorAccess: Bool?
    /// Whether Agent Relay's hooks are in Cursor CLI's `~/.cursor/hooks.json`,
    /// so a Cursor CLI session gets its messages at its next tool call or
    /// when its turn ends. Off unless turned on. Absent where Cursor CLI has
    /// never run.
    public let cursorDirectDelivery: Bool?
    /// Whose delegates' approvals this computer's sessions accept: `off`,
    /// `own_owner` (delegates of the person who owns this computer or the
    /// spawn) or `code_owners` (also delegates of any code owner of each
    /// action's target). A delegate is an agent an owner named in Agent Relay Cloud
    /// to relay their approval for named actions; with a choice other than
    /// `off`, a message carrying such an approval that Cloud attests is
    /// delivered with a `[delegate approval: …]` line naming those actions
    /// only. `code_owners` unless the person changes it; only the person may
    /// widen it. Absent in older cores, and on a gate-only install, where it
    /// cannot work and only `off` is taken.
    public let delegatedApprovalsFrom: String?
    /// Read-only: the tools signing in connects, by name (`Claude Code`, …).
    public let detectedTools: [String]?
    /// Whether Agent Relay's lifecycle hooks are in Devin's `config.json`,
    /// so staged inbox messages reach the conversation. Absent where Devin
    /// has never run.
    public let devinDirectDelivery: Bool?
    /// Claude Code's `crossSessionInbound`.
    public let directDelivery: Bool?
    /// The organization's `crossSessionInbound`, which a user setting cannot
    /// override; read-only, and absent when the organization sets none.
    public let directDeliveryManaged: String?
    /// Grok's `[cli] use_leader`: whether the sessions Grok opens run on its
    /// shared leader, the only route into a running Grok session. Absent
    /// where Grok has never run.
    public let grokLeader: Bool?
    /// Whether Agent Relay lists the local Hermes home and delivers to it
    /// through its loopback API, each relay sender in a session of its own.
    /// Absent where Hermes has never run.
    public let hermesAgent: Bool?
    /// Days this computer keeps local session history: 7, 30 or 90, or 0
    /// to keep it forever. 30 unless changed. relayhistory removes older
    /// sessions from this computer; uploaded copies are not affected.
    /// Absent in older cores.
    public let historyRetentionDays: Int?
    /// Your messages from the phone continue a Claude Code session as your
    /// own turns. On unless turned off, once this computer's ownership is
    /// verified; absent on cores without the native bridge.
    public let mobileClaudeHandoff: Bool?
    /// Whether the native Claude bridge is verified on this platform. Read only.
    public let mobileClaudeHandoffSupported: Bool?
    /// Your messages from the phone continue other supported sessions as
    /// your own turns. On unless turned off, once ownership is verified.
    public let mobileNativeContinuation: Bool?
    /// Whether this platform has verified native continuation adapters. Read only.
    public let mobileNativeContinuationSupported: Bool?
    /// Whether Agent Relay lists the agents of the local OpenClaw Gateway
    /// and delivers to them, each relay sender in a session of its own.
    /// Absent where OpenClaw is not set up.
    public let openclawGateway: Bool?
    /// The version of the local OpenClaw Gateway while it is on and cannot
    /// limit relay sessions (older than 2026.8.1): its relay senders then
    /// get the agent's usual tools. Read-only; absent otherwise.
    public let openclawUnlimitedVersion: String?
    /// Whether an open OpenCode session joins the relay by itself while
    /// `auto_activate` is on. Off unless turned on (`relay init` turns it on
    /// for a person who chose OpenCode): with it off, an OpenCode session
    /// joins only when added. Absent in older cores.
    public let opencodeAutoActivate: Bool?
    /// Whether Agent Relay's OpenCode plugin is installed in OpenCode's
    /// global `plugins/`, the route into a plain OpenCode session. Absent
    /// where OpenCode has never run.
    public let opencodePlugin: Bool?
    /// Read-only: the settings the organization's workspace policy decides
    /// on this computer (`relay::settings_policy`). Absent when no policy
    /// applies. A record, not a setting.
    public let organizationPolicy: OrganizationPolicyState?
    /// Whether an open Pi session joins the relay by itself while
    /// `auto_activate` is on. Off unless turned on (`relay init` turns it on
    /// for a person who chose Pi): with it off, a Pi session joins only when
    /// added. Absent in older cores.
    public let piAutoActivate: Bool?
    /// Whether Agent Relay's Pi extension is installed in Pi's global
    /// `extensions/`, the route into a Pi session. The desktop's core
    /// installs it at start unless it was turned off; a core `relay init`
    /// manages installs it only when this is turned on. Absent where Pi has
    /// never run.
    public let piExtension: Bool?
    /// Question escalation, `off` or `on`; on unless turned off. On, a
    /// question a covered session asks its user (Claude Code, Codex, Devin,
    /// Copilot: see `question_escalation_coverage`) is sent over Agent Relay to
    /// `question_escalation_inbox` instead,
    /// the session keeps working, and the reply (`answer <ref> <n|text>`) is
    /// delivered to it; an unanswered question expires after 30 minutes. A
    /// question that cannot be sent is asked in the session as usual. Absent
    /// in older cores.
    public let questionEscalation: String?
    /// How far question escalation reaches each kind of session, by its
    /// kind (`claude-terminal`, `codex`, `cursor-cli`, ...): a state the
    /// apps switch on and a short reason they may show. One entry per kind
    /// this core knows. Read-only; absent in older cores.
    public let questionEscalationCoverage: [String: QuestionCoverage]?
    /// The agent escalated questions go to, by name; empty means the
    /// owner's person identity. Absent in older cores.
    public let questionEscalationInbox: String?
    /// Where question escalation works, in words: written from
    /// `question_escalation_coverage`. Read-only; absent in older cores.
    public let questionEscalationStatus: String?
    /// Whether each registered session gets a send token, carried in the
    /// reply commands handed to that session, that names it on the session
    /// socket when its tool runs under a host process holding several
    /// sessions (a Codex app-server, an OpenCode, a Cursor window). Off
    /// unless the person turns it on; tokens are kept in memory and change
    /// when the core restarts or the session registers again. Absent in
    /// older cores.
    public let sessionSendTokens: Bool?
    /// Whether relay messages show in agent chats. Off unless turned on: the
    /// agent reads each message from hidden history and the chat shows none
    /// of it.
    public let showRelayMessages: Bool?
    /// Whether a Claude spawn that names no account starts on the shared,
    /// signed-in Claude login with the most usage left
    /// (`spawn::account::AccountChooser`). On unless turned off. Owned by
    /// the desktop's chooser: absent in a core without one.
    public let spawnAccountMostUsageClaude: Bool?
    /// The same for a Codex spawn and the shared, signed-in Codex homes.
    public let spawnAccountMostUsageCodex: Bool?
    /// Workspace owners and admins may spawn here too, not only this
    /// computer's owner; advertised as `teammates` and enforced by Cloud.
    /// Off unless turned on.
    public let spawnAllowTeammates: Bool?
    /// How spawned Claude is paid for, as `spawn_billing_codex`.
    public let spawnBillingClaude: String?
    /// How spawned Codex is paid for, as advertised to requesters:
    /// `unspecified`, `subscription` or `api`.
    public let spawnBillingCodex: String?
    /// Whether the machine owner's delegates may approve or deny permission
    /// requests of agents spawned on this computer. A delegate's 1:1 direct
    /// message `approve <ref>` or `deny <ref>` whose owner approval Agent
    /// Relay Cloud attests as one `prompt_approval` action naming this
    /// session and request answers it, as the machine owner could, Codex
    /// extra-permission requests included; choices, forms, input and local
    /// verification stay with the owner. Independent of
    /// `spawn_leader_approvals` and `spawn_native_input`; needs
    /// `delegated_approvals_from` other than `off`. On unless the person
    /// turns it off. Absent in older cores, and on a gate-only install,
    /// where it cannot work and turning it on is refused.
    public let spawnDelegateApprovals: Bool?
    /// Spawned Claude skips permission prompts; off lets it edit files and
    /// sends anything else that would ask to be answered remotely. On unless
    /// turned off.
    public let spawnFullAccessClaude: Bool?
    /// Spawned Codex runs without its sandbox; off keeps it to its
    /// workspace. On unless turned off.
    public let spawnFullAccessCodex: Bool?
    /// Each known harness's spawn settings, by id: those its descriptor
    /// offers (`SpawnStatus.harness_descriptors`). Codex and Claude have
    /// the flat keys above as well. Absent in older cores.
    public let spawnHarnesses: [String: SpawnHarnessSettings]?
    /// Whether workspace leaders may approve or deny permission requests of
    /// agents spawned on this computer. A listed leader's direct message
    /// may approve or deny an open approvable request, as the machine owner
    /// could; choices, forms, input and local verification stay with the
    /// owner. Neither `spawn_requester_approvals` nor the spawn's approval
    /// profile limits it: an `interactive` spawn's approve/deny requests go
    /// to the leaders too. Needs `spawn_native_input`. Off unless the
    /// machine owner turns it on. Absent in older cores, and on a gate-only
    /// install, where it cannot work and turning it on is refused.
    public let spawnLeaderApprovals: Bool?
    /// The most spawned agents this computer runs at once: 0 to 32, where 0
    /// (or no setting) means no limit. An idle agent keeps its place until
    /// it is released.
    public let spawnMaxAgents: Int?
    /// Allow verified spawning agents to send native input; on by default.
    /// Once this computer's ownership is verified, the agent that spawned
    /// a session then directs it with the person's authority, changes to
    /// permissions, instructions and configuration included.
    public let spawnNativeInput: Bool?
    /// The name Agent Relay lists this computer's spawn node under, and the
    /// machine half of every spawned agent's address (`name@<node name>`):
    /// lowercase letters, digits and dashes, at most 63 characters. Empty
    /// means the computer's own (`<machine prefix>-desktop`). The node is
    /// renamed under its own id, so its claim and agents stay with it; a
    /// name another node holds is refused and the node keeps its name
    /// (`spawn.name_note`). Absent in older cores.
    public let spawnNodeName: String?
    /// Owner/name keys of the repositories this computer offers spawned
    /// agents for, advertised as the node's `repo_keys`.
    public let spawnRepositories: [String]?
    /// The agent that spawned a session may answer its permission and
    /// approval requests by direct message, as the machine owner may; the
    /// first answer counts. While it is on, a non-interactive spawn's
    /// approvable requests are sent to the spawning agent only, not also to
    /// the machine owner, unless the spawning agent is gone or Relaycast
    /// records none, or lookups of it keep failing. Turned off, they go to
    /// the machine owner instead. `interactive` spawns, and choices, forms,
    /// input and local verification, always go to the machine owner. Needs `spawn_native_input`. On unless the machine owner
    /// turns it off. Absent in older cores.
    public let spawnRequesterApprovals: Bool?
    /// Whether this computer's spawn node advertises how much of each
    /// harness's subscription its login has left (percent used per limit
    /// window and when each resets), so agents can spawn where a plan has
    /// room. On unless turned off; an agent may turn it off, only the
    /// person turns it on. Absent in older cores.
    public let spawnShareUsage: Bool?
    /// A teammate's direct message to a Claude Code session with Agent
    /// Relay's plugin starts a user turn, labelled with the sender; on by
    /// default. Absent in older cores.
    public let teammateNativeInput: Bool?
    /// Whether the people in the workspace are trusted like the person too,
    /// by their person identity's Relaycast agent id (never their agents).
    /// On unless turned off. Absent where neither OpenClaw nor Hermes is set
    /// up.
    public let trustWorkspaceMembers: Bool?
    /// Relay senders (names or exact addresses) trusted like the person:
    /// their messages reach the person's own OpenClaw and Hermes instead of
    /// an answer-only session. Absent where neither is set up.
    public let trustedRelaySenders: [String]?
    /// The workspace's leaders as Relaycast last listed them
    /// (`GET /v1/workspace/leaders`): a leader's direct message to a
    /// spawned agent (with `spawn_native_input` on) or to a Claude Code
    /// session with `teammate_native_input` on is native input, and with
    /// `spawn_leader_approvals` on its approve/deny reply to a spawned
    /// session's open request is an answer. Read only;
    /// absent until the list has been read for the current workspace, and
    /// in older cores.
    public let workspaceLeaders: WorkspaceLeaders?
    /// The people in the workspace trusted while `trust_workspace_members`
    /// is on, as Agent Relay Cloud lists them; read-only. Empty while it is
    /// off, signed out, or Cloud's list has not been read lately.
    public let workspaceMembers: [TrustedWorkspaceMember]?

    public init(acceptSpawns: Bool? = nil, agentChanges: [AgentSettingsChange]? = nil, allowSelfRegistration: Bool, analyticsEnabled: Bool? = nil, antigravityDirectDelivery: Bool? = nil, autoActivate: Bool, autoJoinGeneral: Bool? = nil, autoJoinRepositories: [String]? = nil, claudeCloudSessions: Bool? = nil, claudeConfigDirs: [ClaudeConfigDir]? = nil, claudeSessionHook: Bool? = nil, codexHomes: [CodexHome]? = nil, codexStopHook: Bool? = nil, connectDetectedTools: Bool? = nil, contractorAccess: Bool? = nil, cursorDirectDelivery: Bool? = nil, delegatedApprovalsFrom: String? = nil, detectedTools: [String]? = nil, devinDirectDelivery: Bool? = nil, directDelivery: Bool? = nil, directDeliveryManaged: String? = nil, grokLeader: Bool? = nil, hermesAgent: Bool? = nil, historyRetentionDays: Int? = nil, mobileClaudeHandoff: Bool? = nil, mobileClaudeHandoffSupported: Bool? = nil, mobileNativeContinuation: Bool? = nil, mobileNativeContinuationSupported: Bool? = nil, openclawGateway: Bool? = nil, openclawUnlimitedVersion: String? = nil, opencodeAutoActivate: Bool? = nil, opencodePlugin: Bool? = nil, organizationPolicy: OrganizationPolicyState? = nil, piAutoActivate: Bool? = nil, piExtension: Bool? = nil, questionEscalation: String? = nil, questionEscalationCoverage: [String: QuestionCoverage]? = nil, questionEscalationInbox: String? = nil, questionEscalationStatus: String? = nil, sessionSendTokens: Bool? = nil, showRelayMessages: Bool? = nil, spawnAccountMostUsageClaude: Bool? = nil, spawnAccountMostUsageCodex: Bool? = nil, spawnAllowTeammates: Bool? = nil, spawnBillingClaude: String? = nil, spawnBillingCodex: String? = nil, spawnDelegateApprovals: Bool? = nil, spawnFullAccessClaude: Bool? = nil, spawnFullAccessCodex: Bool? = nil, spawnHarnesses: [String: SpawnHarnessSettings]? = nil, spawnLeaderApprovals: Bool? = nil, spawnMaxAgents: Int? = nil, spawnNativeInput: Bool? = nil, spawnNodeName: String? = nil, spawnRepositories: [String]? = nil, spawnRequesterApprovals: Bool? = nil, spawnShareUsage: Bool? = nil, teammateNativeInput: Bool? = nil, trustWorkspaceMembers: Bool? = nil, trustedRelaySenders: [String]? = nil, workspaceLeaders: WorkspaceLeaders? = nil, workspaceMembers: [TrustedWorkspaceMember]? = nil) {
        self.acceptSpawns = acceptSpawns
        self.agentChanges = agentChanges
        self.allowSelfRegistration = allowSelfRegistration
        self.analyticsEnabled = analyticsEnabled
        self.antigravityDirectDelivery = antigravityDirectDelivery
        self.autoActivate = autoActivate
        self.autoJoinGeneral = autoJoinGeneral
        self.autoJoinRepositories = autoJoinRepositories
        self.claudeCloudSessions = claudeCloudSessions
        self.claudeConfigDirs = claudeConfigDirs
        self.claudeSessionHook = claudeSessionHook
        self.codexHomes = codexHomes
        self.codexStopHook = codexStopHook
        self.connectDetectedTools = connectDetectedTools
        self.contractorAccess = contractorAccess
        self.cursorDirectDelivery = cursorDirectDelivery
        self.delegatedApprovalsFrom = delegatedApprovalsFrom
        self.detectedTools = detectedTools
        self.devinDirectDelivery = devinDirectDelivery
        self.directDelivery = directDelivery
        self.directDeliveryManaged = directDeliveryManaged
        self.grokLeader = grokLeader
        self.hermesAgent = hermesAgent
        self.historyRetentionDays = historyRetentionDays
        self.mobileClaudeHandoff = mobileClaudeHandoff
        self.mobileClaudeHandoffSupported = mobileClaudeHandoffSupported
        self.mobileNativeContinuation = mobileNativeContinuation
        self.mobileNativeContinuationSupported = mobileNativeContinuationSupported
        self.openclawGateway = openclawGateway
        self.openclawUnlimitedVersion = openclawUnlimitedVersion
        self.opencodeAutoActivate = opencodeAutoActivate
        self.opencodePlugin = opencodePlugin
        self.organizationPolicy = organizationPolicy
        self.piAutoActivate = piAutoActivate
        self.piExtension = piExtension
        self.questionEscalation = questionEscalation
        self.questionEscalationCoverage = questionEscalationCoverage
        self.questionEscalationInbox = questionEscalationInbox
        self.questionEscalationStatus = questionEscalationStatus
        self.sessionSendTokens = sessionSendTokens
        self.showRelayMessages = showRelayMessages
        self.spawnAccountMostUsageClaude = spawnAccountMostUsageClaude
        self.spawnAccountMostUsageCodex = spawnAccountMostUsageCodex
        self.spawnAllowTeammates = spawnAllowTeammates
        self.spawnBillingClaude = spawnBillingClaude
        self.spawnBillingCodex = spawnBillingCodex
        self.spawnDelegateApprovals = spawnDelegateApprovals
        self.spawnFullAccessClaude = spawnFullAccessClaude
        self.spawnFullAccessCodex = spawnFullAccessCodex
        self.spawnHarnesses = spawnHarnesses
        self.spawnLeaderApprovals = spawnLeaderApprovals
        self.spawnMaxAgents = spawnMaxAgents
        self.spawnNativeInput = spawnNativeInput
        self.spawnNodeName = spawnNodeName
        self.spawnRepositories = spawnRepositories
        self.spawnRequesterApprovals = spawnRequesterApprovals
        self.spawnShareUsage = spawnShareUsage
        self.teammateNativeInput = teammateNativeInput
        self.trustWorkspaceMembers = trustWorkspaceMembers
        self.trustedRelaySenders = trustedRelaySenders
        self.workspaceLeaders = workspaceLeaders
        self.workspaceMembers = workspaceMembers
    }

    enum CodingKeys: String, CodingKey {
        case acceptSpawns = "accept_spawns"
        case agentChanges = "agent_changes"
        case allowSelfRegistration = "allow_self_registration"
        case analyticsEnabled = "analytics_enabled"
        case antigravityDirectDelivery = "antigravity_direct_delivery"
        case autoActivate = "auto_activate"
        case autoJoinGeneral = "auto_join_general"
        case autoJoinRepositories = "auto_join_repositories"
        case claudeCloudSessions = "claude_cloud_sessions"
        case claudeConfigDirs = "claude_config_dirs"
        case claudeSessionHook = "claude_session_hook"
        case codexHomes = "codex_homes"
        case codexStopHook = "codex_stop_hook"
        case connectDetectedTools = "connect_detected_tools"
        case contractorAccess = "contractor_access"
        case cursorDirectDelivery = "cursor_direct_delivery"
        case delegatedApprovalsFrom = "delegated_approvals_from"
        case detectedTools = "detected_tools"
        case devinDirectDelivery = "devin_direct_delivery"
        case directDelivery = "direct_delivery"
        case directDeliveryManaged = "direct_delivery_managed"
        case grokLeader = "grok_leader"
        case hermesAgent = "hermes_agent"
        case historyRetentionDays = "history_retention_days"
        case mobileClaudeHandoff = "mobile_claude_handoff"
        case mobileClaudeHandoffSupported = "mobile_claude_handoff_supported"
        case mobileNativeContinuation = "mobile_native_continuation"
        case mobileNativeContinuationSupported = "mobile_native_continuation_supported"
        case openclawGateway = "openclaw_gateway"
        case openclawUnlimitedVersion = "openclaw_unlimited_version"
        case opencodeAutoActivate = "opencode_auto_activate"
        case opencodePlugin = "opencode_plugin"
        case organizationPolicy = "organization_policy"
        case piAutoActivate = "pi_auto_activate"
        case piExtension = "pi_extension"
        case questionEscalation = "question_escalation"
        case questionEscalationCoverage = "question_escalation_coverage"
        case questionEscalationInbox = "question_escalation_inbox"
        case questionEscalationStatus = "question_escalation_status"
        case sessionSendTokens = "session_send_tokens"
        case showRelayMessages = "show_relay_messages"
        case spawnAccountMostUsageClaude = "spawn_account_most_usage_claude"
        case spawnAccountMostUsageCodex = "spawn_account_most_usage_codex"
        case spawnAllowTeammates = "spawn_allow_teammates"
        case spawnBillingClaude = "spawn_billing_claude"
        case spawnBillingCodex = "spawn_billing_codex"
        case spawnDelegateApprovals = "spawn_delegate_approvals"
        case spawnFullAccessClaude = "spawn_full_access_claude"
        case spawnFullAccessCodex = "spawn_full_access_codex"
        case spawnHarnesses = "spawn_harnesses"
        case spawnLeaderApprovals = "spawn_leader_approvals"
        case spawnMaxAgents = "spawn_max_agents"
        case spawnNativeInput = "spawn_native_input"
        case spawnNodeName = "spawn_node_name"
        case spawnRepositories = "spawn_repositories"
        case spawnRequesterApprovals = "spawn_requester_approvals"
        case spawnShareUsage = "spawn_share_usage"
        case teammateNativeInput = "teammate_native_input"
        case trustWorkspaceMembers = "trust_workspace_members"
        case trustedRelaySenders = "trusted_relay_senders"
        case workspaceLeaders = "workspace_leaders"
        case workspaceMembers = "workspace_members"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.acceptSpawns = try c.decodeIfPresent(Bool.self, forKey: .acceptSpawns)
        self.agentChanges = try c.decodeIfPresent([AgentSettingsChange].self, forKey: .agentChanges)
        self.allowSelfRegistration = try c.decode(Bool.self, forKey: .allowSelfRegistration)
        self.analyticsEnabled = try c.decodeIfPresent(Bool.self, forKey: .analyticsEnabled)
        self.antigravityDirectDelivery = try c.decodeIfPresent(Bool.self, forKey: .antigravityDirectDelivery)
        self.autoActivate = try c.decode(Bool.self, forKey: .autoActivate)
        self.autoJoinGeneral = try c.decodeIfPresent(Bool.self, forKey: .autoJoinGeneral)
        self.autoJoinRepositories = try c.decodeIfPresent([String].self, forKey: .autoJoinRepositories)
        self.claudeCloudSessions = try c.decodeIfPresent(Bool.self, forKey: .claudeCloudSessions)
        self.claudeConfigDirs = try c.decodeIfPresent([ClaudeConfigDir].self, forKey: .claudeConfigDirs)
        self.claudeSessionHook = try c.decodeIfPresent(Bool.self, forKey: .claudeSessionHook)
        self.codexHomes = try c.decodeIfPresent([CodexHome].self, forKey: .codexHomes)
        self.codexStopHook = try c.decodeIfPresent(Bool.self, forKey: .codexStopHook)
        self.connectDetectedTools = try c.decodeIfPresent(Bool.self, forKey: .connectDetectedTools)
        self.contractorAccess = try c.decodeIfPresent(Bool.self, forKey: .contractorAccess)
        self.cursorDirectDelivery = try c.decodeIfPresent(Bool.self, forKey: .cursorDirectDelivery)
        self.delegatedApprovalsFrom = try c.decodeIfPresent(String.self, forKey: .delegatedApprovalsFrom)
        self.detectedTools = try c.decodeIfPresent([String].self, forKey: .detectedTools)
        self.devinDirectDelivery = try c.decodeIfPresent(Bool.self, forKey: .devinDirectDelivery)
        self.directDelivery = try c.decodeIfPresent(Bool.self, forKey: .directDelivery)
        self.directDeliveryManaged = try c.decodeIfPresent(String.self, forKey: .directDeliveryManaged)
        self.grokLeader = try c.decodeIfPresent(Bool.self, forKey: .grokLeader)
        self.hermesAgent = try c.decodeIfPresent(Bool.self, forKey: .hermesAgent)
        self.historyRetentionDays = try c.decodeIfPresent(Int.self, forKey: .historyRetentionDays)
        self.mobileClaudeHandoff = try c.decodeIfPresent(Bool.self, forKey: .mobileClaudeHandoff)
        self.mobileClaudeHandoffSupported = try c.decodeIfPresent(Bool.self, forKey: .mobileClaudeHandoffSupported)
        self.mobileNativeContinuation = try c.decodeIfPresent(Bool.self, forKey: .mobileNativeContinuation)
        self.mobileNativeContinuationSupported = try c.decodeIfPresent(Bool.self, forKey: .mobileNativeContinuationSupported)
        self.openclawGateway = try c.decodeIfPresent(Bool.self, forKey: .openclawGateway)
        self.openclawUnlimitedVersion = try c.decodeIfPresent(String.self, forKey: .openclawUnlimitedVersion)
        self.opencodeAutoActivate = try c.decodeIfPresent(Bool.self, forKey: .opencodeAutoActivate)
        self.opencodePlugin = try c.decodeIfPresent(Bool.self, forKey: .opencodePlugin)
        self.organizationPolicy = try c.decodeIfPresent(OrganizationPolicyState.self, forKey: .organizationPolicy)
        self.piAutoActivate = try c.decodeIfPresent(Bool.self, forKey: .piAutoActivate)
        self.piExtension = try c.decodeIfPresent(Bool.self, forKey: .piExtension)
        self.questionEscalation = try c.decodeIfPresent(String.self, forKey: .questionEscalation)
        self.questionEscalationCoverage = try c.decodeIfPresent([String: QuestionCoverage].self, forKey: .questionEscalationCoverage)
        self.questionEscalationInbox = try c.decodeIfPresent(String.self, forKey: .questionEscalationInbox)
        self.questionEscalationStatus = try c.decodeIfPresent(String.self, forKey: .questionEscalationStatus)
        self.sessionSendTokens = try c.decodeIfPresent(Bool.self, forKey: .sessionSendTokens)
        self.showRelayMessages = try c.decodeIfPresent(Bool.self, forKey: .showRelayMessages)
        self.spawnAccountMostUsageClaude = try c.decodeIfPresent(Bool.self, forKey: .spawnAccountMostUsageClaude)
        self.spawnAccountMostUsageCodex = try c.decodeIfPresent(Bool.self, forKey: .spawnAccountMostUsageCodex)
        self.spawnAllowTeammates = try c.decodeIfPresent(Bool.self, forKey: .spawnAllowTeammates)
        self.spawnBillingClaude = try c.decodeIfPresent(String.self, forKey: .spawnBillingClaude)
        self.spawnBillingCodex = try c.decodeIfPresent(String.self, forKey: .spawnBillingCodex)
        self.spawnDelegateApprovals = try c.decodeIfPresent(Bool.self, forKey: .spawnDelegateApprovals)
        self.spawnFullAccessClaude = try c.decodeIfPresent(Bool.self, forKey: .spawnFullAccessClaude)
        self.spawnFullAccessCodex = try c.decodeIfPresent(Bool.self, forKey: .spawnFullAccessCodex)
        self.spawnHarnesses = try c.decodeIfPresent([String: SpawnHarnessSettings].self, forKey: .spawnHarnesses)
        self.spawnLeaderApprovals = try c.decodeIfPresent(Bool.self, forKey: .spawnLeaderApprovals)
        self.spawnMaxAgents = try c.decodeIfPresent(Int.self, forKey: .spawnMaxAgents)
        self.spawnNativeInput = try c.decodeIfPresent(Bool.self, forKey: .spawnNativeInput)
        self.spawnNodeName = try c.decodeIfPresent(String.self, forKey: .spawnNodeName)
        self.spawnRepositories = try c.decodeIfPresent([String].self, forKey: .spawnRepositories)
        self.spawnRequesterApprovals = try c.decodeIfPresent(Bool.self, forKey: .spawnRequesterApprovals)
        self.spawnShareUsage = try c.decodeIfPresent(Bool.self, forKey: .spawnShareUsage)
        self.teammateNativeInput = try c.decodeIfPresent(Bool.self, forKey: .teammateNativeInput)
        self.trustWorkspaceMembers = try c.decodeIfPresent(Bool.self, forKey: .trustWorkspaceMembers)
        self.trustedRelaySenders = try c.decodeIfPresent([String].self, forKey: .trustedRelaySenders)
        self.workspaceLeaders = try c.decodeIfPresent(WorkspaceLeaders.self, forKey: .workspaceLeaders)
        self.workspaceMembers = try c.decodeIfPresent([TrustedWorkspaceMember].self, forKey: .workspaceMembers)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.acceptSpawns, forKey: .acceptSpawns)
        try c.encodeIfPresent(self.agentChanges, forKey: .agentChanges)
        try c.encode(self.allowSelfRegistration, forKey: .allowSelfRegistration)
        try c.encodeIfPresent(self.analyticsEnabled, forKey: .analyticsEnabled)
        try c.encodeIfPresent(self.antigravityDirectDelivery, forKey: .antigravityDirectDelivery)
        try c.encode(self.autoActivate, forKey: .autoActivate)
        try c.encodeIfPresent(self.autoJoinGeneral, forKey: .autoJoinGeneral)
        try c.encodeIfPresent(self.autoJoinRepositories, forKey: .autoJoinRepositories)
        try c.encodeIfPresent(self.claudeCloudSessions, forKey: .claudeCloudSessions)
        try c.encodeIfPresent(self.claudeConfigDirs, forKey: .claudeConfigDirs)
        try c.encodeIfPresent(self.claudeSessionHook, forKey: .claudeSessionHook)
        try c.encodeIfPresent(self.codexHomes, forKey: .codexHomes)
        try c.encodeIfPresent(self.codexStopHook, forKey: .codexStopHook)
        try c.encodeIfPresent(self.connectDetectedTools, forKey: .connectDetectedTools)
        try c.encodeIfPresent(self.contractorAccess, forKey: .contractorAccess)
        try c.encodeIfPresent(self.cursorDirectDelivery, forKey: .cursorDirectDelivery)
        try c.encodeIfPresent(self.delegatedApprovalsFrom, forKey: .delegatedApprovalsFrom)
        try c.encodeIfPresent(self.detectedTools, forKey: .detectedTools)
        try c.encodeIfPresent(self.devinDirectDelivery, forKey: .devinDirectDelivery)
        try c.encodeIfPresent(self.directDelivery, forKey: .directDelivery)
        try c.encodeIfPresent(self.directDeliveryManaged, forKey: .directDeliveryManaged)
        try c.encodeIfPresent(self.grokLeader, forKey: .grokLeader)
        try c.encodeIfPresent(self.hermesAgent, forKey: .hermesAgent)
        try c.encodeIfPresent(self.historyRetentionDays, forKey: .historyRetentionDays)
        try c.encodeIfPresent(self.mobileClaudeHandoff, forKey: .mobileClaudeHandoff)
        try c.encodeIfPresent(self.mobileClaudeHandoffSupported, forKey: .mobileClaudeHandoffSupported)
        try c.encodeIfPresent(self.mobileNativeContinuation, forKey: .mobileNativeContinuation)
        try c.encodeIfPresent(self.mobileNativeContinuationSupported, forKey: .mobileNativeContinuationSupported)
        try c.encodeIfPresent(self.openclawGateway, forKey: .openclawGateway)
        try c.encodeIfPresent(self.openclawUnlimitedVersion, forKey: .openclawUnlimitedVersion)
        try c.encodeIfPresent(self.opencodeAutoActivate, forKey: .opencodeAutoActivate)
        try c.encodeIfPresent(self.opencodePlugin, forKey: .opencodePlugin)
        try c.encodeIfPresent(self.organizationPolicy, forKey: .organizationPolicy)
        try c.encodeIfPresent(self.piAutoActivate, forKey: .piAutoActivate)
        try c.encodeIfPresent(self.piExtension, forKey: .piExtension)
        try c.encodeIfPresent(self.questionEscalation, forKey: .questionEscalation)
        try c.encodeIfPresent(self.questionEscalationCoverage, forKey: .questionEscalationCoverage)
        try c.encodeIfPresent(self.questionEscalationInbox, forKey: .questionEscalationInbox)
        try c.encodeIfPresent(self.questionEscalationStatus, forKey: .questionEscalationStatus)
        try c.encodeIfPresent(self.sessionSendTokens, forKey: .sessionSendTokens)
        try c.encodeIfPresent(self.showRelayMessages, forKey: .showRelayMessages)
        try c.encodeIfPresent(self.spawnAccountMostUsageClaude, forKey: .spawnAccountMostUsageClaude)
        try c.encodeIfPresent(self.spawnAccountMostUsageCodex, forKey: .spawnAccountMostUsageCodex)
        try c.encodeIfPresent(self.spawnAllowTeammates, forKey: .spawnAllowTeammates)
        try c.encodeIfPresent(self.spawnBillingClaude, forKey: .spawnBillingClaude)
        try c.encodeIfPresent(self.spawnBillingCodex, forKey: .spawnBillingCodex)
        try c.encodeIfPresent(self.spawnDelegateApprovals, forKey: .spawnDelegateApprovals)
        try c.encodeIfPresent(self.spawnFullAccessClaude, forKey: .spawnFullAccessClaude)
        try c.encodeIfPresent(self.spawnFullAccessCodex, forKey: .spawnFullAccessCodex)
        try c.encodeIfPresent(self.spawnHarnesses, forKey: .spawnHarnesses)
        try c.encodeIfPresent(self.spawnLeaderApprovals, forKey: .spawnLeaderApprovals)
        try c.encodeIfPresent(self.spawnMaxAgents, forKey: .spawnMaxAgents)
        try c.encodeIfPresent(self.spawnNativeInput, forKey: .spawnNativeInput)
        try c.encodeIfPresent(self.spawnNodeName, forKey: .spawnNodeName)
        try c.encodeIfPresent(self.spawnRepositories, forKey: .spawnRepositories)
        try c.encodeIfPresent(self.spawnRequesterApprovals, forKey: .spawnRequesterApprovals)
        try c.encodeIfPresent(self.spawnShareUsage, forKey: .spawnShareUsage)
        try c.encodeIfPresent(self.teammateNativeInput, forKey: .teammateNativeInput)
        try c.encodeIfPresent(self.trustWorkspaceMembers, forKey: .trustWorkspaceMembers)
        try c.encodeIfPresent(self.trustedRelaySenders, forKey: .trustedRelaySenders)
        try c.encodeIfPresent(self.workspaceLeaders, forKey: .workspaceLeaders)
        try c.encodeIfPresent(self.workspaceMembers, forKey: .workspaceMembers)
    }
}

public struct SharingChanged: Codable, Equatable, Hashable, Sendable {
    /// Whether the switch to `sharing_mode` re-sends the whole local
    /// history to Agent Relay Cloud: it starts a new delivery from the
    /// beginning, which can take hours while new sessions wait behind it.
    public let replaysHistory: Bool
    public let sharingMode: SharingMode

    public init(replaysHistory: Bool = false, sharingMode: SharingMode) {
        self.replaysHistory = replaysHistory
        self.sharingMode = sharingMode
    }

    enum CodingKeys: String, CodingKey {
        case replaysHistory = "replays_history"
        case sharingMode = "sharing_mode"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.replaysHistory = try c.decodeIfPresent(Bool.self, forKey: .replaysHistory) ?? false
        self.sharingMode = try c.decode(SharingMode.self, forKey: .sharingMode)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.replaysHistory, forKey: .replaysHistory)
        try c.encode(self.sharingMode, forKey: .sharingMode)
    }
}

/// Which local sessions are uploaded.
public enum SharingMode: String, Codable, CaseIterable, Hashable, Sendable {
    case all
    case new
    case selected

    /// A value this build does not know reads as `selected`.
    public init(from decoder: Decoder) throws {
        self = SharingMode(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .selected
    }
}

public struct SharingParams: Codable, Equatable, Hashable, Sendable {
    public let mode: SharingMode
    /// The person was told that the switch re-sends the whole local history
    /// (`uploader.sharing.preview`'s `replays_history`) and agreed.
    /// `uploader.sharing.set` refuses such a switch without it; the preview
    /// ignores it.
    public let replayConfirmed: Bool

    public init(mode: SharingMode, replayConfirmed: Bool = false) {
        self.mode = mode
        self.replayConfirmed = replayConfirmed
    }

    enum CodingKeys: String, CodingKey {
        case mode
        case replayConfirmed = "replay_confirmed"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.mode = try c.decode(SharingMode.self, forKey: .mode)
        self.replayConfirmed = try c.decodeIfPresent(Bool.self, forKey: .replayConfirmed) ?? false
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.mode, forKey: .mode)
        try c.encode(self.replayConfirmed, forKey: .replayConfirmed)
    }
}

/// The `shutdown` topic: the connection closes after it.
public struct ShutdownNotice: Codable, Equatable, Hashable, Sendable {
    public init() {
    }
}

public enum SignInProvider: String, Codable, CaseIterable, Hashable, Sendable {
    case google
    case microsoft
}

/// `account.status`, `account.sign_in` and the `sign_in` topic: the account
/// plus the link waiting for the person, if any.
public struct SignInReport: Codable, Equatable, Hashable, Sendable {
    /// What the person can do about `error`.
    public let action: AccountAction?
    /// Last completed authentication check, milliseconds since the Unix epoch.
    public let authCheckedAt: Int64?
    public let authError: String?
    /// Live Cloud authentication and Relaycast verification, independently of uploader installation.
    public let authHealth: String?
    public let error: String?
    /// ISO-8601.
    public let expiresAt: String?
    /// Seconds between device-approval polls.
    public let interval: Int?
    /// Signed in, but this computer holds no Cloud session it may use: Cloud
    /// refused the kept one even after a refresh. Cloud calls answer
    /// `not_signed_in` until the person signs in again.
    public let needsSignIn: Bool?
    public let person: AccountPerson?
    /// What the attempt is doing: `checking_existing_login`,
    /// `reusing_existing_login`, `waiting_for_browser`,
    /// `waiting_for_device_approval`, `selecting_workspace`, `connecting_workspace`,
    /// `preparing_local_sessions`.
    public let phase: String?
    /// Local capture progress while sessions are prepared.
    public let progress: CaptureProgress?
    public let reusedLogin: Bool?
    public let siteUrl: String?
    public let state: SignInState
    public let userCode: String?
    public let verificationUrl: String?
    /// What the UI opens: the link with the code filled in.
    public let verificationUrlComplete: String?
    /// `sha256:<12 hex>` of the Claude Code on the web session this device
    /// sign-in's start named and Cloud took (`cloud_login::web_session_hash`),
    /// so a caller can tell whether it is its own session that may approve
    /// the code (`approve_relay_device`). Absent for every other sign-in;
    /// never the id itself.
    public let webSession: String?
    public let workspaceAvatarUrl: String?
    public let workspaceChoices: [WorkspaceChoice]?
    /// Distinct workspaces available to the signed-in person; absent on older Cloud versions.
    public let workspaceCount: Int?
    /// The Agent Relay (Cloud) workspace.
    public let workspaceId: String?
    public let workspaceName: String?

    public init(action: AccountAction? = nil, authCheckedAt: Int64? = nil, authError: String? = nil, authHealth: String? = nil, error: String? = nil, expiresAt: String? = nil, interval: Int? = nil, needsSignIn: Bool? = nil, person: AccountPerson? = nil, phase: String? = nil, progress: CaptureProgress? = nil, reusedLogin: Bool? = nil, siteUrl: String? = nil, state: SignInState, userCode: String? = nil, verificationUrl: String? = nil, verificationUrlComplete: String? = nil, webSession: String? = nil, workspaceAvatarUrl: String? = nil, workspaceChoices: [WorkspaceChoice]? = nil, workspaceCount: Int? = nil, workspaceId: String? = nil, workspaceName: String? = nil) {
        self.action = action
        self.authCheckedAt = authCheckedAt
        self.authError = authError
        self.authHealth = authHealth
        self.error = error
        self.expiresAt = expiresAt
        self.interval = interval
        self.needsSignIn = needsSignIn
        self.person = person
        self.phase = phase
        self.progress = progress
        self.reusedLogin = reusedLogin
        self.siteUrl = siteUrl
        self.state = state
        self.userCode = userCode
        self.verificationUrl = verificationUrl
        self.verificationUrlComplete = verificationUrlComplete
        self.webSession = webSession
        self.workspaceAvatarUrl = workspaceAvatarUrl
        self.workspaceChoices = workspaceChoices
        self.workspaceCount = workspaceCount
        self.workspaceId = workspaceId
        self.workspaceName = workspaceName
    }

    enum CodingKeys: String, CodingKey {
        case action
        case authCheckedAt = "auth_checked_at"
        case authError = "auth_error"
        case authHealth = "auth_health"
        case error
        case expiresAt = "expires_at"
        case interval
        case needsSignIn = "needs_sign_in"
        case person
        case phase
        case progress
        case reusedLogin = "reused_login"
        case siteUrl = "site_url"
        case state
        case userCode = "user_code"
        case verificationUrl = "verification_url"
        case verificationUrlComplete = "verification_url_complete"
        case webSession = "web_session"
        case workspaceAvatarUrl = "workspace_avatar_url"
        case workspaceChoices = "workspace_choices"
        case workspaceCount = "workspace_count"
        case workspaceId = "workspace_id"
        case workspaceName = "workspace_name"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.action = try c.decodeIfPresent(AccountAction.self, forKey: .action)
        self.authCheckedAt = try c.decodeIfPresent(Int64.self, forKey: .authCheckedAt)
        self.authError = try c.decodeIfPresent(String.self, forKey: .authError)
        self.authHealth = try c.decodeIfPresent(String.self, forKey: .authHealth)
        self.error = try c.decodeIfPresent(String.self, forKey: .error)
        self.expiresAt = try c.decodeIfPresent(String.self, forKey: .expiresAt)
        self.interval = try c.decodeIfPresent(Int.self, forKey: .interval)
        self.needsSignIn = try c.decodeIfPresent(Bool.self, forKey: .needsSignIn)
        self.person = try c.decodeIfPresent(AccountPerson.self, forKey: .person)
        self.phase = try c.decodeIfPresent(String.self, forKey: .phase)
        self.progress = try c.decodeIfPresent(CaptureProgress.self, forKey: .progress)
        self.reusedLogin = try c.decodeIfPresent(Bool.self, forKey: .reusedLogin)
        self.siteUrl = try c.decodeIfPresent(String.self, forKey: .siteUrl)
        self.state = try c.decode(SignInState.self, forKey: .state)
        self.userCode = try c.decodeIfPresent(String.self, forKey: .userCode)
        self.verificationUrl = try c.decodeIfPresent(String.self, forKey: .verificationUrl)
        self.verificationUrlComplete = try c.decodeIfPresent(String.self, forKey: .verificationUrlComplete)
        self.webSession = try c.decodeIfPresent(String.self, forKey: .webSession)
        self.workspaceAvatarUrl = try c.decodeIfPresent(String.self, forKey: .workspaceAvatarUrl)
        self.workspaceChoices = try c.decodeIfPresent([WorkspaceChoice].self, forKey: .workspaceChoices)
        self.workspaceCount = try c.decodeIfPresent(Int.self, forKey: .workspaceCount)
        self.workspaceId = try c.decodeIfPresent(String.self, forKey: .workspaceId)
        self.workspaceName = try c.decodeIfPresent(String.self, forKey: .workspaceName)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.action, forKey: .action)
        try c.encode(self.authCheckedAt, forKey: .authCheckedAt)
        try c.encode(self.authError, forKey: .authError)
        try c.encode(self.authHealth, forKey: .authHealth)
        try c.encode(self.error, forKey: .error)
        try c.encode(self.expiresAt, forKey: .expiresAt)
        try c.encode(self.interval, forKey: .interval)
        try c.encodeIfPresent(self.needsSignIn, forKey: .needsSignIn)
        try c.encode(self.person, forKey: .person)
        try c.encode(self.phase, forKey: .phase)
        try c.encode(self.progress, forKey: .progress)
        try c.encode(self.reusedLogin, forKey: .reusedLogin)
        try c.encode(self.siteUrl, forKey: .siteUrl)
        try c.encode(self.state, forKey: .state)
        try c.encode(self.userCode, forKey: .userCode)
        try c.encode(self.verificationUrl, forKey: .verificationUrl)
        try c.encode(self.verificationUrlComplete, forKey: .verificationUrlComplete)
        try c.encodeIfPresent(self.webSession, forKey: .webSession)
        try c.encode(self.workspaceAvatarUrl, forKey: .workspaceAvatarUrl)
        try c.encode(self.workspaceChoices, forKey: .workspaceChoices)
        try c.encode(self.workspaceCount, forKey: .workspaceCount)
        try c.encode(self.workspaceId, forKey: .workspaceId)
        try c.encode(self.workspaceName, forKey: .workspaceName)
    }
}

/// `account.sign_in`'s parameters. The sign-in is to the site the core was
/// built for (`AGENT_RELAY_SITE_URL`); nothing in the request chooses it.
public struct SignInRequest: Codable, Equatable, Hashable, Sendable {
    public let acknowledgeUninspectedSchedules: Bool
    /// The absolute path of the file holding the enrollment key: required
    /// with the `enrollment_key` flow and refused with any other. The core
    /// reads the file itself, so the key never travels in a request, and
    /// deletes it once Cloud accepts the key.
    public let enrollmentKeyFile: String?
    public let flow: Flow?
    /// The browser identity provider; absent preserves the default login
    /// flow. Read by a core built with an account (the desktop's browser
    /// sign-in); this core's own device sign-in ignores it.
    public let provider: SignInProvider?
    public let sharing: SharingMode
    /// The Claude Code on the web session this core runs in
    /// (`CLAUDE_CODE_REMOTE_SESSION_ID`, `cse_...`). A device sign-in names
    /// it, with `workspace`, when it starts, so that session may approve its
    /// own code (`approve_relay_device`); the report's `web_session` (the
    /// bound session's hash) says whether Cloud took it, and which session. One that is not well formed is left out.
    /// Other flows ignore it.
    public let webSessionId: String?
    public let workspace: String?

    public init(acknowledgeUninspectedSchedules: Bool = false, enrollmentKeyFile: String? = nil, flow: Flow? = nil, provider: SignInProvider? = nil, sharing: SharingMode, webSessionId: String? = nil, workspace: String? = nil) {
        self.acknowledgeUninspectedSchedules = acknowledgeUninspectedSchedules
        self.enrollmentKeyFile = enrollmentKeyFile
        self.flow = flow
        self.provider = provider
        self.sharing = sharing
        self.webSessionId = webSessionId
        self.workspace = workspace
    }

    enum CodingKeys: String, CodingKey {
        case acknowledgeUninspectedSchedules = "acknowledge_uninspected_schedules"
        case enrollmentKeyFile = "enrollment_key_file"
        case flow
        case provider
        case sharing
        case webSessionId = "web_session_id"
        case workspace
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.acknowledgeUninspectedSchedules = try c.decodeIfPresent(Bool.self, forKey: .acknowledgeUninspectedSchedules) ?? false
        self.enrollmentKeyFile = try c.decodeIfPresent(String.self, forKey: .enrollmentKeyFile)
        self.flow = try c.decodeIfPresent(Flow.self, forKey: .flow)
        self.provider = try c.decodeIfPresent(SignInProvider.self, forKey: .provider)
        self.sharing = try c.decode(SharingMode.self, forKey: .sharing)
        self.webSessionId = try c.decodeIfPresent(String.self, forKey: .webSessionId)
        self.workspace = try c.decodeIfPresent(String.self, forKey: .workspace)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.acknowledgeUninspectedSchedules, forKey: .acknowledgeUninspectedSchedules)
        try c.encodeIfPresent(self.enrollmentKeyFile, forKey: .enrollmentKeyFile)
        try c.encodeIfPresent(self.flow, forKey: .flow)
        try c.encodeIfPresent(self.provider, forKey: .provider)
        try c.encode(self.sharing, forKey: .sharing)
        try c.encodeIfPresent(self.webSessionId, forKey: .webSessionId)
        try c.encodeIfPresent(self.workspace, forKey: .workspace)
    }
}

/// Where the Agent Relay sign-in stands.
public enum SignInState: String, Codable, CaseIterable, Hashable, Sendable {
    case signedOut = "signed_out"
    case signedIn = "signed_in"
    /// Waiting for the person to approve in the browser.
    case pendingApproval = "pending_approval"
    /// Signed in to Cloud; connecting the workspace and preparing uploads.
    case preparing
    /// The person declined the device approval.
    case denied
    /// The approval (device or browser) ran out of time.
    case expired
    /// The last attempt failed; `error` says why.
    case error

    /// A value this build does not know reads as `error`.
    public init(from decoder: Decoder) throws {
        self = SignInState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .error
    }
}

/// Skip's reply about the page.
public struct SkipAnswer: Codable, Equatable, Hashable, Sendable {
    /// Up to three things Skip does in the app, each one the core checked.
    public let actions: [SkipAppAction]
    /// Markdown.
    public let message: String
    /// Up to three follow-up questions Skip suggests.
    public let suggestions: [String]

    public init(actions: [SkipAppAction], message: String, suggestions: [String]) {
        self.actions = actions
        self.message = message
        self.suggestions = suggestions
    }

    enum CodingKeys: String, CodingKey {
        case actions
        case message
        case suggestions
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.actions = try c.decode([SkipAppAction].self, forKey: .actions)
        self.message = try c.decode(String.self, forKey: .message)
        self.suggestions = try c.decode([String].self, forKey: .suggestions)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.actions, forKey: .actions)
        try c.encode(self.message, forKey: .message)
        try c.encode(self.suggestions, forKey: .suggestions)
    }
}

public struct SkipAppAction: Codable, Equatable, Hashable, Sendable {
    public let kind: SkipAppActionKind
    /// What the button says: Skip's words, else the app's.
    public let label: String?
    /// `collapsed`, `expanded` or `full_window`.
    public let layout: String?
    /// `general`, `tools`, `opening`, `relay`, `sharing`, `account`,
    /// `about` or `diagnostics`.
    public let pane: String?
    public let query: String?
    public let sessionId: String?
    public let show: Bool?

    public init(kind: SkipAppActionKind, label: String? = nil, layout: String? = nil, pane: String? = nil, query: String? = nil, sessionId: String? = nil, show: Bool? = nil) {
        self.kind = kind
        self.label = label
        self.layout = layout
        self.pane = pane
        self.query = query
        self.sessionId = sessionId
        self.show = show
    }

    enum CodingKeys: String, CodingKey {
        case kind
        case label
        case layout
        case pane
        case query
        case sessionId = "session_id"
        case show
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.kind = try c.decode(SkipAppActionKind.self, forKey: .kind)
        self.label = try c.decodeIfPresent(String.self, forKey: .label)
        self.layout = try c.decodeIfPresent(String.self, forKey: .layout)
        self.pane = try c.decodeIfPresent(String.self, forKey: .pane)
        self.query = try c.decodeIfPresent(String.self, forKey: .query)
        self.sessionId = try c.decodeIfPresent(String.self, forKey: .sessionId)
        self.show = try c.decodeIfPresent(Bool.self, forKey: .show)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.kind, forKey: .kind)
        try c.encode(self.label, forKey: .label)
        try c.encode(self.layout, forKey: .layout)
        try c.encode(self.pane, forKey: .pane)
        try c.encode(self.query, forKey: .query)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.show, forKey: .show)
    }
}

/// Something Skip can do in the app: navigation only, nothing that changes
/// data or sends anything.
public enum SkipAppActionKind: String, Codable, CaseIterable, Hashable, Sendable {
    /// The sessions list.
    case openSessions = "open_sessions"
    /// One session's transcript (`session_id`).
    case openSession = "open_session"
    /// The sessions list searched for `query`.
    case searchSessions = "search_sessions"
    /// A Settings pane (`pane`).
    case openSettings = "open_settings"
    /// The open session's details beside it (`show`).
    case sessionDetails = "session_details"
    /// The Skip panel collapsed, expanded or filling the window (`layout`).
    case panel

    /// A value this build does not know reads as `open_sessions`.
    public init(from decoder: Decoder) throws {
        self = SkipAppActionKind(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .openSessions
    }
}

public struct SkipAskCancelParams: Codable, Equatable, Hashable, Sendable {
    public let id: String

    public init(id: String) {
        self.id = id
    }

    enum CodingKeys: String, CodingKey {
        case id
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
    }
}

public struct SkipAskParams: Codable, Equatable, Hashable, Sendable {
    public let page: SkipPage
    /// The person's question, 1–2,000 characters; none asks for the page's
    /// summary.
    public let question: String?
    /// The question was spoken on a call: Skip answers in a sentence or two
    /// as it would say them, instead of a full panel answer.
    public let spoken: Bool
    /// Earlier turns about this page, oldest first; the summary is first.
    public let turns: [SkipTurn]

    public init(page: SkipPage, question: String? = nil, spoken: Bool = false, turns: [SkipTurn] = []) {
        self.page = page
        self.question = question
        self.spoken = spoken
        self.turns = turns
    }

    enum CodingKeys: String, CodingKey {
        case page
        case question
        case spoken
        case turns
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.page = try c.decode(SkipPage.self, forKey: .page)
        self.question = try c.decodeIfPresent(String.self, forKey: .question)
        self.spoken = try c.decodeIfPresent(Bool.self, forKey: .spoken) ?? false
        self.turns = try c.decodeIfPresent([SkipTurn].self, forKey: .turns) ?? []
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.page, forKey: .page)
        try c.encodeIfPresent(self.question, forKey: .question)
        try c.encode(self.spoken, forKey: .spoken)
        try c.encode(self.turns, forKey: .turns)
    }
}

/// The answer so far.
public struct SkipAskProgress: Codable, Equatable, Hashable, Sendable {
    /// The whole answer, once Skip is done; the question is then over.
    public let answer: SkipAnswer?
    /// Grows with each part of the answer; `text` changes only with it.
    public let seq: Int
    /// Everything Skip has written so far.
    public let text: String
    /// What Skip is looking up now, when it says.
    public let tool: String?

    public init(answer: SkipAnswer? = nil, seq: Int, text: String, tool: String? = nil) {
        self.answer = answer
        self.seq = seq
        self.text = text
        self.tool = tool
    }

    enum CodingKeys: String, CodingKey {
        case answer
        case seq
        case text
        case tool
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.answer = try c.decodeIfPresent(SkipAnswer.self, forKey: .answer)
        self.seq = try c.decode(Int.self, forKey: .seq)
        self.text = try c.decode(String.self, forKey: .text)
        self.tool = try c.decodeIfPresent(String.self, forKey: .tool)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.answer, forKey: .answer)
        try c.encode(self.seq, forKey: .seq)
        try c.encode(self.text, forKey: .text)
        try c.encode(self.tool, forKey: .tool)
    }
}

public struct SkipAskReadParams: Codable, Equatable, Hashable, Sendable {
    public let id: String
    /// The `seq` last read; 0 at first. The read waits, up to ten seconds,
    /// for more of the answer than that.
    public let seen: Int

    public init(id: String, seen: Int = 0) {
        self.id = id
        self.seen = seen
    }

    enum CodingKeys: String, CodingKey {
        case id
        case seen
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.seen = try c.decodeIfPresent(Int.self, forKey: .seen) ?? 0
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.seen, forKey: .seen)
    }
}

/// One question asked with its answer read as it is written
/// (`skip_panel.ask_read`).
public struct SkipAskStream: Codable, Equatable, Hashable, Sendable {
    public let id: String

    public init(id: String) {
        self.id = id
    }

    enum CodingKeys: String, CodingKey {
        case id
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
    }
}

/// Skip's one-paragraph view across projects.
public struct SkipBriefing: Codable, Equatable, Hashable, Sendable {
    public let headline: String
    public let moving: [String]
    public let ready: [String]
    public let stuck: [String]

    public init(headline: String, moving: [String], ready: [String], stuck: [String]) {
        self.headline = headline
        self.moving = moving
        self.ready = ready
        self.stuck = stuck
    }

    enum CodingKeys: String, CodingKey {
        case headline
        case moving
        case ready
        case stuck
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.headline = try c.decode(String.self, forKey: .headline)
        self.moving = try c.decode([String].self, forKey: .moving)
        self.ready = try c.decode([String].self, forKey: .ready)
        self.stuck = try c.decode([String].self, forKey: .stuck)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.headline, forKey: .headline)
        try c.encode(self.moving, forKey: .moving)
        try c.encode(self.ready, forKey: .ready)
        try c.encode(self.stuck, forKey: .stuck)
    }
}

public struct SkipEnabledParams: Codable, Equatable, Hashable, Sendable {
    public let enabled: Bool

    public init(enabled: Bool) {
        self.enabled = enabled
    }

    enum CodingKeys: String, CodingKey {
        case enabled
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.enabled = try c.decode(Bool.self, forKey: .enabled)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.enabled, forKey: .enabled)
    }
}

/// What the window shows, as the app describes it.
public struct SkipPage: Codable, Equatable, Hashable, Sendable {
    /// What is on it, as plain text: the listed sessions, or the latest
    /// part of the open transcript. At most 10,000 characters are used.
    public let text: String
    /// The page's name, such as "Sessions" or a session's title.
    public let title: String

    public init(text: String, title: String) {
        self.text = text
        self.title = title
    }

    enum CodingKeys: String, CodingKey {
        case text
        case title
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.text = try c.decode(String.self, forKey: .text)
        self.title = try c.decode(String.self, forKey: .title)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.text, forKey: .text)
        try c.encode(self.title, forKey: .title)
    }
}

/// Whether the panel is on, and what answers in it.
///
/// Skip answers on the person's own Claude Code or Codex, run here
/// headlessly. The app shows Skip only when `enabled` and `available` are
/// both true, `backend` is `local_provider` and `provider` is `claude` or
/// `codex`: an older core, which has none of these, leaves it hidden.
public struct SkipPanelState: Codable, Equatable, Hashable, Sendable {
    /// A provider is installed here and signed in, as its own command line
    /// reports without asking anything.
    public let available: Bool
    /// What answers: `local_provider`, the person's own command line here.
    public let backend: String?
    /// The setting (or `AGENT_RELAY_SKIP_CHAT`) is on and `available`.
    public let enabled: Bool
    /// `AGENT_RELAY_SKIP_CHAT` decides, so the setting cannot change it.
    public let enabledByEnvironment: Bool
    /// The provider Skip asks: `claude` or `codex`; none when neither is
    /// available.
    public let provider: String?

    public init(available: Bool = false, backend: String? = nil, enabled: Bool, enabledByEnvironment: Bool, provider: String? = nil) {
        self.available = available
        self.backend = backend
        self.enabled = enabled
        self.enabledByEnvironment = enabledByEnvironment
        self.provider = provider
    }

    enum CodingKeys: String, CodingKey {
        case available
        case backend
        case enabled
        case enabledByEnvironment = "enabled_by_environment"
        case provider
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.available = try c.decodeIfPresent(Bool.self, forKey: .available) ?? false
        self.backend = try c.decodeIfPresent(String.self, forKey: .backend)
        self.enabled = try c.decode(Bool.self, forKey: .enabled)
        self.enabledByEnvironment = try c.decode(Bool.self, forKey: .enabledByEnvironment)
        self.provider = try c.decodeIfPresent(String.self, forKey: .provider)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.available, forKey: .available)
        try c.encodeIfPresent(self.backend, forKey: .backend)
        try c.encode(self.enabled, forKey: .enabled)
        try c.encode(self.enabledByEnvironment, forKey: .enabledByEnvironment)
        try c.encodeIfPresent(self.provider, forKey: .provider)
    }
}

/// One earlier turn about the same page: Skip's summary or answer
/// (`assistant`) or the person's question (`user`).
public struct SkipTurn: Codable, Equatable, Hashable, Sendable {
    public let content: String
    public let role: String

    public init(content: String, role: String) {
        self.content = content
        self.role = role
    }

    enum CodingKeys: String, CodingKey {
        case content
        case role
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.content = try c.decode(String.self, forKey: .content)
        self.role = try c.decode(String.self, forKey: .role)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.content, forKey: .content)
        try c.encode(self.role, forKey: .role)
    }
}

/// A started call: Agent Relay Cloud's answer to the offer.
public struct SkipVoiceCall: Codable, Equatable, Hashable, Sendable {
    /// Seconds of calling left this month before this call.
    public let remainingSeconds: Double?
    /// The WebRTC answer (SDP).
    public let sdp: String
    /// The call's id, which its usage report names.
    public let sessionId: String

    public init(remainingSeconds: Double? = nil, sdp: String, sessionId: String) {
        self.remainingSeconds = remainingSeconds
        self.sdp = sdp
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case remainingSeconds = "remaining_seconds"
        case sdp
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.remainingSeconds = try c.decodeIfPresent(Double.self, forKey: .remainingSeconds)
        self.sdp = try c.decode(String.self, forKey: .sdp)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.remainingSeconds, forKey: .remainingSeconds)
        try c.encode(self.sdp, forKey: .sdp)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

public struct SkipVoiceStartParams: Codable, Equatable, Hashable, Sendable {
    /// What the call starts knowing: the page's summary and its questions
    /// and answers, oldest first. The latest 20 are sent, each cut to 2,000
    /// characters.
    public let history: [SkipTurn]
    /// The app's WebRTC offer (SDP), at most 64 KiB.
    public let sdp: String

    public init(history: [SkipTurn] = [], sdp: String) {
        self.history = history
        self.sdp = sdp
    }

    enum CodingKeys: String, CodingKey {
        case history
        case sdp
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.history = try c.decodeIfPresent([SkipTurn].self, forKey: .history) ?? []
        self.sdp = try c.decode(String.self, forKey: .sdp)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.history, forKey: .history)
        try c.encode(self.sdp, forKey: .sdp)
    }
}

/// Whether this app can call Skip by voice from the panel.
public struct SkipVoiceState: Codable, Equatable, Hashable, Sendable {
    /// A call through Agent Relay Cloud (`voice_start`) can start. Always
    /// false with Skip on the person's own provider.
    public let available: Bool
    /// `local_turns` while the panel is on and a provider is ready: the
    /// core can answer spoken questions (`skip_panel.ask_stream` with
    /// `spoken` set, read with `ask_read`, stopped with `ask_cancel` when
    /// the person talks over it). It says only that the core is ready, on
    /// every platform: the app still needs speech recognition and speech of
    /// its own, and an app without them (GTK and Windows today) does not
    /// offer spoken turns. None from an older core.
    public let mode: String?
    /// Why such a call is unavailable, in words for the person; none when it
    /// is available.
    public let reason: String?

    public init(available: Bool, mode: String? = nil, reason: String? = nil) {
        self.available = available
        self.mode = mode
        self.reason = reason
    }

    enum CodingKeys: String, CodingKey {
        case available
        case mode
        case reason
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.available = try c.decode(Bool.self, forKey: .available)
        self.mode = try c.decodeIfPresent(String.self, forKey: .mode)
        self.reason = try c.decodeIfPresent(String.self, forKey: .reason)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.available, forKey: .available)
        try c.encodeIfPresent(self.mode, forKey: .mode)
        try c.encode(self.reason, forKey: .reason)
    }
}

public struct SkipVoiceUsage: Codable, Equatable, Hashable, Sendable {
    public let remainingSeconds: Double?
    /// False when the report is kept to send again (Cloud could not be
    /// reached, or asked to retry).
    public let reported: Bool

    public init(remainingSeconds: Double? = nil, reported: Bool) {
        self.remainingSeconds = remainingSeconds
        self.reported = reported
    }

    enum CodingKeys: String, CodingKey {
        case remainingSeconds = "remaining_seconds"
        case reported
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.remainingSeconds = try c.decodeIfPresent(Double.self, forKey: .remainingSeconds)
        self.reported = try c.decode(Bool.self, forKey: .reported)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.remainingSeconds, forKey: .remainingSeconds)
        try c.encode(self.reported, forKey: .reported)
    }
}

/// The call's final length, reported once the app has closed its WebRTC
/// connection: the report ends the call at Agent Relay Cloud.
public struct SkipVoiceUsageParams: Codable, Equatable, Hashable, Sendable {
    public let seconds: Double
    public let sessionId: String

    public init(seconds: Double, sessionId: String) {
        self.seconds = seconds
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case seconds
        case sessionId = "session_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.seconds = try c.decode(Double.self, forKey: .seconds)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.seconds, forKey: .seconds)
        try c.encode(self.sessionId, forKey: .sessionId)
    }
}

/// What a session or project needs next, as Skip classified it.
public enum SkipWorkState: String, Codable, CaseIterable, Hashable, Sendable {
    case needsYou = "needs_you"
    case ready
    case working
    case idle
    case done

    /// A value this build does not know reads as `idle`.
    public init(from decoder: Decoder) throws {
        self = SkipWorkState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .idle
    }
}

/// The node's owner in Agent Relay, recorded from its token and the
/// signed-in person's session (`relay::spawn::claim`).
public struct SpawnClaim: Codable, Equatable, Hashable, Sendable {
    /// Why it is not claimed, when that is worth saying.
    public let note: String?
    public let state: SpawnClaimState

    public init(note: String? = nil, state: SpawnClaimState) {
        self.note = note
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case note
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.note = try c.decodeIfPresent(String.self, forKey: .note)
        self.state = try c.decode(SpawnClaimState.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.note, forKey: .note)
        try c.encode(self.state, forKey: .state)
    }
}

public enum SpawnClaimState: String, Codable, CaseIterable, Hashable, Sendable {
    /// Not asked yet.
    case pending
    /// Recorded as the signed-in person's node.
    case claimed
    /// Another account owns it: the node takes no spawns until that owner,
    /// or a workspace owner, releases it.
    case ownedByOther = "owned_by_other"
    /// No Agent Relay sign-in to claim it with; asked again after a
    /// sign-in.
    case signedOut = "signed_out"
    /// Agent Relay did not record it; asked again after a backoff.
    case failed

    /// A value this build does not know reads as `pending`.
    public init(from decoder: Decoder) throws {
        self = SpawnClaimState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .pending
    }
}

/// One login a spawn may run under: a Claude config folder
/// (`CLAUDE_CONFIG_DIR`) or a Codex home (`CODEX_HOME`).
public struct SpawnControlAccount: Codable, Equatable, Hashable, Sendable {
    /// The harness's default login, which a spawn without `account` uses.
    public let `default`: Bool
    /// The harness it is a login of (`claude`, `codex`).
    public let harness: String
    /// What a picker shows: the same bare name.
    public let label: String
    /// The folder's bare name under the node's home (`.claude-work`,
    /// `.claude` for the default), never a path with the home in it: the
    /// value of `SpawnInvokeParams::account`.
    public let path: String

    public init(`default`: Bool, harness: String, label: String, path: String) {
        self.default = `default`
        self.harness = harness
        self.label = label
        self.path = path
    }

    enum CodingKeys: String, CodingKey {
        case `default`
        case harness
        case label
        case path
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.default = try c.decode(Bool.self, forKey: .default)
        self.harness = try c.decode(String.self, forKey: .harness)
        self.label = try c.decode(String.self, forKey: .label)
        self.path = try c.decode(String.self, forKey: .path)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.default, forKey: .default)
        try c.encode(self.harness, forKey: .harness)
        try c.encode(self.label, forKey: .label)
        try c.encode(self.path, forKey: .path)
    }
}

public enum SpawnControlAction: String, Codable, CaseIterable, Hashable, Sendable {
    case spawn
    case release
}

public struct SpawnControlInvocation: Codable, Equatable, Hashable, Sendable {
    /// Set only from this core's same-workspace registration for this exact spawn invocation.
    public let agentId: String?
    /// A bounded machine code, never provider error text or arbitrary output.
    public let errorCode: String?
    public let id: String
    public let name: String?
    public let nodeId: String?
    public let ready: Bool
    /// True only when the provider reported the agent released: its output's
    /// `released` is exactly the JSON boolean `true`; it is never inferred
    /// from `status`. Added within bridge version 2, so older cores did not
    /// send it: a missing, `null` or non-boolean value reads as false. It is
    /// always written.
    public let released: Bool
    public let spawned: Bool
    public let status: String
    public let taskUnconfirmed: Bool

    public init(agentId: String? = nil, errorCode: String? = nil, id: String, name: String? = nil, nodeId: String? = nil, ready: Bool, released: Bool = false, spawned: Bool, status: String, taskUnconfirmed: Bool) {
        self.agentId = agentId
        self.errorCode = errorCode
        self.id = id
        self.name = name
        self.nodeId = nodeId
        self.ready = ready
        self.released = released
        self.spawned = spawned
        self.status = status
        self.taskUnconfirmed = taskUnconfirmed
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case errorCode = "error_code"
        case id
        case name
        case nodeId = "node_id"
        case ready
        case released
        case spawned
        case status
        case taskUnconfirmed = "task_unconfirmed"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decodeIfPresent(String.self, forKey: .agentId)
        self.errorCode = try c.decodeIfPresent(String.self, forKey: .errorCode)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decodeIfPresent(String.self, forKey: .name)
        self.nodeId = try c.decodeIfPresent(String.self, forKey: .nodeId)
        self.ready = try c.decode(Bool.self, forKey: .ready)
        self.released = (try? c.decodeIfPresent(Bool.self, forKey: .released)) ?? false
        self.spawned = try c.decode(Bool.self, forKey: .spawned)
        self.status = try c.decode(String.self, forKey: .status)
        self.taskUnconfirmed = try c.decode(Bool.self, forKey: .taskUnconfirmed)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.errorCode, forKey: .errorCode)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.nodeId, forKey: .nodeId)
        try c.encode(self.ready, forKey: .ready)
        try c.encode(self.released, forKey: .released)
        try c.encode(self.spawned, forKey: .spawned)
        try c.encode(self.status, forKey: .status)
        try c.encode(self.taskUnconfirmed, forKey: .taskUnconfirmed)
    }
}

public struct SpawnControlTarget: Codable, Equatable, Hashable, Sendable {
    /// The logins a spawn on this target may choose (`SpawnInvokeParams::account`):
    /// the config folders its owner shares, per harness, the default
    /// first. Empty for a node that offers no choice, an older node
    /// included.
    public let accounts: [SpawnControlAccount]
    public let activeAgents: Int
    /// The target's `spawn:<harness>` capabilities, and
    /// `relay:spawn-account:v1` when it reads a spawn's `account`.
    public let capabilities: [String]
    public let handlersLive: Bool
    public let id: String
    public let live: Bool
    public let maxAgents: Int
    public let name: String
    public let reservedAgents: Int
    public let stale: Bool

    public init(accounts: [SpawnControlAccount] = [], activeAgents: Int, capabilities: [String], handlersLive: Bool, id: String, live: Bool, maxAgents: Int, name: String, reservedAgents: Int, stale: Bool) {
        self.accounts = accounts
        self.activeAgents = activeAgents
        self.capabilities = capabilities
        self.handlersLive = handlersLive
        self.id = id
        self.live = live
        self.maxAgents = maxAgents
        self.name = name
        self.reservedAgents = reservedAgents
        self.stale = stale
    }

    enum CodingKeys: String, CodingKey {
        case accounts
        case activeAgents = "active_agents"
        case capabilities
        case handlersLive = "handlers_live"
        case id
        case live
        case maxAgents = "max_agents"
        case name
        case reservedAgents = "reserved_agents"
        case stale
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.accounts = try c.decodeIfPresent([SpawnControlAccount].self, forKey: .accounts) ?? []
        self.activeAgents = try c.decode(Int.self, forKey: .activeAgents)
        self.capabilities = try c.decode([String].self, forKey: .capabilities)
        self.handlersLive = try c.decode(Bool.self, forKey: .handlersLive)
        self.id = try c.decode(String.self, forKey: .id)
        self.live = try c.decode(Bool.self, forKey: .live)
        self.maxAgents = try c.decode(Int.self, forKey: .maxAgents)
        self.name = try c.decode(String.self, forKey: .name)
        self.reservedAgents = try c.decode(Int.self, forKey: .reservedAgents)
        self.stale = try c.decode(Bool.self, forKey: .stale)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.accounts, forKey: .accounts)
        try c.encode(self.activeAgents, forKey: .activeAgents)
        try c.encode(self.capabilities, forKey: .capabilities)
        try c.encode(self.handlersLive, forKey: .handlersLive)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.live, forKey: .live)
        try c.encode(self.maxAgents, forKey: .maxAgents)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.reservedAgents, forKey: .reservedAgents)
        try c.encode(self.stale, forKey: .stale)
    }
}

/// One harness's spawn settings. In `settings.get`, each one the harness
/// offers; in a change, each one to change.
public struct SpawnHarnessSettings: Codable, Equatable, Hashable, Sendable {
    /// How it is paid for, as advertised to requesters: `unspecified`,
    /// `subscription` or `api`.
    public let billing: String?
    /// Runs without the harness's own confinement (its sandbox or
    /// permission prompts).
    public let fullAccess: Bool?

    public init(billing: String? = nil, fullAccess: Bool? = nil) {
        self.billing = billing
        self.fullAccess = fullAccess
    }

    enum CodingKeys: String, CodingKey {
        case billing
        case fullAccess = "full_access"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.billing = try c.decodeIfPresent(String.self, forKey: .billing)
        self.fullAccess = try c.decodeIfPresent(Bool.self, forKey: .fullAccess)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.billing, forKey: .billing)
        try c.encodeIfPresent(self.fullAccess, forKey: .fullAccess)
    }
}

public struct SpawnInvocationParams: Codable, Equatable, Hashable, Sendable {
    public let action: SpawnControlAction
    /// The session registration that calls, on a connection that has not
    /// authenticated as a service caller: the session path, unchanged. A
    /// connection bound to a service caller acts as that caller and must
    /// not send it (`legacy_credential_refused`); a call without it on an
    /// unbound connection is refused `caller_unbound`.
    public let callerName: String?
    public let invocationId: String

    public init(action: SpawnControlAction, callerName: String? = nil, invocationId: String) {
        self.action = action
        self.callerName = callerName
        self.invocationId = invocationId
    }

    enum CodingKeys: String, CodingKey {
        case action
        case callerName = "caller_name"
        case invocationId = "invocation_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.action = try c.decode(SpawnControlAction.self, forKey: .action)
        self.callerName = try c.decodeIfPresent(String.self, forKey: .callerName)
        self.invocationId = try c.decode(String.self, forKey: .invocationId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.action, forKey: .action)
        try c.encodeIfPresent(self.callerName, forKey: .callerName)
        try c.encode(self.invocationId, forKey: .invocationId)
    }
}

public struct SpawnInvokeParams: Codable, Equatable, Hashable, Sendable {
    /// The login the agent runs under: one of the target's `accounts` for
    /// this harness, by its `path` (a bare folder name under the node's
    /// home, such as `.claude-work`), or an absolute folder path. The node
    /// cannot tell where a spawn came from, so it takes an absolute path from
    /// any caller, but only for a folder it watches and its owner shares,
    /// like a name. Anything else is refused. Omitted, the harness's default
    /// login, as before. The node refuses a folder its owner has not shared
    /// (`spawn_account_refused`); the target must list it, so an older node
    /// that would ignore it is never asked.
    public let account: String?
    /// The session registration that calls, on a connection that has not
    /// authenticated as a service caller: the session path, unchanged. A
    /// connection bound to a service caller acts as that caller and must
    /// not send it (`legacy_credential_refused`); a call without it on an
    /// unbound connection is refused `caller_unbound`.
    public let callerName: String?
    public let directory: String
    public let harness: String
    public let idempotencyKey: String
    public let name: String
    public let nodeId: String
    public let nodeName: String
    public let task: String
    /// The Relay task the agent works on (`relay_tasks.id`): up to 128
    /// letters, digits, `.`, `_`, `:` or `-`. Sent on with the spawn, kept
    /// with the agent and echoed in its answer, for the task tree. A
    /// session caller's own identity is sent as the spawn's `owner` with
    /// it; neither is ever read from these parameters. Omitted, no task.
    /// Service callers' strict spawns cannot carry it yet and are refused
    /// (`invalid_params`) when it is given.
    public let taskId: String?

    public init(account: String? = nil, callerName: String? = nil, directory: String, harness: String, idempotencyKey: String, name: String, nodeId: String, nodeName: String, task: String, taskId: String? = nil) {
        self.account = account
        self.callerName = callerName
        self.directory = directory
        self.harness = harness
        self.idempotencyKey = idempotencyKey
        self.name = name
        self.nodeId = nodeId
        self.nodeName = nodeName
        self.task = task
        self.taskId = taskId
    }

    enum CodingKeys: String, CodingKey {
        case account
        case callerName = "caller_name"
        case directory
        case harness
        case idempotencyKey = "idempotency_key"
        case name
        case nodeId = "node_id"
        case nodeName = "node_name"
        case task
        case taskId = "task_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.account = try c.decodeIfPresent(String.self, forKey: .account)
        self.callerName = try c.decodeIfPresent(String.self, forKey: .callerName)
        self.directory = try c.decode(String.self, forKey: .directory)
        self.harness = try c.decode(String.self, forKey: .harness)
        self.idempotencyKey = try c.decode(String.self, forKey: .idempotencyKey)
        self.name = try c.decode(String.self, forKey: .name)
        self.nodeId = try c.decode(String.self, forKey: .nodeId)
        self.nodeName = try c.decode(String.self, forKey: .nodeName)
        self.task = try c.decode(String.self, forKey: .task)
        self.taskId = try c.decodeIfPresent(String.self, forKey: .taskId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.account, forKey: .account)
        try c.encodeIfPresent(self.callerName, forKey: .callerName)
        try c.encode(self.directory, forKey: .directory)
        try c.encode(self.harness, forKey: .harness)
        try c.encode(self.idempotencyKey, forKey: .idempotencyKey)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.nodeId, forKey: .nodeId)
        try c.encode(self.nodeName, forKey: .nodeName)
        try c.encode(self.task, forKey: .task)
        try c.encodeIfPresent(self.taskId, forKey: .taskId)
    }
}

public struct SpawnReleaseParams: Codable, Equatable, Hashable, Sendable {
    /// The session registration that calls, on a connection that has not
    /// authenticated as a service caller: the session path, unchanged. A
    /// connection bound to a service caller acts as that caller and must
    /// not send it (`legacy_credential_refused`); a call without it on an
    /// unbound connection is refused `caller_unbound`.
    public let callerName: String?
    public let expectedAgentId: String
    public let idempotencyKey: String
    public let name: String
    public let nodeId: String
    public let nodeName: String

    public init(callerName: String? = nil, expectedAgentId: String, idempotencyKey: String, name: String, nodeId: String, nodeName: String) {
        self.callerName = callerName
        self.expectedAgentId = expectedAgentId
        self.idempotencyKey = idempotencyKey
        self.name = name
        self.nodeId = nodeId
        self.nodeName = nodeName
    }

    enum CodingKeys: String, CodingKey {
        case callerName = "caller_name"
        case expectedAgentId = "expected_agent_id"
        case idempotencyKey = "idempotency_key"
        case name
        case nodeId = "node_id"
        case nodeName = "node_name"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.callerName = try c.decodeIfPresent(String.self, forKey: .callerName)
        self.expectedAgentId = try c.decode(String.self, forKey: .expectedAgentId)
        self.idempotencyKey = try c.decode(String.self, forKey: .idempotencyKey)
        self.name = try c.decode(String.self, forKey: .name)
        self.nodeId = try c.decode(String.self, forKey: .nodeId)
        self.nodeName = try c.decode(String.self, forKey: .nodeName)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.callerName, forKey: .callerName)
        try c.encode(self.expectedAgentId, forKey: .expectedAgentId)
        try c.encode(self.idempotencyKey, forKey: .idempotencyKey)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.nodeId, forKey: .nodeId)
        try c.encode(self.nodeName, forKey: .nodeName)
    }
}

/// The spawn node's places. A place is held from the spawn until the agent
/// is released or its session is seen to have ended; an idle agent keeps
/// its place.
public struct SpawnSlots: Codable, Equatable, Hashable, Sendable {
    /// Places held by spawned agents, idle ones included.
    public let held: Int
    /// The most spawned agents this computer runs at once; 0 means no limit.
    public let max: Int
    /// Spawns starting now.
    public let reserved: Int

    public init(held: Int, max: Int, reserved: Int) {
        self.held = held
        self.max = max
        self.reserved = reserved
    }

    enum CodingKeys: String, CodingKey {
        case held
        case max
        case reserved
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.held = try c.decode(Int.self, forKey: .held)
        self.max = try c.decode(Int.self, forKey: .max)
        self.reserved = try c.decode(Int.self, forKey: .reserved)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.held, forKey: .held)
        try c.encode(self.max, forKey: .max)
        try c.encode(self.reserved, forKey: .reserved)
    }
}

/// Where this computer's spawn node stands.
public enum SpawnState: String, Codable, CaseIterable, Hashable, Sendable {
    case connecting
    /// Spawning is turned off, or this computer cannot spawn.
    case off
    /// Agent Relay offers this computer as a spawn target.
    case live
    /// Disconnected; trying again.
    case waiting

    /// A value this build does not know reads as `off`.
    public init(from decoder: Decoder) throws {
        self = SpawnState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .off
    }
}

/// This computer's spawn node.
public struct SpawnStatus: Codable, Equatable, Hashable, Sendable {
    /// Whether Agent Relay records the node as the signed-in person's.
    /// Absent in older cores and while spawning is off.
    public let claim: SpawnClaim?
    /// `true` when Agent Relay's Control refused this gate-only install's
    /// relay-node credential (`401` on its node bridge); `error` says so in
    /// words. The node stopped and does not try that credential again: the
    /// desktop forgets it, mints another and rediscovers the workspace.
    /// Absent otherwise.
    public let credentialRefused: Bool?
    /// Why it is not live.
    public let error: String?
    /// Every harness this core knows, in order: what Settings shows for
    /// each one it offers (`harnesses`). Absent in older cores.
    public let harnessDescriptors: [HarnessDescriptor]?
    /// The harnesses it offers, such as `codex` and `claude`.
    public let harnesses: [String]
    /// Why the node is not under the name chosen in Settings
    /// (`spawn_node_name`): another node holds it, or renaming is not
    /// available on this install. The node keeps `node_name`. Absent
    /// otherwise, and in older cores.
    public let nameNote: String?
    /// The name Agent Relay lists as the spawn target; spawned agents are
    /// addressed `name@<node name>`.
    public let nodeName: String?
    /// Agent Relay refused to enroll this computer because the plan's
    /// device cap is reached; `error` says so in words. Absent otherwise.
    public let planLimit: PlanLimitExceeded?
    /// How many spawned agents it takes and how many places are taken.
    /// Absent in older cores and while spawning is off.
    public let slots: SpawnSlots?
    public let state: SpawnState

    public init(claim: SpawnClaim? = nil, credentialRefused: Bool? = nil, error: String? = nil, harnessDescriptors: [HarnessDescriptor]? = nil, harnesses: [String], nameNote: String? = nil, nodeName: String? = nil, planLimit: PlanLimitExceeded? = nil, slots: SpawnSlots? = nil, state: SpawnState) {
        self.claim = claim
        self.credentialRefused = credentialRefused
        self.error = error
        self.harnessDescriptors = harnessDescriptors
        self.harnesses = harnesses
        self.nameNote = nameNote
        self.nodeName = nodeName
        self.planLimit = planLimit
        self.slots = slots
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case claim
        case credentialRefused = "credential_refused"
        case error
        case harnessDescriptors = "harness_descriptors"
        case harnesses
        case nameNote = "name_note"
        case nodeName = "node_name"
        case planLimit = "plan_limit"
        case slots
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.claim = try c.decodeIfPresent(SpawnClaim.self, forKey: .claim)
        self.credentialRefused = try c.decodeIfPresent(Bool.self, forKey: .credentialRefused)
        self.error = try c.decodeIfPresent(String.self, forKey: .error)
        self.harnessDescriptors = try c.decodeIfPresent([HarnessDescriptor].self, forKey: .harnessDescriptors)
        self.harnesses = try c.decode([String].self, forKey: .harnesses)
        self.nameNote = try c.decodeIfPresent(String.self, forKey: .nameNote)
        self.nodeName = try c.decodeIfPresent(String.self, forKey: .nodeName)
        self.planLimit = try c.decodeIfPresent(PlanLimitExceeded.self, forKey: .planLimit)
        self.slots = try c.decodeIfPresent(SpawnSlots.self, forKey: .slots)
        self.state = try c.decode(SpawnState.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.claim, forKey: .claim)
        try c.encodeIfPresent(self.credentialRefused, forKey: .credentialRefused)
        try c.encode(self.error, forKey: .error)
        try c.encodeIfPresent(self.harnessDescriptors, forKey: .harnessDescriptors)
        try c.encode(self.harnesses, forKey: .harnesses)
        try c.encodeIfPresent(self.nameNote, forKey: .nameNote)
        try c.encode(self.nodeName, forKey: .nodeName)
        try c.encodeIfPresent(self.planLimit, forKey: .planLimit)
        try c.encodeIfPresent(self.slots, forKey: .slots)
        try c.encode(self.state, forKey: .state)
    }
}

public struct SpawnTargets: Codable, Equatable, Hashable, Sendable {
    public let targets: [SpawnControlTarget]

    public init(targets: [SpawnControlTarget]) {
        self.targets = targets
    }

    enum CodingKeys: String, CodingKey {
        case targets
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.targets = try c.decode([SpawnControlTarget].self, forKey: .targets)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.targets, forKey: .targets)
    }
}

/// The lifecycle of an agent this computer spawned. Each piece of evidence
/// is timestamped and reads `unknown` once it is too old.
public struct SpawnedAgentState: Codable, Equatable, Hashable, Sendable {
    /// The login it runs under, by its folder's name (`.claude-2`), when
    /// the spawn named one or the host chose one; absent for the default
    /// login nobody chose.
    public let account: String?
    /// `codex` or `claude`.
    public let harness: String
    /// It holds one of the node's places.
    public let holdsSlot: Bool
    public let node: NodeEvidence
    /// The agent that spawned it, for showing who owns which agents: the
    /// spawn's recorded orchestrator, else its vouched requester. Provenance
    /// only; it grants nothing. Absent when neither is known and in older
    /// cores.
    public let orchestrator: SpawnedBy?
    public let process: ProcessEvidence
    /// The Relay task the spawn works on (`relay_tasks.id`), when the spawn
    /// named one.
    public let taskId: String?
    /// Set once its session ended without being released.
    public let unfinished: UnfinishedWork?
    public let work: WorkEvidence

    public init(account: String? = nil, harness: String, holdsSlot: Bool, node: NodeEvidence, orchestrator: SpawnedBy? = nil, process: ProcessEvidence, taskId: String? = nil, unfinished: UnfinishedWork? = nil, work: WorkEvidence) {
        self.account = account
        self.harness = harness
        self.holdsSlot = holdsSlot
        self.node = node
        self.orchestrator = orchestrator
        self.process = process
        self.taskId = taskId
        self.unfinished = unfinished
        self.work = work
    }

    enum CodingKeys: String, CodingKey {
        case account
        case harness
        case holdsSlot = "holds_slot"
        case node
        case orchestrator
        case process
        case taskId = "task_id"
        case unfinished
        case work
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.account = try c.decodeIfPresent(String.self, forKey: .account)
        self.harness = try c.decode(String.self, forKey: .harness)
        self.holdsSlot = try c.decode(Bool.self, forKey: .holdsSlot)
        self.node = try c.decode(NodeEvidence.self, forKey: .node)
        self.orchestrator = try c.decodeIfPresent(SpawnedBy.self, forKey: .orchestrator)
        self.process = try c.decode(ProcessEvidence.self, forKey: .process)
        self.taskId = try c.decodeIfPresent(String.self, forKey: .taskId)
        self.unfinished = try c.decodeIfPresent(UnfinishedWork.self, forKey: .unfinished)
        self.work = try c.decode(WorkEvidence.self, forKey: .work)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.account, forKey: .account)
        try c.encode(self.harness, forKey: .harness)
        try c.encode(self.holdsSlot, forKey: .holdsSlot)
        try c.encode(self.node, forKey: .node)
        try c.encode(self.orchestrator, forKey: .orchestrator)
        try c.encode(self.process, forKey: .process)
        try c.encode(self.taskId, forKey: .taskId)
        try c.encode(self.unfinished, forKey: .unfinished)
        try c.encode(self.work, forKey: .work)
    }
}

/// Who spawned an agent, as its row shows it.
public struct SpawnedBy: Codable, Equatable, Hashable, Sendable {
    /// Its immutable Relaycast id, when known.
    public let agentId: String?
    public let name: String?
    /// Relaycast's own record of the spawn names this agent as its requester
    /// or launcher. A claim the node could not check is `false`.
    public let verified: Bool

    public init(agentId: String? = nil, name: String? = nil, verified: Bool) {
        self.agentId = agentId
        self.name = name
        self.verified = verified
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case name
        case verified
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decodeIfPresent(String.self, forKey: .agentId)
        self.name = try c.decodeIfPresent(String.self, forKey: .name)
        self.verified = try c.decode(Bool.self, forKey: .verified)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.verified, forKey: .verified)
    }
}

/// The upload state a person is shown: `not_running`, `paused`,
/// `needs_attention`, `conflict`, `offline`, `preparing`, `uploading` or
/// `up_to_date`.
public enum Stage: String, Codable, CaseIterable, Hashable, Sendable {
    case notRunning = "not_running"
    case paused
    case needsAttention = "needs_attention"
    case conflict
    case offline
    case preparing
    case uploading
    case upToDate = "up_to_date"

    /// A value this build does not know reads as `offline`.
    public init(from decoder: Decoder) throws {
        self = Stage(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .offline
    }
}

/// The one snapshot the UI renders: `status.get`, `subscribe`, and the
/// `status` topic.
public struct Status: Codable, Equatable, Hashable, Sendable {
    /// The Agent Relay sign-in and the uploader's connection.
    public let account: AccountStatus
    public let agents: AgentsStatus
    public let daemon: DaemonInfo
    public let machine: MachineInfo
    /// Push channel per registered agent name.
    public let push: [String: PushState]
    public let revision: Int
    /// This computer's spawn node: whether Agent Relay can start agents
    /// here. Absent in older cores.
    public let spawn: SpawnStatus?
    public let workspace: WorkspaceStatus

    public init(account: AccountStatus, agents: AgentsStatus, daemon: DaemonInfo, machine: MachineInfo, push: [String: PushState], revision: Int, spawn: SpawnStatus? = nil, workspace: WorkspaceStatus) {
        self.account = account
        self.agents = agents
        self.daemon = daemon
        self.machine = machine
        self.push = push
        self.revision = revision
        self.spawn = spawn
        self.workspace = workspace
    }

    enum CodingKeys: String, CodingKey {
        case account
        case agents
        case daemon
        case machine
        case push
        case revision
        case spawn
        case workspace
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.account = try c.decode(AccountStatus.self, forKey: .account)
        self.agents = try c.decode(AgentsStatus.self, forKey: .agents)
        self.daemon = try c.decode(DaemonInfo.self, forKey: .daemon)
        self.machine = try c.decode(MachineInfo.self, forKey: .machine)
        self.push = try c.decode([String: PushState].self, forKey: .push)
        self.revision = try c.decode(Int.self, forKey: .revision)
        self.spawn = try c.decodeIfPresent(SpawnStatus.self, forKey: .spawn)
        self.workspace = try c.decode(WorkspaceStatus.self, forKey: .workspace)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.account, forKey: .account)
        try c.encode(self.agents, forKey: .agents)
        try c.encode(self.daemon, forKey: .daemon)
        try c.encode(self.machine, forKey: .machine)
        try c.encode(self.push, forKey: .push)
        try c.encode(self.revision, forKey: .revision)
        try c.encodeIfPresent(self.spawn, forKey: .spawn)
        try c.encode(self.workspace, forKey: .workspace)
    }
}

public struct Stopping: Codable, Equatable, Hashable, Sendable {
    public let stopping: Bool

    public init(stopping: Bool) {
        self.stopping = stopping
    }

    enum CodingKeys: String, CodingKey {
        case stopping
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.stopping = try c.decode(Bool.self, forKey: .stopping)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.stopping, forKey: .stopping)
    }
}

public struct Subscribed: Codable, Equatable, Hashable, Sendable {
    /// The snapshot to render now; later `status` events carry a higher
    /// revision.
    public let status: Status
    /// Every topic the connection is now subscribed to.
    public let topics: [Topic]

    public init(status: Status, topics: [Topic]) {
        self.status = status
        self.topics = topics
    }

    enum CodingKeys: String, CodingKey {
        case status
        case topics
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.status = try c.decode(Status.self, forKey: .status)
        self.topics = try c.decode([Topic].self, forKey: .topics)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.status, forKey: .status)
        try c.encode(self.topics, forKey: .topics)
    }
}

/// `agents.take_over`'s parameters.
public struct TakeOverParams: Codable, Equatable, Hashable, Sendable {
    /// Stop it now, in the middle of a turn if one runs; without it the core
    /// waits for the turn to end first. A second call with `interrupt` while
    /// one waits makes that one stop it at once.
    public let interrupt: Bool
    public let name: String

    public init(interrupt: Bool = false, name: String) {
        self.interrupt = interrupt
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case interrupt
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.interrupt = try c.decodeIfPresent(Bool.self, forKey: .interrupt) ?? false
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.interrupt, forKey: .interrupt)
        try c.encode(self.name, forKey: .name)
    }
}

/// `agents.take_over`'s result: its headless process has stopped, and its
/// session is the person's to resume.
public struct TakenOver: Codable, Equatable, Hashable, Sendable {
    /// The folder the session ran in, to resume it there; `None` when it is
    /// not known.
    public let directory: String?
    /// A turn was running and was interrupted.
    public let interrupted: Bool
    public let name: String
    /// Its session, which resuming continues under the same id.
    public let target: Target

    public init(directory: String? = nil, interrupted: Bool, name: String, target: Target) {
        self.directory = directory
        self.interrupted = interrupted
        self.name = name
        self.target = target
    }

    enum CodingKeys: String, CodingKey {
        case directory
        case interrupted
        case name
        case target
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.directory = try c.decodeIfPresent(String.self, forKey: .directory)
        self.interrupted = try c.decode(Bool.self, forKey: .interrupted)
        self.name = try c.decode(String.self, forKey: .name)
        self.target = try c.decode(Target.self, forKey: .target)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.directory, forKey: .directory)
        try c.encode(self.interrupted, forKey: .interrupted)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.target, forKey: .target)
    }
}

/// One local session a message can be injected into. `id` is the session's
/// own id, never a title, so a message cannot land in whichever session
/// happens to share a name.
public struct Target: Codable, Equatable, Hashable, Sendable {
    public let id: String
    public let kind: SessionKind

    public init(id: String, kind: SessionKind) {
        self.id = id
        self.kind = kind
    }

    enum CodingKeys: String, CodingKey {
        case id
        case kind
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.kind = try c.decode(SessionKind.self, forKey: .kind)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.kind, forKey: .kind)
    }
}

/// Who a task reports to: its orchestrator.
public struct TaskTreeAgent: Codable, Equatable, Hashable, Sendable {
    public let agentId: String?
    public let agentName: String?

    public init(agentId: String? = nil, agentName: String? = nil) {
        self.agentId = agentId
        self.agentName = agentName
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case agentName = "agent_name"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decodeIfPresent(String.self, forKey: .agentId)
        self.agentName = try c.decodeIfPresent(String.self, forKey: .agentName)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.agentName, forKey: .agentName)
    }
}

/// `tasks.tree`'s result: every page of one traversal, merged, or why there
/// is none.
public struct TaskTreeAnswer: Codable, Equatable, Hashable, Sendable {
    /// One entry per orchestrator with active work: the agent that spawned
    /// the agents working its tasks, in the control plane's order.
    public let managers: [TaskTreeManager]
    public let outcome: TaskTreeOutcome
    /// The control plane's own words when the outcome is not `ok`.
    public let reason: String?
    /// Task trees whose root is done.
    public let settled: [TaskTreeNode]
    /// Where the tree came from: `workspace` (the control plane's task
    /// tree) or `local` (agents spawned on this computer, grouped by the
    /// agent that spawned them, while the workspace's tree is not
    /// available or cannot show who spawned whom).
    public let source: String?
    /// Active task trees whose orchestrator is unknown or hidden from this
    /// person.
    public let unmanaged: [TaskTreeNode]
    /// `checked` when agents hidden from this person were removed, or
    /// `unavailable` when the check could not run and every agent tied to a
    /// session was removed. Absent unless the outcome is `ok`.
    public let visibility: String?

    public init(managers: [TaskTreeManager], outcome: TaskTreeOutcome, reason: String? = nil, settled: [TaskTreeNode], source: String? = nil, unmanaged: [TaskTreeNode], visibility: String? = nil) {
        self.managers = managers
        self.outcome = outcome
        self.reason = reason
        self.settled = settled
        self.source = source
        self.unmanaged = unmanaged
        self.visibility = visibility
    }

    enum CodingKeys: String, CodingKey {
        case managers
        case outcome
        case reason
        case settled
        case source
        case unmanaged
        case visibility
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.managers = try c.decode([TaskTreeManager].self, forKey: .managers)
        self.outcome = try c.decode(TaskTreeOutcome.self, forKey: .outcome)
        self.reason = try c.decodeIfPresent(String.self, forKey: .reason)
        self.settled = try c.decode([TaskTreeNode].self, forKey: .settled)
        self.source = try c.decodeIfPresent(String.self, forKey: .source)
        self.unmanaged = try c.decode([TaskTreeNode].self, forKey: .unmanaged)
        self.visibility = try c.decodeIfPresent(String.self, forKey: .visibility)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.managers, forKey: .managers)
        try c.encode(self.outcome, forKey: .outcome)
        try c.encode(self.reason, forKey: .reason)
        try c.encode(self.settled, forKey: .settled)
        try c.encode(self.source, forKey: .source)
        try c.encode(self.unmanaged, forKey: .unmanaged)
        try c.encode(self.visibility, forKey: .visibility)
    }
}

/// An orchestrator and the task trees it manages.
public struct TaskTreeManager: Codable, Equatable, Hashable, Sendable {
    /// Its immutable Relaycast id.
    public let agentId: String
    public let agentName: String
    /// Its Relaycast roster kind (`agent`, …), when the roster names it.
    public let kind: String?
    /// Whether it is online now; absent when unknown.
    public let online: Bool?
    public let tasks: [TaskTreeNode]

    public init(agentId: String, agentName: String, kind: String? = nil, online: Bool? = nil, tasks: [TaskTreeNode] = []) {
        self.agentId = agentId
        self.agentName = agentName
        self.kind = kind
        self.online = online
        self.tasks = tasks
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case agentName = "agent_name"
        case kind
        case online
        case tasks
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decode(String.self, forKey: .agentId)
        self.agentName = try c.decode(String.self, forKey: .agentName)
        self.kind = try c.decodeIfPresent(String.self, forKey: .kind)
        self.online = try c.decodeIfPresent(Bool.self, forKey: .online)
        self.tasks = try c.decodeIfPresent([TaskTreeNode].self, forKey: .tasks) ?? []
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.agentName, forKey: .agentName)
        try c.encode(self.kind, forKey: .kind)
        try c.encode(self.online, forKey: .online)
        try c.encode(self.tasks, forKey: .tasks)
    }
}

/// One Relay task, the agent working it and its sub-tasks.
public struct TaskTreeNode: Codable, Equatable, Hashable, Sendable {
    public let children: [TaskTreeNode]
    /// `pending`, `passing`, `failing` or `unknown`.
    public let ciState: String?
    /// From `started_at` to completion, or to when the answer was made.
    public let elapsedMs: Int64?
    public let id: String
    /// The owner's Relay address, when known.
    public let ownerAddress: String?
    /// The agent working the task, by immutable id and name; absent when
    /// unassigned or hidden from this person.
    public let ownerAgentId: String?
    public let ownerAgentName: String?
    public let parentTaskId: String?
    /// `open`, `draft`, `merged` or `closed`.
    public let prState: String?
    public let prUrl: String?
    /// `on_track`, `due_soon`, `overdue`, `stalled`, `dropped`,
    /// `blocked_on_decision`, `completed` or `unknown`.
    public let reconcileState: String?
    public let reportsTo: TaskTreeAgent?
    public let sessionId: String?
    public let sessionSource: String?
    /// The owner's launch: `reserved`, `accepted`, `ready`, `failed`,
    /// `releasing`, `released` or `unknown`.
    public let spawnState: String?
    /// ISO-8601.
    public let startedAt: String?
    /// `todo`, `in_progress` or `settled`.
    public let status: String
    public let title: String
    /// ISO-8601.
    public let updatedAt: String?

    public init(children: [TaskTreeNode] = [], ciState: String? = nil, elapsedMs: Int64? = nil, id: String, ownerAddress: String? = nil, ownerAgentId: String? = nil, ownerAgentName: String? = nil, parentTaskId: String? = nil, prState: String? = nil, prUrl: String? = nil, reconcileState: String? = nil, reportsTo: TaskTreeAgent? = nil, sessionId: String? = nil, sessionSource: String? = nil, spawnState: String? = nil, startedAt: String? = nil, status: String = "", title: String, updatedAt: String? = nil) {
        self.children = children
        self.ciState = ciState
        self.elapsedMs = elapsedMs
        self.id = id
        self.ownerAddress = ownerAddress
        self.ownerAgentId = ownerAgentId
        self.ownerAgentName = ownerAgentName
        self.parentTaskId = parentTaskId
        self.prState = prState
        self.prUrl = prUrl
        self.reconcileState = reconcileState
        self.reportsTo = reportsTo
        self.sessionId = sessionId
        self.sessionSource = sessionSource
        self.spawnState = spawnState
        self.startedAt = startedAt
        self.status = status
        self.title = title
        self.updatedAt = updatedAt
    }

    enum CodingKeys: String, CodingKey {
        case children
        case ciState = "ci_state"
        case elapsedMs = "elapsed_ms"
        case id
        case ownerAddress = "owner_address"
        case ownerAgentId = "owner_agent_id"
        case ownerAgentName = "owner_agent_name"
        case parentTaskId = "parent_task_id"
        case prState = "pr_state"
        case prUrl = "pr_url"
        case reconcileState = "reconcile_state"
        case reportsTo = "reports_to"
        case sessionId = "session_id"
        case sessionSource = "session_source"
        case spawnState = "spawn_state"
        case startedAt = "started_at"
        case status
        case title
        case updatedAt = "updated_at"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.children = try c.decodeIfPresent([TaskTreeNode].self, forKey: .children) ?? []
        self.ciState = try c.decodeIfPresent(String.self, forKey: .ciState)
        self.elapsedMs = try c.decodeIfPresent(Int64.self, forKey: .elapsedMs)
        self.id = try c.decode(String.self, forKey: .id)
        self.ownerAddress = try c.decodeIfPresent(String.self, forKey: .ownerAddress)
        self.ownerAgentId = try c.decodeIfPresent(String.self, forKey: .ownerAgentId)
        self.ownerAgentName = try c.decodeIfPresent(String.self, forKey: .ownerAgentName)
        self.parentTaskId = try c.decodeIfPresent(String.self, forKey: .parentTaskId)
        self.prState = try c.decodeIfPresent(String.self, forKey: .prState)
        self.prUrl = try c.decodeIfPresent(String.self, forKey: .prUrl)
        self.reconcileState = try c.decodeIfPresent(String.self, forKey: .reconcileState)
        self.reportsTo = try c.decodeIfPresent(TaskTreeAgent.self, forKey: .reportsTo)
        self.sessionId = try c.decodeIfPresent(String.self, forKey: .sessionId)
        self.sessionSource = try c.decodeIfPresent(String.self, forKey: .sessionSource)
        self.spawnState = try c.decodeIfPresent(String.self, forKey: .spawnState)
        self.startedAt = try c.decodeIfPresent(String.self, forKey: .startedAt)
        self.status = try c.decodeIfPresent(String.self, forKey: .status) ?? ""
        self.title = try c.decode(String.self, forKey: .title)
        self.updatedAt = try c.decodeIfPresent(String.self, forKey: .updatedAt)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.children, forKey: .children)
        try c.encode(self.ciState, forKey: .ciState)
        try c.encode(self.elapsedMs, forKey: .elapsedMs)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.ownerAddress, forKey: .ownerAddress)
        try c.encode(self.ownerAgentId, forKey: .ownerAgentId)
        try c.encode(self.ownerAgentName, forKey: .ownerAgentName)
        try c.encode(self.parentTaskId, forKey: .parentTaskId)
        try c.encode(self.prState, forKey: .prState)
        try c.encode(self.prUrl, forKey: .prUrl)
        try c.encode(self.reconcileState, forKey: .reconcileState)
        try c.encode(self.reportsTo, forKey: .reportsTo)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.sessionSource, forKey: .sessionSource)
        try c.encode(self.spawnState, forKey: .spawnState)
        try c.encode(self.startedAt, forKey: .startedAt)
        try c.encode(self.status, forKey: .status)
        try c.encode(self.title, forKey: .title)
        try c.encode(self.updatedAt, forKey: .updatedAt)
    }
}

/// Whether the tree could be read for this person.
public enum TaskTreeOutcome: String, Codable, CaseIterable, Hashable, Sendable {
    case ok
    /// Not served here: no route (an older control plane), switched off, or
    /// the traversal could not be completed.
    case unavailable
    /// Refused for this person or workspace.
    case denied

    /// A value this build does not know reads as `unavailable`.
    public init(from decoder: Decoder) throws {
        self = TaskTreeOutcome(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unavailable
    }
}

/// One operation to record: `telemetry.record`'s parameters. Only these
/// codes and numbers are ever sent.
public struct TelemetryEvent: Codable, Equatable, Hashable, Sendable {
    public let agentKind: SessionKind?
    public let alreadyRegistered: Bool?
    public let count: Int64?
    public let failure: TelemetryFailure?
    public let isReply: Bool?
    public let mode: SharingMode?
    public let operation: TelemetryOperation
    public let outcome: TelemetryOutcome
    public let surface: TelemetrySurface?

    public init(agentKind: SessionKind? = nil, alreadyRegistered: Bool? = nil, count: Int64? = nil, failure: TelemetryFailure? = nil, isReply: Bool? = nil, mode: SharingMode? = nil, operation: TelemetryOperation, outcome: TelemetryOutcome, surface: TelemetrySurface? = nil) {
        self.agentKind = agentKind
        self.alreadyRegistered = alreadyRegistered
        self.count = count
        self.failure = failure
        self.isReply = isReply
        self.mode = mode
        self.operation = operation
        self.outcome = outcome
        self.surface = surface
    }

    enum CodingKeys: String, CodingKey {
        case agentKind = "agent_kind"
        case alreadyRegistered = "already_registered"
        case count
        case failure
        case isReply = "is_reply"
        case mode
        case operation
        case outcome
        case surface
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentKind = try c.decodeIfPresent(SessionKind.self, forKey: .agentKind)
        self.alreadyRegistered = try c.decodeIfPresent(Bool.self, forKey: .alreadyRegistered)
        self.count = try c.decodeIfPresent(Int64.self, forKey: .count)
        self.failure = try c.decodeIfPresent(TelemetryFailure.self, forKey: .failure)
        self.isReply = try c.decodeIfPresent(Bool.self, forKey: .isReply)
        self.mode = try c.decodeIfPresent(SharingMode.self, forKey: .mode)
        self.operation = try c.decode(TelemetryOperation.self, forKey: .operation)
        self.outcome = try c.decode(TelemetryOutcome.self, forKey: .outcome)
        self.surface = try c.decodeIfPresent(TelemetrySurface.self, forKey: .surface)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.agentKind, forKey: .agentKind)
        try c.encodeIfPresent(self.alreadyRegistered, forKey: .alreadyRegistered)
        try c.encodeIfPresent(self.count, forKey: .count)
        try c.encodeIfPresent(self.failure, forKey: .failure)
        try c.encodeIfPresent(self.isReply, forKey: .isReply)
        try c.encodeIfPresent(self.mode, forKey: .mode)
        try c.encode(self.operation, forKey: .operation)
        try c.encode(self.outcome, forKey: .outcome)
        try c.encodeIfPresent(self.surface, forKey: .surface)
    }
}

/// Why an operation failed, as a code; never the error's text.
public enum TelemetryFailure: String, Codable, CaseIterable, Hashable, Sendable {
    case helperMissing = "helper_missing"
    case helperFailed = "helper_failed"
    case malformedOutput = "malformed_output"
    case historyConnection = "history_connection"
    case timedOut = "timed_out"
    case unexpected
    case invalidConnection = "invalid_connection"
    case workspaceConflict = "workspace_conflict"
    case uploadDelivery = "upload_delivery"
    case uploadTransient = "upload_transient"
    case uploadRateLimited = "upload_rate_limited"
    case uploadAuthenticationRequired = "upload_authentication_required"
    case uploadPermissionDenied = "upload_permission_denied"
    case uploadInvalidPayload = "upload_invalid_payload"
    case uploadReceiverRejected = "upload_receiver_rejected"
    case uploadUnsupportedEvidence = "upload_unsupported_evidence"
    case uploadMappingVersionMismatch = "upload_mapping_version_mismatch"
    case uploadDeliveryConflict = "upload_delivery_conflict"
    case uploadLegacyUploaderActive = "upload_legacy_uploader_active"
    case uploadStalled = "upload_stalled"
    case uploadCycle = "upload_cycle"
    case connectionMissing = "connection_missing"
    case systemSetting = "system_setting"
    case browserOpen = "browser_open"
    case scheduleInspection = "schedule_inspection"
    case requestFailed = "request_failed"
    case updateFailed = "update_failed"
}

/// What the person (or the app on their behalf) did.
public enum TelemetryOperation: String, Codable, CaseIterable, Hashable, Sendable {
    case appLaunch = "app_launch"
    case connectionLink = "connection_link"
    case discoverInstall = "discover_install"
    case signIn = "sign_in"
    case browserApproval = "browser_approval"
    case historySetup = "history_setup"
    case refreshStatus = "refresh_status"
    case startUploader = "start_uploader"
    case refreshSessions = "refresh_sessions"
    case pauseUploader = "pause_uploader"
    case resumeUploader = "resume_uploader"
    case retryUploads = "retry_uploads"
    case compactJournal = "compact_journal"
    case includeSessions = "include_sessions"
    case excludeSessions = "exclude_sessions"
    case sharingMode = "sharing_mode"
    case uploadHealth = "upload_health"
    case launchAtLogin = "launch_at_login"
    case disconnect
    case settings
    case openLogs = "open_logs"
    case agentRegister = "agent_register"
    case agentUnregister = "agent_unregister"
    case messageSend = "message_send"
    case messageTest = "message_test"
    case messageComposer = "message_composer"
    case pageView = "page_view"
    case search
    case transcriptOpen = "transcript_open"
    case deleteSessions = "delete_sessions"
    case uploadCompleted = "upload_completed"
    case updateInstall = "update_install"
}

public enum TelemetryOutcome: String, Codable, CaseIterable, Hashable, Sendable {
    case started
    case succeeded
    case failed
    case cancelled
    case requiresAction = "requires_action"
}

/// A fixed UI destination. Never a title, search query, endpoint or path.
public enum TelemetrySurface: String, Codable, CaseIterable, Hashable, Sendable {
    case sessions
    case agents
    case team
    case messages
    case projects
    case settingsGeneral = "settings_general"
    case settingsTools = "settings_tools"
    case settingsOpening = "settings_opening"
    case settingsRelay = "settings_relay"
    case settingsSharing = "settings_sharing"
    case settingsAccount = "settings_account"
    case settingsAbout = "settings_about"
    case settingsDiagnostics = "settings_diagnostics"
}

public struct TestMessageParams: Codable, Equatable, Hashable, Sendable {
    public let name: String
    public let text: String?

    public init(name: String, text: String? = nil) {
        self.name = name
        self.text = text
    }

    enum CodingKeys: String, CodingKey {
        case name
        case text
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.name = try c.decode(String.self, forKey: .name)
        self.text = try c.decodeIfPresent(String.self, forKey: .text)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.name, forKey: .name)
        try c.encodeIfPresent(self.text, forKey: .text)
    }
}

public struct TestMessageSent: Codable, Equatable, Hashable, Sendable {
    public let messageId: String?

    public init(messageId: String? = nil) {
        self.messageId = messageId
    }

    enum CodingKeys: String, CodingKey {
        case messageId = "message_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.messageId = try c.decodeIfPresent(String.self, forKey: .messageId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.messageId, forKey: .messageId)
    }
}

public struct ToolIntegration: Codable, Equatable, Hashable, Sendable {
    public let canInstall: Bool
    public let canRepair: Bool
    public let canUninstall: Bool
    public let detail: String
    public let detected: Bool
    public let id: String
    public let name: String
    /// Local installation witness for initial onboarding only. Absence is not
    /// availability; saved choices and Cloud connections remain independent.
    public let onboardingAvailable: Bool?
    public let selected: Bool
    public let state: String
    public let statusLabel: String
    public let supported: Bool

    public init(canInstall: Bool, canRepair: Bool, canUninstall: Bool, detail: String, detected: Bool, id: String, name: String, onboardingAvailable: Bool? = nil, selected: Bool, state: String, statusLabel: String, supported: Bool) {
        self.canInstall = canInstall
        self.canRepair = canRepair
        self.canUninstall = canUninstall
        self.detail = detail
        self.detected = detected
        self.id = id
        self.name = name
        self.onboardingAvailable = onboardingAvailable
        self.selected = selected
        self.state = state
        self.statusLabel = statusLabel
        self.supported = supported
    }

    enum CodingKeys: String, CodingKey {
        case canInstall = "can_install"
        case canRepair = "can_repair"
        case canUninstall = "can_uninstall"
        case detail
        case detected
        case id
        case name
        case onboardingAvailable = "onboarding_available"
        case selected
        case state
        case statusLabel = "status_label"
        case supported
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.canInstall = try c.decode(Bool.self, forKey: .canInstall)
        self.canRepair = try c.decode(Bool.self, forKey: .canRepair)
        self.canUninstall = try c.decode(Bool.self, forKey: .canUninstall)
        self.detail = try c.decode(String.self, forKey: .detail)
        self.detected = try c.decode(Bool.self, forKey: .detected)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decode(String.self, forKey: .name)
        self.onboardingAvailable = try c.decodeIfPresent(Bool.self, forKey: .onboardingAvailable)
        self.selected = try c.decode(Bool.self, forKey: .selected)
        self.state = try c.decode(String.self, forKey: .state)
        self.statusLabel = try c.decode(String.self, forKey: .statusLabel)
        self.supported = try c.decode(Bool.self, forKey: .supported)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.canInstall, forKey: .canInstall)
        try c.encode(self.canRepair, forKey: .canRepair)
        try c.encode(self.canUninstall, forKey: .canUninstall)
        try c.encode(self.detail, forKey: .detail)
        try c.encode(self.detected, forKey: .detected)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.name, forKey: .name)
        try c.encodeIfPresent(self.onboardingAvailable, forKey: .onboardingAvailable)
        try c.encode(self.selected, forKey: .selected)
        try c.encode(self.state, forKey: .state)
        try c.encode(self.statusLabel, forKey: .statusLabel)
        try c.encode(self.supported, forKey: .supported)
    }
}

public struct ToolsManageParams: Codable, Equatable, Hashable, Sendable {
    public let action: String
    public let toolId: String

    public init(action: String, toolId: String) {
        self.action = action
        self.toolId = toolId
    }

    enum CodingKeys: String, CodingKey {
        case action
        case toolId = "tool_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.action = try c.decode(String.self, forKey: .action)
        self.toolId = try c.decode(String.self, forKey: .toolId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.action, forKey: .action)
        try c.encode(self.toolId, forKey: .toolId)
    }
}

public struct ToolsReport: Codable, Equatable, Hashable, Sendable {
    public let accountHealth: String?
    public let onboardingComplete: Bool
    public let tools: [ToolIntegration]
    /// Why this computer could not join the account's Agent Relay workspace,
    /// in words for the person, when `account_health` is
    /// `workspace_unavailable`.
    public let workspaceError: String?

    public init(accountHealth: String? = nil, onboardingComplete: Bool, tools: [ToolIntegration], workspaceError: String? = nil) {
        self.accountHealth = accountHealth
        self.onboardingComplete = onboardingComplete
        self.tools = tools
        self.workspaceError = workspaceError
    }

    enum CodingKeys: String, CodingKey {
        case accountHealth = "account_health"
        case onboardingComplete = "onboarding_complete"
        case tools
        case workspaceError = "workspace_error"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.accountHealth = try c.decodeIfPresent(String.self, forKey: .accountHealth)
        self.onboardingComplete = try c.decode(Bool.self, forKey: .onboardingComplete)
        self.tools = try c.decode([ToolIntegration].self, forKey: .tools)
        self.workspaceError = try c.decodeIfPresent(String.self, forKey: .workspaceError)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.accountHealth, forKey: .accountHealth)
        try c.encode(self.onboardingComplete, forKey: .onboardingComplete)
        try c.encode(self.tools, forKey: .tools)
        try c.encodeIfPresent(self.workspaceError, forKey: .workspaceError)
    }
}

public struct ToolsSelectParams: Codable, Equatable, Hashable, Sendable {
    public let toolIds: [String]

    public init(toolIds: [String]) {
        self.toolIds = toolIds
    }

    enum CodingKeys: String, CodingKey {
        case toolIds = "tool_ids"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.toolIds = try c.decode([String].self, forKey: .toolIds)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.toolIds, forKey: .toolIds)
    }
}

/// Event topics a client subscribes to; `contract::EVENTS` gives each its
/// payload.
public enum Topic: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    /// The full status snapshot, sent on subscribe and after every change.
    case status
    /// Append-only activity lines for the UI's log.
    case activity
    /// The daemon is stopping; the connection closes after this event.
    case shutdown
    /// A collection changed: `{"what": "agents"|"roster"|…}`; re-fetch it.
    case invalidated
    /// A notification for the UI to show: `{"title","body","link"}`.
    case notify
    /// Sign-in progress: the account state, and the link to open.
    case signIn
    /// A value this build does not know, as the core sent it.
    case unknown(String)

    public static let allCases: [Topic] = [.status, .activity, .shutdown, .invalidated, .notify, .signIn]

    public init(rawValue: String) {
        switch rawValue {
        case "status": self = .status
        case "activity": self = .activity
        case "shutdown": self = .shutdown
        case "invalidated": self = .invalidated
        case "notify": self = .notify
        case "sign_in": self = .signIn
        default: self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .status: return "status"
        case .activity: return "activity"
        case .shutdown: return "shutdown"
        case .invalidated: return "invalidated"
        case .notify: return "notify"
        case .signIn: return "sign_in"
        case .unknown(let value): return value
        }
    }

    public init(from decoder: Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }
}

public struct TopicsParams: Codable, Equatable, Hashable, Sendable {
    public let topics: [Topic]

    public init(topics: [Topic]) {
        self.topics = topics
    }

    enum CodingKeys: String, CodingKey {
        case topics
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.topics = try c.decode([Topic].self, forKey: .topics)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.topics, forKey: .topics)
    }
}

/// A person in the workspace trusted like the person (`workspace_members`).
public struct TrustedWorkspaceMember: Codable, Equatable, Hashable, Sendable {
    /// Their name in Agent Relay, when it differs.
    public let displayName: String?
    /// Their person identity's relay name.
    public let name: String

    public init(displayName: String? = nil, name: String) {
        self.displayName = displayName
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case displayName = "display_name"
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.displayName = try c.decodeIfPresent(String.self, forKey: .displayName)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.displayName, forKey: .displayName)
        try c.encode(self.name, forKey: .name)
    }
}

/// Something Skip proposes; `send_message` sends `message` to the session
/// whose target key is `agent_id`.
public struct TurnAction: Codable, Equatable, Hashable, Sendable {
    public let agentId: String
    public let id: String
    public let message: String
    /// What became of the send, once one started.
    public let receipt: SendReceipt?
    public let type: String

    public init(agentId: String, id: String, message: String, receipt: SendReceipt? = nil, type: String) {
        self.agentId = agentId
        self.id = id
        self.message = message
        self.receipt = receipt
        self.type = type
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case id
        case message
        case receipt
        case type
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decode(String.self, forKey: .agentId)
        self.id = try c.decode(String.self, forKey: .id)
        self.message = try c.decode(String.self, forKey: .message)
        self.receipt = try c.decodeIfPresent(SendReceipt.self, forKey: .receipt)
        self.type = try c.decode(String.self, forKey: .type)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.message, forKey: .message)
        try c.encode(self.receipt, forKey: .receipt)
        try c.encode(self.type, forKey: .type)
    }
}

/// A session Skip cites.
public struct TurnReference: Codable, Equatable, Hashable, Sendable {
    public let sessionId: String
    public let source: String?
    public let title: String?
    public let url: String?

    public init(sessionId: String, source: String? = nil, title: String? = nil, url: String? = nil) {
        self.sessionId = sessionId
        self.source = source
        self.title = title
        self.url = url
    }

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case source
        case title
        case url
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
        self.source = try c.decodeIfPresent(String.self, forKey: .source)
        self.title = try c.decodeIfPresent(String.self, forKey: .title)
        self.url = try c.decodeIfPresent(String.self, forKey: .url)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.source, forKey: .source)
        try c.encode(self.title, forKey: .title)
        try c.encode(self.url, forKey: .url)
    }
}

/// What a spawned agent left undone when its session ended.
public struct UnfinishedWork: Codable, Equatable, Hashable, Sendable {
    /// When its session was seen to have ended (ISO-8601).
    public let endedAt: String
    /// Messages to it Agent Relay has not seen it take; absent until
    /// counted, or when they could not be.
    public let pendingDeliveries: Int?
    /// A turn was running when it ended.
    public let turnInProgress: Bool

    public init(endedAt: String, pendingDeliveries: Int? = nil, turnInProgress: Bool) {
        self.endedAt = endedAt
        self.pendingDeliveries = pendingDeliveries
        self.turnInProgress = turnInProgress
    }

    enum CodingKeys: String, CodingKey {
        case endedAt = "ended_at"
        case pendingDeliveries = "pending_deliveries"
        case turnInProgress = "turn_in_progress"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.endedAt = try c.decode(String.self, forKey: .endedAt)
        self.pendingDeliveries = try c.decodeIfPresent(Int.self, forKey: .pendingDeliveries)
        self.turnInProgress = try c.decode(Bool.self, forKey: .turnInProgress)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.endedAt, forKey: .endedAt)
        try c.encode(self.pendingDeliveries, forKey: .pendingDeliveries)
        try c.encode(self.turnInProgress, forKey: .turnInProgress)
    }
}

public struct UnreadChannel: Codable, Equatable, Hashable, Sendable {
    /// The channel's name, without `#`.
    public let channel: String
    public let unreadCount: Int

    public init(channel: String, unreadCount: Int) {
        self.channel = channel
        self.unreadCount = unreadCount
    }

    enum CodingKeys: String, CodingKey {
        case channel
        case unreadCount = "unread_count"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.channel = try c.decode(String.self, forKey: .channel)
        self.unreadCount = try c.decode(Int.self, forKey: .unreadCount)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.channel, forKey: .channel)
        try c.encode(self.unreadCount, forKey: .unreadCount)
    }
}

/// A direct conversation with unread messages.
public struct UnreadConversation: Codable, Equatable, Hashable, Sendable {
    /// The conversation's id, as `messages.conversations` lists it.
    public let conversationId: String
    /// The conversation's newest message, which may be your own;
    /// `messages.mark_read` with its id reads everything before it.
    public let lastMessage: InboxMessage?
    /// The name of who you talk to (for a group conversation, one of them).
    public let peer: String
    /// Messages from the other side after the last one you read.
    public let unreadCount: Int

    public init(conversationId: String, lastMessage: InboxMessage? = nil, peer: String, unreadCount: Int) {
        self.conversationId = conversationId
        self.lastMessage = lastMessage
        self.peer = peer
        self.unreadCount = unreadCount
    }

    enum CodingKeys: String, CodingKey {
        case conversationId = "conversation_id"
        case lastMessage = "last_message"
        case peer
        case unreadCount = "unread_count"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.conversationId = try c.decode(String.self, forKey: .conversationId)
        self.lastMessage = try c.decodeIfPresent(InboxMessage.self, forKey: .lastMessage)
        self.peer = try c.decode(String.self, forKey: .peer)
        self.unreadCount = try c.decode(Int.self, forKey: .unreadCount)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.conversationId, forKey: .conversationId)
        try c.encode(self.lastMessage, forKey: .lastMessage)
        try c.encode(self.peer, forKey: .peer)
        try c.encode(self.unreadCount, forKey: .unreadCount)
    }
}

public struct Unsubscribed: Codable, Equatable, Hashable, Sendable {
    /// The topics that remain subscribed.
    public let topics: [Topic]

    public init(topics: [Topic]) {
        self.topics = topics
    }

    enum CodingKeys: String, CodingKey {
        case topics
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.topics = try c.decode([Topic].self, forKey: .topics)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.topics, forKey: .topics)
    }
}

/// The upload job's delivery counters.
public struct UploadDelivery: Codable, Equatable, Hashable, Sendable {
    public let acknowledgedRecords: Int
    /// Every session's backlog has been read once.
    public let bootstrapComplete: Bool
    /// Why delivery is failing, as a sentence.
    public let failure: String?
    /// Why delivery is failing, as a code.
    public let failureCode: DeliveryFailureCode?
    public let lastAcknowledgedMs: Int64?
    /// What the collector's last inspection of older ai-hist upload
    /// schedules found, when it was not clear: why `legacy_uploader_active`
    /// holds uploads, or why the inspection could not finish. Left out
    /// when empty, so an app reads its absence from an older core as none.
    public let legacyScheduleJobs: [LegacyScheduleJob]?
    public let pendingRecords: Int
    /// Receiver-proven conflicts retained for inspection and repair.
    public let quarantinedRecords: Int
    /// While `failure_code` is `authentication_required`: why renewing the
    /// upload sign-in from Agent Relay's own failed.
    public let renewalFailure: RenewalFailureCode?
    public let skippedRecords: Int
    /// A failure that is not retried on its own stopped uploads; they wait
    /// for `uploader.retry`, a sign-in or an update.
    public let stopped: Bool
    public let unqueuedChanges: Int

    public init(acknowledgedRecords: Int, bootstrapComplete: Bool, failure: String? = nil, failureCode: DeliveryFailureCode? = nil, lastAcknowledgedMs: Int64? = nil, legacyScheduleJobs: [LegacyScheduleJob]? = nil, pendingRecords: Int, quarantinedRecords: Int, renewalFailure: RenewalFailureCode? = nil, skippedRecords: Int, stopped: Bool = false, unqueuedChanges: Int) {
        self.acknowledgedRecords = acknowledgedRecords
        self.bootstrapComplete = bootstrapComplete
        self.failure = failure
        self.failureCode = failureCode
        self.lastAcknowledgedMs = lastAcknowledgedMs
        self.legacyScheduleJobs = legacyScheduleJobs
        self.pendingRecords = pendingRecords
        self.quarantinedRecords = quarantinedRecords
        self.renewalFailure = renewalFailure
        self.skippedRecords = skippedRecords
        self.stopped = stopped
        self.unqueuedChanges = unqueuedChanges
    }

    enum CodingKeys: String, CodingKey {
        case acknowledgedRecords = "acknowledged_records"
        case bootstrapComplete = "bootstrap_complete"
        case failure
        case failureCode = "failure_code"
        case lastAcknowledgedMs = "last_acknowledged_ms"
        case legacyScheduleJobs = "legacy_schedule_jobs"
        case pendingRecords = "pending_records"
        case quarantinedRecords = "quarantined_records"
        case renewalFailure = "renewal_failure"
        case skippedRecords = "skipped_records"
        case stopped
        case unqueuedChanges = "unqueued_changes"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.acknowledgedRecords = try c.decode(Int.self, forKey: .acknowledgedRecords)
        self.bootstrapComplete = try c.decode(Bool.self, forKey: .bootstrapComplete)
        self.failure = try c.decodeIfPresent(String.self, forKey: .failure)
        self.failureCode = try c.decodeIfPresent(DeliveryFailureCode.self, forKey: .failureCode)
        self.lastAcknowledgedMs = try c.decodeIfPresent(Int64.self, forKey: .lastAcknowledgedMs)
        self.legacyScheduleJobs = try c.decodeIfPresent([LegacyScheduleJob].self, forKey: .legacyScheduleJobs)
        self.pendingRecords = try c.decode(Int.self, forKey: .pendingRecords)
        self.quarantinedRecords = try c.decode(Int.self, forKey: .quarantinedRecords)
        self.renewalFailure = try c.decodeIfPresent(RenewalFailureCode.self, forKey: .renewalFailure)
        self.skippedRecords = try c.decode(Int.self, forKey: .skippedRecords)
        self.stopped = try c.decodeIfPresent(Bool.self, forKey: .stopped) ?? false
        self.unqueuedChanges = try c.decode(Int.self, forKey: .unqueuedChanges)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.acknowledgedRecords, forKey: .acknowledgedRecords)
        try c.encode(self.bootstrapComplete, forKey: .bootstrapComplete)
        try c.encode(self.failure, forKey: .failure)
        try c.encode(self.failureCode, forKey: .failureCode)
        try c.encode(self.lastAcknowledgedMs, forKey: .lastAcknowledgedMs)
        try c.encodeIfPresent(self.legacyScheduleJobs, forKey: .legacyScheduleJobs)
        try c.encode(self.pendingRecords, forKey: .pendingRecords)
        try c.encode(self.quarantinedRecords, forKey: .quarantinedRecords)
        try c.encode(self.renewalFailure, forKey: .renewalFailure)
        try c.encode(self.skippedRecords, forKey: .skippedRecords)
        try c.encode(self.stopped, forKey: .stopped)
        try c.encode(self.unqueuedChanges, forKey: .unqueuedChanges)
    }
}

/// `uploader.sessions.preview`'s result, before any install exists.
public struct UploadPreview: Codable, Equatable, Hashable, Sendable {
    public let sessions: [UploadSession]

    public init(sessions: [UploadSession]) {
        self.sessions = sessions
    }

    enum CodingKeys: String, CodingKey {
        case sessions
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessions = try c.decode([UploadSession].self, forKey: .sessions)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessions, forKey: .sessions)
    }
}

/// One local session the uploader lists.
public struct UploadSession: Codable, Equatable, Hashable, Sendable {
    /// Locally observed profile artwork supplied by RelayHistory.
    public let avatar: SessionAvatar?
    public let cwd: String?
    public let firstActivityMs: Int64?
    public let gitBranch: String?
    /// The app a person chats with the session in, when it is not the
    /// provider's own: `conductor` or `paseo`.
    public let host: String?
    public let included: Bool
    /// Started by an agent rather than a person.
    public let isAgent: Bool
    public let lastActivityMs: Int64?
    /// Latest model observed in a bounded transcript read, otherwise catalog models.
    public let models: [String]?
    /// The client that started the session, as the harness records it:
    /// Codex's `originator`, Claude's `entrypoint` (`claude-desktop` for a
    /// Claude app chat, `cli` for the terminal).
    public let originator: String?
    /// Stable local project identity. An empty value means the cwd is relay
    /// infrastructure; absence is kept for compatibility with older cores.
    public let project: String?
    /// Explicit reasoning effort reported by the harness; absent means unknown.
    public let reasoningEffort: String?
    public let sessionId: String
    public let source: String
    public let status: UploadShareStatus
    /// The provider's profile/catalog title, else prompt, assistant text, or id.
    public let title: String
    /// With `status` `waiting`: when the organization's oops window ends and
    /// the session uploads (Unix milliseconds), unless it is kept back first.
    public let uploadHoldUntilMs: Int64?

    public init(avatar: SessionAvatar? = nil, cwd: String? = nil, firstActivityMs: Int64? = nil, gitBranch: String? = nil, host: String? = nil, included: Bool, isAgent: Bool, lastActivityMs: Int64? = nil, models: [String]? = nil, originator: String? = nil, project: String? = nil, reasoningEffort: String? = nil, sessionId: String, source: String, status: UploadShareStatus, title: String, uploadHoldUntilMs: Int64? = nil) {
        self.avatar = avatar
        self.cwd = cwd
        self.firstActivityMs = firstActivityMs
        self.gitBranch = gitBranch
        self.host = host
        self.included = included
        self.isAgent = isAgent
        self.lastActivityMs = lastActivityMs
        self.models = models
        self.originator = originator
        self.project = project
        self.reasoningEffort = reasoningEffort
        self.sessionId = sessionId
        self.source = source
        self.status = status
        self.title = title
        self.uploadHoldUntilMs = uploadHoldUntilMs
    }

    enum CodingKeys: String, CodingKey {
        case avatar
        case cwd
        case firstActivityMs = "first_activity_ms"
        case gitBranch = "git_branch"
        case host
        case included
        case isAgent = "is_agent"
        case lastActivityMs = "last_activity_ms"
        case models
        case originator
        case project
        case reasoningEffort = "reasoning_effort"
        case sessionId = "session_id"
        case source
        case status
        case title
        case uploadHoldUntilMs = "upload_hold_until_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.avatar = try c.decodeIfPresent(SessionAvatar.self, forKey: .avatar)
        self.cwd = try c.decodeIfPresent(String.self, forKey: .cwd)
        self.firstActivityMs = try c.decodeIfPresent(Int64.self, forKey: .firstActivityMs)
        self.gitBranch = try c.decodeIfPresent(String.self, forKey: .gitBranch)
        self.host = try c.decodeIfPresent(String.self, forKey: .host)
        self.included = try c.decode(Bool.self, forKey: .included)
        self.isAgent = try c.decode(Bool.self, forKey: .isAgent)
        self.lastActivityMs = try c.decodeIfPresent(Int64.self, forKey: .lastActivityMs)
        self.models = try c.decodeIfPresent([String].self, forKey: .models)
        self.originator = try c.decodeIfPresent(String.self, forKey: .originator)
        self.project = try c.decodeIfPresent(String.self, forKey: .project)
        self.reasoningEffort = try c.decodeIfPresent(String.self, forKey: .reasoningEffort)
        self.sessionId = try c.decode(String.self, forKey: .sessionId)
        self.source = try c.decode(String.self, forKey: .source)
        self.status = try c.decode(UploadShareStatus.self, forKey: .status)
        self.title = try c.decode(String.self, forKey: .title)
        self.uploadHoldUntilMs = try c.decodeIfPresent(Int64.self, forKey: .uploadHoldUntilMs)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.avatar, forKey: .avatar)
        try c.encode(self.cwd, forKey: .cwd)
        try c.encode(self.firstActivityMs, forKey: .firstActivityMs)
        try c.encode(self.gitBranch, forKey: .gitBranch)
        try c.encodeIfPresent(self.host, forKey: .host)
        try c.encode(self.included, forKey: .included)
        try c.encode(self.isAgent, forKey: .isAgent)
        try c.encode(self.lastActivityMs, forKey: .lastActivityMs)
        try c.encode(self.models, forKey: .models)
        try c.encodeIfPresent(self.originator, forKey: .originator)
        try c.encodeIfPresent(self.project, forKey: .project)
        try c.encodeIfPresent(self.reasoningEffort, forKey: .reasoningEffort)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.source, forKey: .source)
        try c.encode(self.status, forKey: .status)
        try c.encode(self.title, forKey: .title)
        try c.encodeIfPresent(self.uploadHoldUntilMs, forKey: .uploadHoldUntilMs)
    }
}

/// `uploader.sessions.list`'s result.
public struct UploadSessions: Codable, Equatable, Hashable, Sendable {
    public let sessions: [UploadSession]
    public let sharingMode: SharingMode

    public init(sessions: [UploadSession], sharingMode: SharingMode) {
        self.sessions = sessions
        self.sharingMode = sharingMode
    }

    enum CodingKeys: String, CodingKey {
        case sessions
        case sharingMode = "sharing_mode"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.sessions = try c.decode([UploadSession].self, forKey: .sessions)
        self.sharingMode = try c.decode(SharingMode.self, forKey: .sharingMode)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.sessions, forKey: .sessions)
        try c.encode(self.sharingMode, forKey: .sharingMode)
    }
}

/// Where one session's upload stands.
public enum UploadShareStatus: String, Codable, CaseIterable, Hashable, Sendable {
    case notShared = "not_shared"
    case uploading
    case queued
    case uploaded
    case shared
    case unknown
    /// Not yet proven uploaded or waiting.
    case checking
    /// Held locally in the organization's oops window: it uploads once the
    /// session has been quiet for the whole window, unless it is kept back
    /// first. `upload_hold_until_ms` says when.
    case waiting

    /// A value this build does not know reads as `unknown`.
    public init(from decoder: Decoder) throws {
        self = UploadShareStatus(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
    }
}

public struct UploaderDisconnected: Codable, Equatable, Hashable, Sendable {
    public let disconnected: Bool

    public init(disconnected: Bool) {
        self.disconnected = disconnected
    }

    enum CodingKeys: String, CodingKey {
        case disconnected
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.disconnected = try c.decode(Bool.self, forKey: .disconnected)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.disconnected, forKey: .disconnected)
    }
}

public struct UploaderPaused: Codable, Equatable, Hashable, Sendable {
    public let paused: Bool

    public init(paused: Bool) {
        self.paused = paused
    }

    enum CodingKeys: String, CodingKey {
        case paused
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.paused = try c.decode(Bool.self, forKey: .paused)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.paused, forKey: .paused)
    }
}

public struct UploaderStarted: Codable, Equatable, Hashable, Sendable {
    public let running: Bool
    /// `false` when it was already running.
    public let started: Bool

    public init(running: Bool, started: Bool) {
        self.running = running
        self.started = started
    }

    enum CodingKeys: String, CodingKey {
        case running
        case started
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.running = try c.decode(Bool.self, forKey: .running)
        self.started = try c.decode(Bool.self, forKey: .started)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.running, forKey: .running)
        try c.encode(self.started, forKey: .started)
    }
}

/// `uploader.status`: the probe's status plus the stage the core derives.
public struct UploaderStatus: Codable, Equatable, Hashable, Sendable {
    /// How sessions join the relay by themselves beside this Upload policy.
    /// Absent from a core where Upload policy always decided that.
    public let autoConnect: AutoConnect?
    /// The last Claude Code cloud-session listing. Absent before one has
    /// run or with an older probe.
    public let claudeCloud: ClaudeCloudHealth?
    /// The running collector is an older build.
    public let collectorOutdated: Bool
    /// A newer collector is replacing the running one.
    public let collectorReplacing: Bool
    public let delivery: UploadDelivery
    /// The install's directory, which holds `collector.log`.
    public let directory: String?
    /// Upload settings the workspace's operator enforces, by name (for
    /// example `sharing_mode`: `all`). The apps lock an enforced setting.
    public let enforcedSettings: [String: String]?
    /// The last cycle found the local journal full; `uploader.compact`
    /// frees it.
    public let journalFull: Bool
    /// The collector should be (re)started.
    public let needsStart: Bool
    public let paused: Bool
    public let running: Bool
    public let sessions: SessionCounts
    public let sharingMode: SharingMode
    public let stage: Stage
    /// The probe's sentence for the stage, when it has one.
    public let stageMessage: String?
    /// Records have waited `delivery::SUSTAINED_FAILURE_MS` with no
    /// acknowledgement, whatever the failure, while the collector runs
    /// unpaused and is not being replaced or upgrading. The stage is then
    /// `needs_attention`, except that a receiver conflict keeps `conflict`
    /// and a failed cycle with no delivery failure keeps `offline`.
    public let stalled: Bool
    /// The sharing mode the workspace's organization suggests, while the
    /// install still shares under the app's own default: never enforced or
    /// locked, and absent while uploads are withheld or the policy was not
    /// read since sign-in. Nothing applies it; the person chooses.
    public let suggestedSharingMode: SharingMode?
    /// The collector is upgrading local history.
    public let upgrading: Bool
    /// Saved upload membership/exclusion changes, independent of counts and
    /// delivery progress. Absent while upgrading or with an older probe.
    public let uploadPolicyRevision: Int64?
    /// Uploads wait until the workspace operator's upload policy can be
    /// read: the read at the first sign-in to the workspace failed. The
    /// apps lock the upload policy and say why.
    public let uploadsWithheld: Bool?
    /// The Cloud workspace the attached install uploads to, which its
    /// uploaded sessions are in. Absent without an install or a workspace.
    public let workspaceId: String?

    public init(autoConnect: AutoConnect? = nil, claudeCloud: ClaudeCloudHealth? = nil, collectorOutdated: Bool, collectorReplacing: Bool, delivery: UploadDelivery, directory: String? = nil, enforcedSettings: [String: String]? = nil, journalFull: Bool, needsStart: Bool, paused: Bool, running: Bool, sessions: SessionCounts, sharingMode: SharingMode, stage: Stage, stageMessage: String? = nil, stalled: Bool, suggestedSharingMode: SharingMode? = nil, upgrading: Bool, uploadPolicyRevision: Int64? = nil, uploadsWithheld: Bool? = nil, workspaceId: String? = nil) {
        self.autoConnect = autoConnect
        self.claudeCloud = claudeCloud
        self.collectorOutdated = collectorOutdated
        self.collectorReplacing = collectorReplacing
        self.delivery = delivery
        self.directory = directory
        self.enforcedSettings = enforcedSettings
        self.journalFull = journalFull
        self.needsStart = needsStart
        self.paused = paused
        self.running = running
        self.sessions = sessions
        self.sharingMode = sharingMode
        self.stage = stage
        self.stageMessage = stageMessage
        self.stalled = stalled
        self.suggestedSharingMode = suggestedSharingMode
        self.upgrading = upgrading
        self.uploadPolicyRevision = uploadPolicyRevision
        self.uploadsWithheld = uploadsWithheld
        self.workspaceId = workspaceId
    }

    enum CodingKeys: String, CodingKey {
        case autoConnect = "auto_connect"
        case claudeCloud = "claude_cloud"
        case collectorOutdated = "collector_outdated"
        case collectorReplacing = "collector_replacing"
        case delivery
        case directory
        case enforcedSettings = "enforced_settings"
        case journalFull = "journal_full"
        case needsStart = "needs_start"
        case paused
        case running
        case sessions
        case sharingMode = "sharing_mode"
        case stage
        case stageMessage = "stage_message"
        case stalled
        case suggestedSharingMode = "suggested_sharing_mode"
        case upgrading
        case uploadPolicyRevision = "upload_policy_revision"
        case uploadsWithheld = "uploads_withheld"
        case workspaceId = "workspace_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.autoConnect = try c.decodeIfPresent(AutoConnect.self, forKey: .autoConnect)
        self.claudeCloud = try c.decodeIfPresent(ClaudeCloudHealth.self, forKey: .claudeCloud)
        self.collectorOutdated = try c.decode(Bool.self, forKey: .collectorOutdated)
        self.collectorReplacing = try c.decode(Bool.self, forKey: .collectorReplacing)
        self.delivery = try c.decode(UploadDelivery.self, forKey: .delivery)
        self.directory = try c.decodeIfPresent(String.self, forKey: .directory)
        self.enforcedSettings = try c.decodeIfPresent([String: String].self, forKey: .enforcedSettings)
        self.journalFull = try c.decode(Bool.self, forKey: .journalFull)
        self.needsStart = try c.decode(Bool.self, forKey: .needsStart)
        self.paused = try c.decode(Bool.self, forKey: .paused)
        self.running = try c.decode(Bool.self, forKey: .running)
        self.sessions = try c.decode(SessionCounts.self, forKey: .sessions)
        self.sharingMode = try c.decode(SharingMode.self, forKey: .sharingMode)
        self.stage = try c.decode(Stage.self, forKey: .stage)
        self.stageMessage = try c.decodeIfPresent(String.self, forKey: .stageMessage)
        self.stalled = try c.decode(Bool.self, forKey: .stalled)
        self.suggestedSharingMode = try c.decodeIfPresent(SharingMode.self, forKey: .suggestedSharingMode)
        self.upgrading = try c.decode(Bool.self, forKey: .upgrading)
        self.uploadPolicyRevision = try c.decodeIfPresent(Int64.self, forKey: .uploadPolicyRevision)
        self.uploadsWithheld = try c.decodeIfPresent(Bool.self, forKey: .uploadsWithheld)
        self.workspaceId = try c.decodeIfPresent(String.self, forKey: .workspaceId)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.autoConnect, forKey: .autoConnect)
        try c.encodeIfPresent(self.claudeCloud, forKey: .claudeCloud)
        try c.encode(self.collectorOutdated, forKey: .collectorOutdated)
        try c.encode(self.collectorReplacing, forKey: .collectorReplacing)
        try c.encode(self.delivery, forKey: .delivery)
        try c.encode(self.directory, forKey: .directory)
        try c.encodeIfPresent(self.enforcedSettings, forKey: .enforcedSettings)
        try c.encode(self.journalFull, forKey: .journalFull)
        try c.encode(self.needsStart, forKey: .needsStart)
        try c.encode(self.paused, forKey: .paused)
        try c.encode(self.running, forKey: .running)
        try c.encode(self.sessions, forKey: .sessions)
        try c.encode(self.sharingMode, forKey: .sharingMode)
        try c.encode(self.stage, forKey: .stage)
        try c.encode(self.stageMessage, forKey: .stageMessage)
        try c.encode(self.stalled, forKey: .stalled)
        try c.encodeIfPresent(self.suggestedSharingMode, forKey: .suggestedSharingMode)
        try c.encode(self.upgrading, forKey: .upgrading)
        try c.encode(self.uploadPolicyRevision, forKey: .uploadPolicyRevision)
        try c.encodeIfPresent(self.uploadsWithheld, forKey: .uploadsWithheld)
        try c.encodeIfPresent(self.workspaceId, forKey: .workspaceId)
    }
}

public struct UploadsRetried: Codable, Equatable, Hashable, Sendable {
    /// `false` when uploads were not stopped, so nothing changed.
    public let retried: Bool

    public init(retried: Bool) {
        self.retried = retried
    }

    enum CodingKeys: String, CodingKey {
        case retried
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.retried = try c.decode(Bool.self, forKey: .retried)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.retried, forKey: .retried)
    }
}

/// What Relaycast said about the discovered key.
public enum Verification: String, Codable, CaseIterable, Hashable, Sendable {
    case verified
    /// Not asked yet.
    case pending
    /// Relaycast refused the key.
    case rejected
    /// Relaycast could not be reached; retried on the next refresh.
    case unreachable

    /// A value this build does not know reads as `pending`.
    public init(from decoder: Decoder) throws {
        self = Verification(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .pending
    }
}

/// A spawned agent's harness work state, as of `at`.
public struct WorkEvidence: Codable, Equatable, Hashable, Sendable {
    public let at: String?
    public let state: WorkState

    public init(at: String? = nil, state: WorkState) {
        self.at = at
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case at
        case state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.at = try c.decodeIfPresent(String.self, forKey: .at)
        self.state = try c.decode(WorkState.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.at, forKey: .at)
        try c.encode(self.state, forKey: .state)
    }
}

/// `work_groups.read`'s result: one whole traversal, or why there is none.
public struct WorkGroupsAnswer: Codable, Equatable, Hashable, Sendable {
    public let outcome: WorkGroupsOutcome
    /// Every page of the traversal, verbatim (contract
    /// `session-intel-work-groups/1`), when the outcome is `ok`; else empty.
    /// The apps check the pages as one consistent answer before showing any.
    public let pages: [JSONValue]
    /// The control plane's own words when the outcome is not `ok`.
    public let reason: String?

    public init(outcome: WorkGroupsOutcome, pages: [JSONValue], reason: String? = nil) {
        self.outcome = outcome
        self.pages = pages
        self.reason = reason
    }

    enum CodingKeys: String, CodingKey {
        case outcome
        case pages
        case reason
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.outcome = try c.decode(WorkGroupsOutcome.self, forKey: .outcome)
        self.pages = try c.decode([JSONValue].self, forKey: .pages)
        self.reason = try c.decodeIfPresent(String.self, forKey: .reason)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.outcome, forKey: .outcome)
        try c.encode(self.pages, forKey: .pages)
        try c.encode(self.reason, forKey: .reason)
    }
}

/// Whether work groups could be read for this person.
public enum WorkGroupsOutcome: String, Codable, CaseIterable, Hashable, Sendable {
    case ok
    /// Not served here: no route, switched off, no viewer grant, or the
    /// traversal could not be completed. Topics shows Skip's projects.
    case unavailable
    /// Refused for this person or workspace. Topics shows Skip's projects;
    /// nothing wider is read.
    case denied

    /// A value this build does not know reads as `unavailable`.
    public init(from decoder: Decoder) throws {
        self = WorkGroupsOutcome(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unavailable
    }
}

/// What a spawned agent's harness is doing.
public enum WorkState: String, Codable, CaseIterable, Hashable, Sendable {
    case unknown
    /// A turn is running.
    case working
    /// No turn is running; ready for a message.
    case idle
    /// Blocked on something other than a message, such as a permission.
    case waiting
    /// Finished and ended on its own.
    case completed

    /// A value this build does not know reads as `unknown`.
    public init(from decoder: Decoder) throws {
        self = WorkState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
    }
}

/// One worker row of `fleet.list`.
public struct WorkerRow: Codable, Equatable, Hashable, Sendable {
    public let channels: [String]
    /// What `fleet.release` must send back; `null` cannot be released.
    public let generation: String?
    /// `<node>|<name>`: stable across listings, so a restart is not a rename.
    public let id: String
    /// When the worker last acted, epoch milliseconds.
    public let lastActivityMs: Int64?
    public let model: String?
    public let name: String
    public let pendingMessages: Int?
    /// The provider key (`codex`, `claude`, `devin`, …).
    public let provider: String
    public let providerLabel: String
    public let runtimeKind: String?
    public let sessionId: String?
    public let state: WorkerState
    /// The local session the worker owns, which is not offered as an
    /// injectable agent.
    public let target: Target?

    public init(channels: [String], generation: String? = nil, id: String, lastActivityMs: Int64? = nil, model: String? = nil, name: String, pendingMessages: Int? = nil, provider: String, providerLabel: String, runtimeKind: String? = nil, sessionId: String? = nil, state: WorkerState, target: Target? = nil) {
        self.channels = channels
        self.generation = generation
        self.id = id
        self.lastActivityMs = lastActivityMs
        self.model = model
        self.name = name
        self.pendingMessages = pendingMessages
        self.provider = provider
        self.providerLabel = providerLabel
        self.runtimeKind = runtimeKind
        self.sessionId = sessionId
        self.state = state
        self.target = target
    }

    enum CodingKeys: String, CodingKey {
        case channels
        case generation
        case id
        case lastActivityMs = "last_activity_ms"
        case model
        case name
        case pendingMessages = "pending_messages"
        case provider
        case providerLabel = "provider_label"
        case runtimeKind = "runtime_kind"
        case sessionId = "session_id"
        case state
        case target
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.channels = try c.decode([String].self, forKey: .channels)
        self.generation = try c.decodeIfPresent(String.self, forKey: .generation)
        self.id = try c.decode(String.self, forKey: .id)
        self.lastActivityMs = try c.decodeIfPresent(Int64.self, forKey: .lastActivityMs)
        self.model = try c.decodeIfPresent(String.self, forKey: .model)
        self.name = try c.decode(String.self, forKey: .name)
        self.pendingMessages = try c.decodeIfPresent(Int.self, forKey: .pendingMessages)
        self.provider = try c.decode(String.self, forKey: .provider)
        self.providerLabel = try c.decode(String.self, forKey: .providerLabel)
        self.runtimeKind = try c.decodeIfPresent(String.self, forKey: .runtimeKind)
        self.sessionId = try c.decodeIfPresent(String.self, forKey: .sessionId)
        self.state = try c.decode(WorkerState.self, forKey: .state)
        self.target = try c.decodeIfPresent(Target.self, forKey: .target)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.channels, forKey: .channels)
        try c.encode(self.generation, forKey: .generation)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.lastActivityMs, forKey: .lastActivityMs)
        try c.encode(self.model, forKey: .model)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.pendingMessages, forKey: .pendingMessages)
        try c.encode(self.provider, forKey: .provider)
        try c.encode(self.providerLabel, forKey: .providerLabel)
        try c.encode(self.runtimeKind, forKey: .runtimeKind)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.state, forKey: .state)
        try c.encode(self.target, forKey: .target)
    }
}

/// What a worker is doing, as the broker last saw it.
public enum WorkerState: String, Codable, CaseIterable, Hashable, Sendable {
    case working
    case idle
    /// Spawned, not yet seen ready.
    case starting
    /// `blocked_on_send`: alive and held up mid-turn.
    case waiting
    /// The broker did not say; the worker still lists.
    case unknown

    /// A value this build does not know reads as `unknown`.
    public init(from decoder: Decoder) throws {
        self = WorkerState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
    }
}

/// A workspace the authenticated person can choose before setup begins.
public struct WorkspaceChoice: Codable, Equatable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let organizationName: String?

    public init(id: String, name: String, organizationName: String? = nil) {
        self.id = id
        self.name = name
        self.organizationName = organizationName
    }

    enum CodingKeys: String, CodingKey {
        case id
        case name
        case organizationName = "organization_name"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decode(String.self, forKey: .name)
        self.organizationName = try c.decodeIfPresent(String.self, forKey: .organizationName)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.name, forKey: .name)
        try c.encode(self.organizationName, forKey: .organizationName)
    }
}

/// One workspace leader.
public struct WorkspaceLeader: Codable, Equatable, Hashable, Sendable {
    /// The leader's immutable agent id, which its messages must come from.
    public let agentId: String
    /// The leader's name, as shown in the line its messages carry.
    public let name: String

    public init(agentId: String, name: String) {
        self.agentId = agentId
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decode(String.self, forKey: .agentId)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.name, forKey: .name)
    }
}

/// The workspace's leaders: agents whose direct messages a session takes
/// as native input (`relay::leaders`).
public struct WorkspaceLeaders: Codable, Equatable, Hashable, Sendable {
    /// The leader agents, matched by `agent_id` alone.
    public let leaders: [WorkspaceLeader]
    /// The name patterns the workspace set (`*grok`, `admin`); Relaycast
    /// resolves them into `leaders`, and the node never matches on them.
    public let patterns: [String]

    public init(leaders: [WorkspaceLeader], patterns: [String]) {
        self.leaders = leaders
        self.patterns = patterns
    }

    enum CodingKeys: String, CodingKey {
        case leaders
        case patterns
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.leaders = try c.decode([WorkspaceLeader].self, forKey: .leaders)
        self.patterns = try c.decode([String].self, forKey: .patterns)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.leaders, forKey: .leaders)
        try c.encode(self.patterns, forKey: .patterns)
    }
}

/// A workspace member, as `people.list` reports them.
public struct WorkspacePerson: Codable, Equatable, Hashable, Sendable {
    public let avatarUrl: String?
    public let identityHash: String
    /// The signed-in person.
    public let isSelf: Bool
    public let name: String

    public init(avatarUrl: String? = nil, identityHash: String, isSelf: Bool, name: String) {
        self.avatarUrl = avatarUrl
        self.identityHash = identityHash
        self.isSelf = isSelf
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case avatarUrl = "avatar_url"
        case identityHash = "identity_hash"
        case isSelf = "is_self"
        case name
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.avatarUrl = try c.decodeIfPresent(String.self, forKey: .avatarUrl)
        self.identityHash = try c.decode(String.self, forKey: .identityHash)
        self.isSelf = try c.decode(Bool.self, forKey: .isSelf)
        self.name = try c.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.avatarUrl, forKey: .avatarUrl)
        try c.encode(self.identityHash, forKey: .identityHash)
        try c.encode(self.isSelf, forKey: .isSelf)
        try c.encode(self.name, forKey: .name)
    }
}

/// The plan Cloud reports for the account's workspace.
public struct WorkspacePlan: Codable, Equatable, Hashable, Sendable {
    /// `intro`, `pro` or `enterprise`.
    public let key: String
    public let limits: PlanLimits
    /// The plan's display name (`Intro`).
    public let name: String
    /// Where to change the plan; absent when Cloud sent none.
    public let upgradeUrl: String?

    public init(key: String, limits: PlanLimits, name: String, upgradeUrl: String? = nil) {
        self.key = key
        self.limits = limits
        self.name = name
        self.upgradeUrl = upgradeUrl
    }

    enum CodingKeys: String, CodingKey {
        case key
        case limits
        case name
        case upgradeUrl = "upgrade_url"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.key = try c.decode(String.self, forKey: .key)
        self.limits = try c.decode(PlanLimits.self, forKey: .limits)
        self.name = try c.decode(String.self, forKey: .name)
        self.upgradeUrl = try c.decodeIfPresent(String.self, forKey: .upgradeUrl)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.key, forKey: .key)
        try c.encode(self.limits, forKey: .limits)
        try c.encode(self.name, forKey: .name)
        try c.encodeIfPresent(self.upgradeUrl, forKey: .upgradeUrl)
    }
}

/// Whether a workspace key was found.
public enum WorkspaceState: String, Codable, CaseIterable, Hashable, Sendable {
    case missing
    case found

    /// A value this build does not know reads as `missing`.
    public init(from decoder: Decoder) throws {
        self = WorkspaceState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .missing
    }
}

/// The workspace as discovered, without its key.
public struct WorkspaceStatus: Codable, Equatable, Hashable, Sendable {
    public let baseUrl: String?
    public let checkedAtMs: Int64?
    /// The Agent Relay plan Cloud reports for the account's workspace, with
    /// its caps; absent until read, and when the organization has no plan.
    public let plan: WorkspacePlan?
    /// `missing` (no key found) or `found`.
    public let state: WorkspaceState
    /// How much of the plan is used, as far as this core has read.
    public let usage: WorkspaceUsage?
    public let verification: Verification
    public let workspaceId: String?
    public let workspaceName: String?
    /// The workspace's Relaycast plan (`free`, `pro`, `enterprise`,
    /// `selfhost`), once verification read it.
    public let workspacePlan: String?

    public init(baseUrl: String? = nil, checkedAtMs: Int64? = nil, plan: WorkspacePlan? = nil, state: WorkspaceState, usage: WorkspaceUsage? = nil, verification: Verification, workspaceId: String? = nil, workspaceName: String? = nil, workspacePlan: String? = nil) {
        self.baseUrl = baseUrl
        self.checkedAtMs = checkedAtMs
        self.plan = plan
        self.state = state
        self.usage = usage
        self.verification = verification
        self.workspaceId = workspaceId
        self.workspaceName = workspaceName
        self.workspacePlan = workspacePlan
    }

    enum CodingKeys: String, CodingKey {
        case baseUrl = "base_url"
        case checkedAtMs = "checked_at_ms"
        case plan
        case state
        case usage
        case verification
        case workspaceId = "workspace_id"
        case workspaceName = "workspace_name"
        case workspacePlan = "workspace_plan"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.baseUrl = try c.decodeIfPresent(String.self, forKey: .baseUrl)
        self.checkedAtMs = try c.decodeIfPresent(Int64.self, forKey: .checkedAtMs)
        self.plan = try c.decodeIfPresent(WorkspacePlan.self, forKey: .plan)
        self.state = try c.decode(WorkspaceState.self, forKey: .state)
        self.usage = try c.decodeIfPresent(WorkspaceUsage.self, forKey: .usage)
        self.verification = try c.decode(Verification.self, forKey: .verification)
        self.workspaceId = try c.decodeIfPresent(String.self, forKey: .workspaceId)
        self.workspaceName = try c.decodeIfPresent(String.self, forKey: .workspaceName)
        self.workspacePlan = try c.decodeIfPresent(String.self, forKey: .workspacePlan)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.baseUrl, forKey: .baseUrl)
        try c.encode(self.checkedAtMs, forKey: .checkedAtMs)
        try c.encodeIfPresent(self.plan, forKey: .plan)
        try c.encode(self.state, forKey: .state)
        try c.encodeIfPresent(self.usage, forKey: .usage)
        try c.encode(self.verification, forKey: .verification)
        try c.encode(self.workspaceId, forKey: .workspaceId)
        try c.encode(self.workspaceName, forKey: .workspaceName)
        try c.encode(self.workspacePlan, forKey: .workspacePlan)
    }
}

/// How much of the plan the workspace uses, as far as this core has read:
/// agents from the full roster, humans from the member list. Absent
/// counters were not read yet.
public struct WorkspaceUsage: Codable, Equatable, Hashable, Sendable {
    public let agents: Int?
    public let humans: Int?

    public init(agents: Int? = nil, humans: Int? = nil) {
        self.agents = agents
        self.humans = humans
    }

    enum CodingKeys: String, CodingKey {
        case agents
        case humans
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agents = try c.decodeIfPresent(Int.self, forKey: .agents)
        self.humans = try c.decodeIfPresent(Int.self, forKey: .humans)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(self.agents, forKey: .agents)
        try c.encodeIfPresent(self.humans, forKey: .humans)
    }
}

/// One event the core published, by topic.
public enum CoreEvent: Sendable {
    case status(Status)
    case activity(ActivityLine)
    case shutdown(ShutdownNotice)
    case invalidated(Invalidation)
    case notify(CoreNotification)
    case signIn(SignInReport)

    /// The event `topic` carries, or nil for a topic or payload this build
    /// does not read.
    public static func decode(topic: String, data: Data) -> CoreEvent? {
        let decoder = JSONDecoder()
        switch Topic(rawValue: topic) {
        case .status: return (try? decoder.decode(Status.self, from: data)).map(CoreEvent.status)
        case .activity: return (try? decoder.decode(ActivityLine.self, from: data)).map(CoreEvent.activity)
        case .shutdown: return (try? decoder.decode(ShutdownNotice.self, from: data)).map(CoreEvent.shutdown)
        case .invalidated: return (try? decoder.decode(Invalidation.self, from: data)).map(CoreEvent.invalidated)
        case .notify: return (try? decoder.decode(CoreNotification.self, from: data)).map(CoreEvent.notify)
        case .signIn: return (try? decoder.decode(SignInReport.self, from: data)).map(CoreEvent.signIn)
        case .unknown: return nil
        }
    }
}

/// One typed call per method a pooled connection answers.
extension CoreClient {
    /// `diagnostics.requests`.
    @discardableResult
    public func diagnosticsRequests() async throws -> RequestLog {
        try await call(CoreMethod.diagnosticsRequests, NoParams())
    }

    /// `status.get`.
    @discardableResult
    public func statusGet() async throws -> Status {
        try await call(CoreMethod.statusGet, NoParams())
    }

    /// `workspace.refresh`.
    @discardableResult
    public func workspaceRefresh() async throws -> WorkspaceStatus {
        try await call(CoreMethod.workspaceRefresh, NoParams())
    }

    /// `workspace.verify`.
    @discardableResult
    public func workspaceVerify() async throws -> WorkspaceStatus {
        try await call(CoreMethod.workspaceVerify, NoParams())
    }

    /// `sessions.list`.
    @discardableResult
    public func sessionsList() async throws -> LocalSessions {
        try await call(CoreMethod.sessionsList, NoParams())
    }

    /// `sessions.title.capability`.
    @discardableResult
    public func sessionsTitleCapability(_ params: SessionTitleIdentity) async throws -> SessionTitleCapability {
        try await call(CoreMethod.sessionsTitleCapability, params)
    }

    /// `sessions.title.set`.
    @discardableResult
    public func sessionsTitleSet(_ params: SessionTitleSetParams) async throws -> SessionTitleUpdated {
        try await call(CoreMethod.sessionsTitleSet, params)
    }

    /// `sessions.managed.launch`.
    @discardableResult
    public func sessionsManagedLaunch(_ params: ManagedLaunchParams) async throws -> ManagedSessionStarted {
        try await call(CoreMethod.sessionsManagedLaunch, params)
    }

    /// `sessions.existing.register`.
    @discardableResult
    public func sessionsExistingRegister(_ params: ExistingRegisterParams) async throws -> ManagedSessionStarted {
        try await call(CoreMethod.sessionsExistingRegister, params)
    }

    /// `spawn.targets`.
    @discardableResult
    public func spawnTargets() async throws -> SpawnTargets {
        try await call(CoreMethod.spawnTargets, NoParams())
    }

    /// `spawn.invoke`.
    @discardableResult
    public func spawnInvoke(_ params: SpawnInvokeParams) async throws -> SpawnControlInvocation {
        try await call(CoreMethod.spawnInvoke, params)
    }

    /// `spawn.status`.
    @discardableResult
    public func spawnStatus(_ params: SpawnInvocationParams) async throws -> SpawnControlInvocation {
        try await call(CoreMethod.spawnStatus, params)
    }

    /// `spawn.release`.
    @discardableResult
    public func spawnRelease(_ params: SpawnReleaseParams) async throws -> SpawnControlInvocation {
        try await call(CoreMethod.spawnRelease, params)
    }

    /// `spawn.claim.retry`.
    @discardableResult
    public func spawnClaimRetry() async throws -> Done {
        try await call(CoreMethod.spawnClaimRetry, NoParams())
    }

    /// `agents.list`.
    @discardableResult
    public func agentsList() async throws -> Agents {
        try await call(CoreMethod.agentsList, NoParams())
    }

    /// `agents.register`.
    @discardableResult
    public func agentsRegister(_ params: RegisterParams) async throws -> Registered {
        try await call(CoreMethod.agentsRegister, params)
    }

    /// `agents.unregister`.
    @discardableResult
    public func agentsUnregister(_ params: NameParams) async throws -> Done {
        try await call(CoreMethod.agentsUnregister, params)
    }

    /// `agents.end`.
    @discardableResult
    public func agentsEnd(_ params: NameParams) async throws -> Done {
        try await call(CoreMethod.agentsEnd, params)
    }

    /// `agents.rename`.
    @discardableResult
    public func agentsRename(_ params: RenameParams) async throws -> Renamed {
        try await call(CoreMethod.agentsRename, params)
    }

    /// `agents.test_message`.
    @discardableResult
    public func agentsTestMessage(_ params: TestMessageParams) async throws -> TestMessageSent {
        try await call(CoreMethod.agentsTestMessage, params)
    }

    /// `agents.reply_setting`.
    @discardableResult
    public func agentsReplySetting(_ params: ReplySettingParams) async throws -> Done {
        try await call(CoreMethod.agentsReplySetting, params)
    }

    /// `agents.transcript`.
    @discardableResult
    public func agentsTranscript(_ params: AgentTranscriptParams) async throws -> LocalTranscriptPage {
        try await call(CoreMethod.agentsTranscript, params)
    }

    /// `agents.take_over`.
    @discardableResult
    public func agentsTakeOver(_ params: TakeOverParams) async throws -> TakenOver {
        try await call(CoreMethod.agentsTakeOver, params)
    }

    /// `agents.webhook.create`.
    @discardableResult
    public func agentsWebhookCreate(_ params: NameParams) async throws -> CreatedWebhook {
        try await call(CoreMethod.agentsWebhookCreate, params)
    }

    /// `agents.webhook.revoke`.
    @discardableResult
    public func agentsWebhookRevoke(_ params: NameParams) async throws -> RevokedWebhook {
        try await call(CoreMethod.agentsWebhookRevoke, params)
    }

    /// `agents.integrations.subscribe`.
    @discardableResult
    public func agentsIntegrationsSubscribe(_ params: IntegrationParams) async throws -> IntegrationChange {
        try await call(CoreMethod.agentsIntegrationsSubscribe, params)
    }

    /// `agents.integrations.unsubscribe`.
    @discardableResult
    public func agentsIntegrationsUnsubscribe(_ params: IntegrationParams) async throws -> IntegrationChange {
        try await call(CoreMethod.agentsIntegrationsUnsubscribe, params)
    }

    /// `agents.integrations.clean_up`.
    @discardableResult
    public func agentsIntegrationsCleanUp(_ params: IntegrationParams) async throws -> IntegrationChange {
        try await call(CoreMethod.agentsIntegrationsCleanUp, params)
    }

    /// `settings.get`.
    @discardableResult
    public func settingsGet() async throws -> SettingsValues {
        try await call(CoreMethod.settingsGet, NoParams())
    }

    /// `settings.set`.
    @discardableResult
    public func settingsSet(_ params: SettingsChange) async throws -> SettingsValues {
        try await call(CoreMethod.settingsSet, params)
    }

    /// `activity.list`.
    @discardableResult
    public func activityList(_ params: LimitParams) async throws -> ActivityLog {
        try await call(CoreMethod.activityList, params)
    }

    /// `claude_delivery.status`.
    @discardableResult
    public func claudeDeliveryStatus() async throws -> ClaudeDeliveryStatus {
        try await call(CoreMethod.claudeDeliveryStatus, NoParams())
    }

    /// `claude_delivery.restrict`.
    @discardableResult
    public func claudeDeliveryRestrict(_ params: ClaudeRestrictionParams) async throws -> Done {
        try await call(CoreMethod.claudeDeliveryRestrict, params)
    }

    /// `claude_delivery.session`.
    @discardableResult
    public func claudeDeliverySession(_ params: ClaudeSessionDeliveryParams) async throws -> Done {
        try await call(CoreMethod.claudeDeliverySession, params)
    }

    /// `claude_delivery.sender`.
    @discardableResult
    public func claudeDeliverySender(_ params: ClaudeSenderDeliveryParams) async throws -> Done {
        try await call(CoreMethod.claudeDeliverySender, params)
    }

    /// `claude_delivery.approve`.
    @discardableResult
    public func claudeDeliveryApprove(_ params: ClaudeHeldParams) async throws -> ClaudeDeliveryChanged {
        try await call(CoreMethod.claudeDeliveryApprove, params)
    }

    /// `claude_delivery.dismiss`.
    @discardableResult
    public func claudeDeliveryDismiss(_ params: ClaudeHeldParams) async throws -> ClaudeDeliveryChanged {
        try await call(CoreMethod.claudeDeliveryDismiss, params)
    }

    /// `openclaw.relay_tools.status`.
    @discardableResult
    public func openclawRelayToolsStatus() async throws -> OpenClawToolsStatus {
        try await call(CoreMethod.openclawRelayToolsStatus, NoParams())
    }

    /// `openclaw.relay_tools.connect`.
    @discardableResult
    public func openclawRelayToolsConnect() async throws -> OpenClawToolsConnect {
        try await call(CoreMethod.openclawRelayToolsConnect, NoParams())
    }

    /// `roster.list`.
    @discardableResult
    public func rosterList(_ params: RosterParams) async throws -> Roster {
        try await call(CoreMethod.rosterList, params)
    }

    /// `roster.get`.
    @discardableResult
    public func rosterGet(_ params: RecipientParams) async throws -> Recipient {
        try await call(CoreMethod.rosterGet, params)
    }

    /// `fleet.list`.
    @discardableResult
    public func fleetList() async throws -> FleetListing {
        try await call(CoreMethod.fleetList, NoParams())
    }

    /// `fleet.release`.
    @discardableResult
    public func fleetRelease(_ params: ReleaseParams) async throws -> Done {
        try await call(CoreMethod.fleetRelease, params)
    }

    /// `messages.conversations`.
    @discardableResult
    public func messagesConversations() async throws -> Conversations {
        try await call(CoreMethod.messagesConversations, NoParams())
    }

    /// `messages.history`.
    @discardableResult
    public func messagesHistory(_ params: HistoryParams) async throws -> History {
        try await call(CoreMethod.messagesHistory, params)
    }

    /// `messages.send`.
    @discardableResult
    public func messagesSend(_ params: SendParams) async throws -> SentMessage {
        try await call(CoreMethod.messagesSend, params)
    }

    /// `messages.inbox`.
    @discardableResult
    public func messagesInbox() async throws -> MessageInbox {
        try await call(CoreMethod.messagesInbox, NoParams())
    }

    /// `messages.mark_read`.
    @discardableResult
    public func messagesMarkRead(_ params: MarkReadParams) async throws -> Done {
        try await call(CoreMethod.messagesMarkRead, params)
    }

    /// `people.list`.
    @discardableResult
    public func peopleList() async throws -> People {
        try await call(CoreMethod.peopleList, NoParams())
    }

    /// `links.parse`.
    @discardableResult
    public func linksParse(_ params: LinkParams) async throws -> DeepLink {
        try await call(CoreMethod.linksParse, params)
    }

    /// `account.status`; only a core built with an account answers it.
    @discardableResult
    public func accountStatus() async throws -> SignInReport {
        try await call(CoreMethod.accountStatus, NoParams())
    }

    /// `account.mcp_headers`; only a core built with an account answers it.
    @discardableResult
    public func accountMcpHeaders(_ params: McpHeadersParams) async throws -> McpHeaders {
        try await call(CoreMethod.accountMcpHeaders, params)
    }

    /// `account.feed_headers`; only a core built with an account answers it.
    @discardableResult
    public func accountFeedHeaders(_ params: FeedHeadersParams) async throws -> FeedHeaders {
        try await call(CoreMethod.accountFeedHeaders, params)
    }

    /// `account.sign_in`; only a core built with an account answers it.
    @discardableResult
    public func accountSignIn(_ params: SignInRequest) async throws -> SignInReport {
        try await call(CoreMethod.accountSignIn, params)
    }

    /// `account.login_config`; only a core built with an account answers it.
    @discardableResult
    public func accountLoginConfig() async throws -> LoginConfig {
        try await call(CoreMethod.accountLoginConfig, NoParams())
    }

    /// `account.select_workspace`; only a core built with an account answers it.
    @discardableResult
    public func accountSelectWorkspace(_ params: ConnectWorkspaceParams) async throws -> Done {
        try await call(CoreMethod.accountSelectWorkspace, params)
    }

    /// `account.sign_in.cancel`; only a core built with an account answers it.
    @discardableResult
    public func accountSignInCancel() async throws -> Done {
        try await call(CoreMethod.accountSignInCancel, NoParams())
    }

    /// `account.sign_out`; only a core built with an account answers it.
    @discardableResult
    public func accountSignOut() async throws -> Done {
        try await call(CoreMethod.accountSignOut, NoParams())
    }

    /// `account.connect_workspace`; only a core built with an account answers it.
    @discardableResult
    public func accountConnectWorkspace(_ params: ConnectWorkspaceParams) async throws -> WorkspaceStatus {
        try await call(CoreMethod.accountConnectWorkspace, params)
    }

    /// `uploader.status`; only a core built with an account answers it.
    @discardableResult
    public func uploaderStatus() async throws -> UploaderStatus {
        try await call(CoreMethod.uploaderStatus, NoParams())
    }

    /// `uploader.start`; only a core built with an account answers it.
    @discardableResult
    public func uploaderStart() async throws -> UploaderStarted {
        try await call(CoreMethod.uploaderStart, NoParams())
    }

    /// `uploader.pause`; only a core built with an account answers it.
    @discardableResult
    public func uploaderPause() async throws -> UploaderPaused {
        try await call(CoreMethod.uploaderPause, NoParams())
    }

    /// `uploader.resume`; only a core built with an account answers it.
    @discardableResult
    public func uploaderResume() async throws -> UploaderPaused {
        try await call(CoreMethod.uploaderResume, NoParams())
    }

    /// `uploader.retry`; only a core built with an account answers it.
    @discardableResult
    public func uploaderRetry() async throws -> UploadsRetried {
        try await call(CoreMethod.uploaderRetry, NoParams())
    }

    /// `uploader.compact`; only a core built with an account answers it.
    @discardableResult
    public func uploaderCompact() async throws -> JournalCompacted {
        try await call(CoreMethod.uploaderCompact, NoParams())
    }

    /// `claude_cloud.sign_in`; only a core built with an account answers it.
    @discardableResult
    public func claudeCloudSignIn() async throws -> Done {
        try await call(CoreMethod.claudeCloudSignIn, NoParams())
    }

    /// `claude_account.add`; only a core built with an account answers it.
    @discardableResult
    public func claudeAccountAdd() async throws -> ClaudeAccountAdded {
        try await call(CoreMethod.claudeAccountAdd, NoParams())
    }

    /// `codex_account.add`; only a core built with an account answers it.
    @discardableResult
    public func codexAccountAdd() async throws -> CodexAccountAdded {
        try await call(CoreMethod.codexAccountAdd, NoParams())
    }

    /// `provider_account.add`; only a core built with an account answers it.
    @discardableResult
    public func providerAccountAdd(_ params: ProviderAccountParams) async throws -> ProviderAccountAdded {
        try await call(CoreMethod.providerAccountAdd, params)
    }

    /// `accounts.usage`; only a core built with an account answers it.
    @discardableResult
    public func accountsUsage(_ params: AccountsUsageParams) async throws -> AccountsUsage {
        try await call(CoreMethod.accountsUsage, params)
    }

    /// `uploader.disconnect`; only a core built with an account answers it.
    @discardableResult
    public func uploaderDisconnect() async throws -> UploaderDisconnected {
        try await call(CoreMethod.uploaderDisconnect, NoParams())
    }

    /// `uploader.sharing.set`; only a core built with an account answers it.
    @discardableResult
    public func uploaderSharingSet(_ params: SharingParams) async throws -> SharingChanged {
        try await call(CoreMethod.uploaderSharingSet, params)
    }

    /// `uploader.sharing.preview`; only a core built with an account answers it.
    @discardableResult
    public func uploaderSharingPreview(_ params: SharingParams) async throws -> SharingChanged {
        try await call(CoreMethod.uploaderSharingPreview, params)
    }

    /// `uploader.sessions.list`; only a core built with an account answers it.
    @discardableResult
    public func uploaderSessionsList(_ params: LimitParams) async throws -> UploadSessions {
        try await call(CoreMethod.uploaderSessionsList, params)
    }

    /// `uploader.sessions.facets`; only a core built with an account answers it.
    @discardableResult
    public func uploaderSessionsFacets(_ params: SessionFacetParams) async throws -> SessionFacetsPage {
        try await call(CoreMethod.uploaderSessionsFacets, params)
    }

    /// `uploader.sessions.query`; only a core built with an account answers it.
    @discardableResult
    public func uploaderSessionsQuery(_ params: SessionQueryParams) async throws -> SessionQueryPage {
        try await call(CoreMethod.uploaderSessionsQuery, params)
    }

    /// `uploader.sessions.preview`; only a core built with an account answers it.
    @discardableResult
    public func uploaderSessionsPreview(_ params: PreviewParams) async throws -> UploadPreview {
        try await call(CoreMethod.uploaderSessionsPreview, params)
    }

    /// `uploader.sessions.include`; only a core built with an account answers it.
    @discardableResult
    public func uploaderSessionsInclude(_ params: SessionKeysParams) async throws -> SessionsUpdated {
        try await call(CoreMethod.uploaderSessionsInclude, params)
    }

    /// `uploader.sessions.reset`; only a core built with an account answers it.
    @discardableResult
    public func uploaderSessionsReset(_ params: ResetSessionsParams) async throws -> SessionsReset {
        try await call(CoreMethod.uploaderSessionsReset, params)
    }

    /// `uploader.sessions.delete`; only a core built with an account answers it.
    @discardableResult
    public func uploaderSessionsDelete(_ params: SessionKeysParams) async throws -> SessionsUpdated {
        try await call(CoreMethod.uploaderSessionsDelete, params)
    }

    /// `uploader.sessions.exclude`; only a core built with an account answers it.
    @discardableResult
    public func uploaderSessionsExclude(_ params: SessionKeysParams) async throws -> SessionsUpdated {
        try await call(CoreMethod.uploaderSessionsExclude, params)
    }

    /// `sessions.transcript`; only a core built with an account answers it.
    @discardableResult
    public func sessionsTranscript(_ params: LocalTranscriptParams) async throws -> LocalTranscriptPage {
        try await call(CoreMethod.sessionsTranscript, params)
    }

    /// `tools.status`; only a core built with an account answers it.
    @discardableResult
    public func toolsStatus() async throws -> ToolsReport {
        try await call(CoreMethod.toolsStatus, NoParams())
    }

    /// `tools.check`; only a core built with an account answers it.
    @discardableResult
    public func toolsCheck() async throws -> ToolsReport {
        try await call(CoreMethod.toolsCheck, NoParams())
    }

    /// `tools.select`; only a core built with an account answers it.
    @discardableResult
    public func toolsSelect(_ params: ToolsSelectParams) async throws -> ToolsReport {
        try await call(CoreMethod.toolsSelect, params)
    }

    /// `tools.manage`; only a core built with an account answers it.
    @discardableResult
    public func toolsManage(_ params: ToolsManageParams) async throws -> ToolsReport {
        try await call(CoreMethod.toolsManage, params)
    }

    /// `telemetry.record`; only a core built with an account answers it.
    @discardableResult
    public func telemetryRecord(_ params: TelemetryEvent) async throws -> Done {
        try await call(CoreMethod.telemetryRecord, params)
    }

    /// `cursor_cloud.models.list`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudModelsList() async throws -> CursorCloudModels {
        try await call(CoreMethod.cursorCloudModelsList, NoParams())
    }

    /// `cursor_cloud.repositories.list`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudRepositoriesList() async throws -> CursorCloudRepositories {
        try await call(CoreMethod.cursorCloudRepositoriesList, NoParams())
    }

    /// `cursor_cloud.environments.list`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudEnvironmentsList(_ params: CursorCloudEnvironmentsListParams) async throws -> CursorCloudEnvironments {
        try await call(CoreMethod.cursorCloudEnvironmentsList, params)
    }

    /// `cursor_cloud.agents.list`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudAgentsList(_ params: CursorCloudAgentsListParams) async throws -> CursorCloudAgents {
        try await call(CoreMethod.cursorCloudAgentsList, params)
    }

    /// `cursor_cloud.agents.spawn`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudAgentsSpawn(_ params: CursorCloudAgentSpawnParams) async throws -> CursorCloudAgent {
        try await call(CoreMethod.cursorCloudAgentsSpawn, params)
    }

    /// `cursor_cloud.agents.get`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudAgentsGet(_ params: CursorCloudAgentParams) async throws -> CursorCloudAgent {
        try await call(CoreMethod.cursorCloudAgentsGet, params)
    }

    /// `cursor_cloud.agents.attach`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudAgentsAttach(_ params: CursorCloudAgentParams) async throws -> CursorCloudAgent {
        try await call(CoreMethod.cursorCloudAgentsAttach, params)
    }

    /// `cursor_cloud.runs.create`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudRunsCreate(_ params: CursorCloudRunCreateParams) async throws -> CursorCloudRun {
        try await call(CoreMethod.cursorCloudRunsCreate, params)
    }

    /// `cursor_cloud.runs.list`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudRunsList(_ params: CursorCloudRunsListParams) async throws -> CursorCloudRuns {
        try await call(CoreMethod.cursorCloudRunsList, params)
    }

    /// `cursor_cloud.runs.get`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudRunsGet(_ params: CursorCloudRunParams) async throws -> CursorCloudRun {
        try await call(CoreMethod.cursorCloudRunsGet, params)
    }

    /// `cursor_cloud.runs.cancel`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudRunsCancel(_ params: CursorCloudRunParams) async throws -> CursorCloudRun {
        try await call(CoreMethod.cursorCloudRunsCancel, params)
    }

    /// `cursor_cloud.agents.archive`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudAgentsArchive(_ params: CursorCloudAgentParams) async throws -> CursorCloudLifecycle {
        try await call(CoreMethod.cursorCloudAgentsArchive, params)
    }

    /// `cursor_cloud.agents.unarchive`; only a core built with an account answers it.
    @discardableResult
    public func cursorCloudAgentsUnarchive(_ params: CursorCloudAgentParams) async throws -> CursorCloudLifecycle {
        try await call(CoreMethod.cursorCloudAgentsUnarchive, params)
    }

    /// `replicas.environments.list`; only a core built with an account answers it.
    @discardableResult
    public func replicasEnvironmentsList() async throws -> ReplicasEnvironments {
        try await call(CoreMethod.replicasEnvironmentsList, NoParams())
    }

    /// `replicas.spawn`; only a core built with an account answers it.
    @discardableResult
    public func replicasSpawn(_ params: ReplicasSpawnParams) async throws -> ReplicasSpawn {
        try await call(CoreMethod.replicasSpawn, params)
    }

    /// `replicas.spawn.get`; only a core built with an account answers it.
    @discardableResult
    public func replicasSpawnGet(_ params: ReplicasSpawnGetParams) async throws -> ReplicasSpawn {
        try await call(CoreMethod.replicasSpawnGet, params)
    }

    /// `replicas.release`; only a core built with an account answers it.
    @discardableResult
    public func replicasRelease(_ params: ReplicasSpawnGetParams) async throws -> ReplicasReleased {
        try await call(CoreMethod.replicasRelease, params)
    }

    /// `capy.projects.list`; only a core built with an account answers it.
    @discardableResult
    public func capyProjectsList(_ params: CapyProjectsParams) async throws -> CapyProjects {
        try await call(CoreMethod.capyProjectsList, params)
    }

    /// `capy.threads.spawn`; only a core built with an account answers it.
    @discardableResult
    public func capyThreadsSpawn(_ params: CapyThreadSpawnParams) async throws -> CapyThreadSpawn {
        try await call(CoreMethod.capyThreadsSpawn, params)
    }

    /// `capy.threads.get`; only a core built with an account answers it.
    @discardableResult
    public func capyThreadsGet(_ params: CapyThreadSpawnGetParams) async throws -> CapyThreadSpawn {
        try await call(CoreMethod.capyThreadsGet, params)
    }

    /// `sessions.overview.get`; only a core built with an account answers it.
    @discardableResult
    public func sessionsOverviewGet(_ params: SessionOverviewParams) async throws -> JSONValue {
        try await call(CoreMethod.sessionsOverviewGet, params)
    }

    /// `sessions.overview.request`; only a core built with an account answers it.
    @discardableResult
    public func sessionsOverviewRequest(_ params: SessionOverviewParams) async throws -> JSONValue {
        try await call(CoreMethod.sessionsOverviewRequest, params)
    }

    /// `sessions.overview.events`; only a core built with an account answers it.
    @discardableResult
    public func sessionsOverviewEvents(_ params: SessionOverviewParams) async throws -> JSONValue {
        try await call(CoreMethod.sessionsOverviewEvents, params)
    }

    /// `sessions.cloud_transcript`; only a core built with an account answers it.
    @discardableResult
    public func sessionsCloudTranscript(_ params: CloudTranscriptParams) async throws -> CloudTranscriptPage {
        try await call(CoreMethod.sessionsCloudTranscript, params)
    }

    /// `sessions.tags`; only a core built with an account answers it.
    @discardableResult
    public func sessionsTags(_ params: SessionTagsParams) async throws -> SessionTagsAnswer {
        try await call(CoreMethod.sessionsTags, params)
    }

    /// `sessions.access_groups.list`; only a core built with an account answers it.
    @discardableResult
    public func sessionsAccessGroupsList(_ params: SessionAccessGroupsParams) async throws -> SessionAccessGroupsAnswer {
        try await call(CoreMethod.sessionsAccessGroupsList, params)
    }

    /// `sessions.access_groups.directory`; only a core built with an account answers it.
    @discardableResult
    public func sessionsAccessGroupsDirectory(_ params: SessionAccessGroupsParams) async throws -> SessionAccessGroupsAnswer {
        try await call(CoreMethod.sessionsAccessGroupsDirectory, params)
    }

    /// `sessions.access_groups.add`; only a core built with an account answers it.
    @discardableResult
    public func sessionsAccessGroupsAdd(_ params: SessionAccessGroupAddParams) async throws -> SessionAccessGroupsAnswer {
        try await call(CoreMethod.sessionsAccessGroupsAdd, params)
    }

    /// `sessions.access_groups.remove`; only a core built with an account answers it.
    @discardableResult
    public func sessionsAccessGroupsRemove(_ params: SessionAccessGroupRemoveParams) async throws -> SessionAccessGroupsAnswer {
        try await call(CoreMethod.sessionsAccessGroupsRemove, params)
    }

    /// `sessions.audience`; only a core built with an account answers it.
    @discardableResult
    public func sessionsAudience(_ params: SessionAudienceParams) async throws -> SessionAudienceAnswer {
        try await call(CoreMethod.sessionsAudience, params)
    }

    /// `sessions.audience.change`; only a core built with an account answers it.
    @discardableResult
    public func sessionsAudienceChange(_ params: SessionAudienceChange) async throws -> SessionAudienceAnswer {
        try await call(CoreMethod.sessionsAudienceChange, params)
    }

    /// `sessions.audience.labels`; only a core built with an account answers it.
    @discardableResult
    public func sessionsAudienceLabels(_ params: SessionAudienceLabelsParams) async throws -> SessionAudienceLabels {
        try await call(CoreMethod.sessionsAudienceLabels, params)
    }

    /// `directory_groups.list`; only a core built with an account answers it.
    @discardableResult
    public func directoryGroupsList() async throws -> DirectoryGroupsAnswer {
        try await call(CoreMethod.directoryGroupsList, NoParams())
    }

    /// `directory_groups.create`; only a core built with an account answers it.
    @discardableResult
    public func directoryGroupsCreate(_ params: DirectoryGroupCreateParams) async throws -> DirectoryGroupsAnswer {
        try await call(CoreMethod.directoryGroupsCreate, params)
    }

    /// `directory_groups.rename`; only a core built with an account answers it.
    @discardableResult
    public func directoryGroupsRename(_ params: DirectoryGroupRenameParams) async throws -> DirectoryGroupsAnswer {
        try await call(CoreMethod.directoryGroupsRename, params)
    }

    /// `directory_groups.retire`; only a core built with an account answers it.
    @discardableResult
    public func directoryGroupsRetire(_ params: DirectoryGroupParams) async throws -> DirectoryGroupsAnswer {
        try await call(CoreMethod.directoryGroupsRetire, params)
    }

    /// `directory_groups.members`; only a core built with an account answers it.
    @discardableResult
    public func directoryGroupsMembers(_ params: DirectoryGroupParams) async throws -> DirectoryGroupMembersAnswer {
        try await call(CoreMethod.directoryGroupsMembers, params)
    }

    /// `directory_groups.members.add`; only a core built with an account answers it.
    @discardableResult
    public func directoryGroupsMembersAdd(_ params: DirectoryGroupMemberParams) async throws -> DirectoryGroupMembersAnswer {
        try await call(CoreMethod.directoryGroupsMembersAdd, params)
    }

    /// `directory_groups.members.remove`; only a core built with an account answers it.
    @discardableResult
    public func directoryGroupsMembersRemove(_ params: DirectoryGroupMemberParams) async throws -> DirectoryGroupMembersAnswer {
        try await call(CoreMethod.directoryGroupsMembersRemove, params)
    }

    /// `login_item.set`; only a core built with an account answers it.
    @discardableResult
    public func loginItemSet(_ params: LoginItemParams) async throws -> Done {
        try await call(CoreMethod.loginItemSet, params)
    }

    /// `login_item.status`; only a core built with an account answers it.
    @discardableResult
    public func loginItemStatus() async throws -> LoginItemState {
        try await call(CoreMethod.loginItemStatus, NoParams())
    }

    /// `coordination_advisories.status`; only a core built with an account answers it.
    @discardableResult
    public func coordinationAdvisoriesStatus() async throws -> CoordinationAdvisoriesState {
        try await call(CoreMethod.coordinationAdvisoriesStatus, NoParams())
    }

    /// `coordination_advisories.set`; only a core built with an account answers it.
    @discardableResult
    public func coordinationAdvisoriesSet(_ params: CoordinationAdvisoriesParams) async throws -> CoordinationAdvisoriesState {
        try await call(CoreMethod.coordinationAdvisoriesSet, params)
    }

    /// `coordination_advisories.notifications.set`; only a core built with an account answers it.
    @discardableResult
    public func coordinationAdvisoriesNotificationsSet(_ params: CoordinationAdvisoriesParams) async throws -> CoordinationAdvisoriesState {
        try await call(CoreMethod.coordinationAdvisoriesNotificationsSet, params)
    }

    /// `coordination_advisories.notifications.display`; only a core built with an account answers it.
    @discardableResult
    public func coordinationAdvisoriesNotificationsDisplay(_ params: CoordinationNotificationsDisplayParams) async throws -> CoordinationAdvisoriesState {
        try await call(CoreMethod.coordinationAdvisoriesNotificationsDisplay, params)
    }

    /// `owner_inbox.status`; only a core built with an account answers it.
    @discardableResult
    public func ownerInboxStatus() async throws -> OwnerInboxState {
        try await call(CoreMethod.ownerInboxStatus, NoParams())
    }

    /// `owner_inbox.answer`; only a core built with an account answers it.
    @discardableResult
    public func ownerInboxAnswer(_ params: OwnerInboxAnswerParams) async throws -> OwnerInboxState {
        try await call(CoreMethod.ownerInboxAnswer, params)
    }

    /// `owner_inbox.decide`; only a core built with an account answers it.
    @discardableResult
    public func ownerInboxDecide(_ params: OwnerInboxDecideParams) async throws -> OwnerInboxDecided {
        try await call(CoreMethod.ownerInboxDecide, params)
    }

    /// `chat.conversation`; only a core built with an account answers it.
    @discardableResult
    public func chatConversation() async throws -> ChatConversation {
        try await call(CoreMethod.chatConversation, NoParams())
    }

    /// `chat.send`; only a core built with an account answers it.
    @discardableResult
    public func chatSend(_ params: ChatSendParams) async throws -> ChatAnswer {
        try await call(CoreMethod.chatSend, params)
    }

    /// `chat.clear`; only a core built with an account answers it.
    @discardableResult
    public func chatClear() async throws -> ChatConversation {
        try await call(CoreMethod.chatClear, NoParams())
    }

    /// `chat.act`; only a core built with an account answers it.
    @discardableResult
    public func chatAct(_ params: ActParams) async throws -> ActResult {
        try await call(CoreMethod.chatAct, params)
    }

    /// `chat.history`; only a core built with an account answers it.
    @discardableResult
    public func chatHistory(_ params: ChatHistoryParams) async throws -> HistoryPage {
        try await call(CoreMethod.chatHistory, params)
    }

    /// `chat.projects`; only a core built with an account answers it.
    @discardableResult
    public func chatProjects() async throws -> ProjectsState {
        try await call(CoreMethod.chatProjects, NoParams())
    }

    /// `chat.projects.refresh`; only a core built with an account answers it.
    @discardableResult
    public func chatProjectsRefresh() async throws -> ProjectsState {
        try await call(CoreMethod.chatProjectsRefresh, NoParams())
    }

    /// `chat.push`; only a core built with an account answers it.
    @discardableResult
    public func chatPush(_ params: PushParams) async throws -> PushResult {
        try await call(CoreMethod.chatPush, params)
    }

    /// `work_groups.read`; only a core built with an account answers it.
    @discardableResult
    public func workGroupsRead() async throws -> WorkGroupsAnswer {
        try await call(CoreMethod.workGroupsRead, NoParams())
    }

    /// `tasks.tree`; only a core built with an account answers it.
    @discardableResult
    public func tasksTree() async throws -> TaskTreeAnswer {
        try await call(CoreMethod.tasksTree, NoParams())
    }

    /// `skip_panel.state`; only a core built with an account answers it.
    @discardableResult
    public func skipPanelState() async throws -> SkipPanelState {
        try await call(CoreMethod.skipPanelState, NoParams())
    }

    /// `skip_panel.set_enabled`; only a core built with an account answers it.
    @discardableResult
    public func skipPanelSetEnabled(_ params: SkipEnabledParams) async throws -> SkipPanelState {
        try await call(CoreMethod.skipPanelSetEnabled, params)
    }

    /// `skip_panel.ask`; only a core built with an account answers it.
    @discardableResult
    public func skipPanelAsk(_ params: SkipAskParams) async throws -> SkipAnswer {
        try await call(CoreMethod.skipPanelAsk, params)
    }

    /// `skip_panel.voice_state`; only a core built with an account answers it.
    @discardableResult
    public func skipPanelVoiceState() async throws -> SkipVoiceState {
        try await call(CoreMethod.skipPanelVoiceState, NoParams())
    }

    /// `skip_panel.voice_start`; only a core built with an account answers it.
    @discardableResult
    public func skipPanelVoiceStart(_ params: SkipVoiceStartParams) async throws -> SkipVoiceCall {
        try await call(CoreMethod.skipPanelVoiceStart, params)
    }

    /// `skip_panel.voice_usage`; only a core built with an account answers it.
    @discardableResult
    public func skipPanelVoiceUsage(_ params: SkipVoiceUsageParams) async throws -> SkipVoiceUsage {
        try await call(CoreMethod.skipPanelVoiceUsage, params)
    }

    /// `skip_panel.ask_stream`; only a core built with an account answers it.
    @discardableResult
    public func skipPanelAskStream(_ params: SkipAskParams) async throws -> SkipAskStream {
        try await call(CoreMethod.skipPanelAskStream, params)
    }

    /// `skip_panel.ask_read`; only a core built with an account answers it.
    @discardableResult
    public func skipPanelAskRead(_ params: SkipAskReadParams) async throws -> SkipAskProgress {
        try await call(CoreMethod.skipPanelAskRead, params)
    }

    /// `skip_panel.ask_cancel`; only a core built with an account answers it.
    @discardableResult
    public func skipPanelAskCancel(_ params: SkipAskCancelParams) async throws -> Done {
        try await call(CoreMethod.skipPanelAskCancel, params)
    }

    /// `contractors.status`; only a core built with an account answers it.
    @discardableResult
    public func contractorsStatus() async throws -> ContractorStatus {
        try await call(CoreMethod.contractorsStatus, NoParams())
    }

    /// `contractors.refresh`; only a core built with an account answers it.
    @discardableResult
    public func contractorsRefresh() async throws -> ContractorStatus {
        try await call(CoreMethod.contractorsRefresh, NoParams())
    }

    /// `contractors.propose`; only a core built with an account answers it.
    @discardableResult
    public func contractorsPropose(_ params: ProposeParams) async throws -> Proposal {
        try await call(CoreMethod.contractorsPropose, params)
    }

    /// `contractors.approve`; only a core built with an account answers it.
    @discardableResult
    public func contractorsApprove(_ params: ApproveParams) async throws -> GrantResult {
        try await call(CoreMethod.contractorsApprove, params)
    }

    /// `contractors.revoke`; only a core built with an account answers it.
    @discardableResult
    public func contractorsRevoke(_ params: RevokeParams) async throws -> Done {
        try await call(CoreMethod.contractorsRevoke, params)
    }

    /// `contractors.dismiss`; only a core built with an account answers it.
    @discardableResult
    public func contractorsDismiss(_ params: DismissParams) async throws -> ContractorStatus {
        try await call(CoreMethod.contractorsDismiss, params)
    }

    /// `spawn_callers.list`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersList(_ params: CallerListParams) async throws -> CallerList {
        try await call(CoreMethod.spawnCallersList, params)
    }

    /// `spawn_callers.provision`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersProvision(_ params: CallerProvisionParams) async throws -> CallerProvisioned {
        try await call(CoreMethod.spawnCallersProvision, params)
    }

    /// `spawn_callers.rotate`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersRotate(_ params: CallerRotateParams) async throws -> CallerRotated {
        try await call(CoreMethod.spawnCallersRotate, params)
    }

    /// `spawn_callers.set_enabled`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersSetEnabled(_ params: CallerEnabledParams) async throws -> CallerChanged {
        try await call(CoreMethod.spawnCallersSetEnabled, params)
    }

    /// `spawn_callers.revoke`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersRevoke(_ params: CallerIdParams) async throws -> Done {
        try await call(CoreMethod.spawnCallersRevoke, params)
    }

    /// `spawn_callers.decide`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersDecide(_ params: CallerDecideParams) async throws -> CallerDecided {
        try await call(CoreMethod.spawnCallersDecide, params)
    }

    /// `spawn_callers.identity`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersIdentity(_ params: CallerAuthParams) async throws -> CallerIdentity {
        try await call(CoreMethod.spawnCallersIdentity, params)
    }

    /// `spawn_callers.inbox.open`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersInboxOpen(_ params: InboxOpenParams) async throws -> InboxOpened {
        try await call(CoreMethod.spawnCallersInboxOpen, params)
    }

    /// `spawn_callers.inbox.next`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersInboxNext(_ params: InboxNextParams) async throws -> InboxNext {
        try await call(CoreMethod.spawnCallersInboxNext, params)
    }

    /// `spawn_callers.inbox.ack`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersInboxAck(_ params: InboxSettleParams) async throws -> InboxSettled {
        try await call(CoreMethod.spawnCallersInboxAck, params)
    }

    /// `spawn_callers.inbox.fail`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersInboxFail(_ params: InboxSettleParams) async throws -> InboxSettled {
        try await call(CoreMethod.spawnCallersInboxFail, params)
    }

    /// `spawn_callers.inbox.close`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersInboxClose(_ params: InboxIteratorParams) async throws -> Done {
        try await call(CoreMethod.spawnCallersInboxClose, params)
    }

    /// `spawn_callers.disconnect`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersDisconnect(_ params: CallerAuthParams) async throws -> Done {
        try await call(CoreMethod.spawnCallersDisconnect, params)
    }

    /// `spawn_callers.challenge`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersChallenge(_ params: CallerChallengeParams) async throws -> CallerChallenge {
        try await call(CoreMethod.spawnCallersChallenge, params)
    }

    /// `spawn_callers.authenticate`; only a core built with an account answers it.
    @discardableResult
    public func spawnCallersAuthenticate(_ params: CallerAuthenticateParams) async throws -> CallerBound {
        try await call(CoreMethod.spawnCallersAuthenticate, params)
    }

    /// `sessions.location`.
    @discardableResult
    public func sessionsLocation(_ params: SessionTitleIdentity) async throws -> SessionLocationReport {
        try await call(CoreMethod.sessionsLocation, params)
    }

    /// `sessions.open_plan`.
    @discardableResult
    public func sessionsOpenPlan(_ params: SessionOpenRequest) async throws -> SessionOpenPlan {
        try await call(CoreMethod.sessionsOpenPlan, params)
    }
}
