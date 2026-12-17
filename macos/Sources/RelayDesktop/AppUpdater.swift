import AppKit
import Foundation
import Observation
import RelayDesktopCore

enum AppUpdateState: Equatable {
    case idle
    case checking
    case upToDate(Date)
    case available(AppRelease)
    case downloading(AppRelease)
    case installing(AppRelease)
    case unavailable(String)
    case failed(String)
}

@MainActor
@Observable
final class AppUpdater {
    static let shared = AppUpdater()
    @ObservationIgnored var telemetryTimeoutNanoseconds: UInt64 = 3_000_000_000
    @ObservationIgnored var recordTelemetry: (TelemetryEvent) async -> Void = { _ in }
    /// The signed-in account's headers for one request to a cloud feed on
    /// the given site (`account.feed_headers`); nil when signed out or the
    /// core cannot supply them, which asks the user to sign in.
    @ObservationIgnored var feedHeaders: (String) async -> [String: String]? = { _ in nil }
    /// For an automatic install (`AppAutoInstall`): why updating now would
    /// stop agents, or nil; whether a spawn is in flight and whether an
    /// upload is being handed over; whether the person uses the app; and
    /// the notification to send, with Later when an install is scheduled.
    /// Each is read again just before the install starts and before it quits.
    @ObservationIgnored var restartStopsAgents: @MainActor () -> String? = { nil }
    @ObservationIgnored var handover: @MainActor () async -> (spawning: Bool, uploading: Bool) = { (false, false) }
    @ObservationIgnored var windowInUse: @MainActor () -> Bool = { NSApp.isActive }
    @ObservationIgnored var notify: @MainActor (_ body: String, _ scheduled: Bool) -> Void = { _, _ in }
    /// What the automatic install says under an available update.
    private(set) var automaticInstallMessage: String?
    /// The version an automatic install waits to install, which offers Later.
    private(set) var automaticInstallVersion: String?
    /// The version downloaded and verified ahead, waiting for Update now.
    private(set) var readyVersion: String?
    /// Set by the notification's Update now: Software updates asks to
    /// confirm the update, as its Update button does.
    var confirmsUpdate = false
    @ObservationIgnored private(set) var schedule = AppAutoInstall.Schedule()
    @ObservationIgnored private var automaticInstallTask: Task<Void, Never>?

    private(set) var state: AppUpdateState = .idle
    var automaticallyChecksForUpdates: Bool {
        didSet {
            defaults.set(automaticallyChecksForUpdates, forKey: Self.automaticChecksKey)
            // Turned on: a check that is due runs now, not at the next wake.
            if automaticallyChecksForUpdates && !oldValue { Task { await checkAutomaticallyIfNeeded() } }
        }
    }
    var includeBetaReleases: Bool {
        didSet {
            guard includeBetaReleases != oldValue else { return }
            defaults.set(includeBetaReleases, forKey: Self.betaReleasesKey)
            defaults.removeObject(forKey: Self.lastCheckKey)
            defaults.removeObject(forKey: Self.cachedReleaseKey)
            defaults.removeObject(forKey: Self.cachedNoReleaseKey)
            defaults.removeObject(forKey: Self.cachedWriterKey)
            state = .idle
        }
    }

    private static let betaReleasesKey = "includeBetaAppReleases"
    private static let cachedChannelKey = "cachedAppUpdateIncludesBeta"
    private static let automaticChecksKey = "automaticallyChecksForAppUpdates"
    private static let lastCheckKey = "lastAppUpdateCheck"
    private static let cachedReleaseKey = "cachedAppUpdateRelease"
    /// Set when the last check found no newer release in a cloud feed, which
    /// names none to cache: a relaunch restores it as up to date.
    private static let cachedNoReleaseKey = "cachedAppUpdateFoundNoRelease"
    /// The app version and macOS major that chose the cached release's disk
    /// image. A cache from any other pair is discarded at launch: an older
    /// app may have cached an image this version's floor logic would not
    /// pick, such as the unfloored name that holds the updater bridge.
    private static let cachedWriterKey = "cachedAppUpdateWriter"
    private static let automaticCheckInterval: TimeInterval = 24 * 60 * 60
    /// A check that failed, or could not run, is tried again this soon.
    private static let automaticCheckRetryInterval: TimeInterval = 15 * 60

    private let defaults: UserDefaults
    private let session: URLSession
    private let now: () -> Date
    private let currentVersion: String
    /// The GitHub repository whose releases are checked: the one this
    /// build was made for (Resources/releases-repository.txt).
    private let releasesRepository: String
    /// Where this build's releases come from (Resources/release-feed.txt):
    /// `releasesRepository`'s releases, or the site's signed feed (`cloud`).
    private let releaseFeed: String
    /// The first part of this build's asset names (Resources/asset-prefix.txt).
    private let assetPrefix: String
    /// The cloud feed's key (Resources/feed-public-key.txt).
    private let feedPublicKey: String
    /// The site whose feed a cloud build reads: the one it was made for.
    private let site: String
    /// The product name the sign-in and entitlement messages say.
    private let productName: String
    private let macOSMajorVersion: Int
    private let terminate: @MainActor () -> Void
    /// A build for a loopback site (Agent Relay Dev) never checks for or
    /// installs updates: it has no releases of its own, and production's
    /// could not install over it.
    private let development: Bool
    /// This build installs a published stable release by itself.
    private let automaticInstall: Bool
    var installsAutomatically: Bool { automaticInstall }

    init(
        defaults: UserDefaults = .standard,
        session: URLSession = .shared,
        currentVersion: String = AppInfo.version,
        releasesRepository: String = AppInfo.releasesRepository,
        releaseFeed: String = AppInfo.releaseFeed,
        assetPrefix: String = AppInfo.assetPrefix,
        feedPublicKey: String = AppInfo.feedPublicKey,
        site: String = AppInfo.defaultSiteURL,
        productName: String = AppInfo.displayName,
        macOSMajorVersion: Int = AppUpdateMetadata.currentMacOSMajorVersion,
        development: Bool = AppInfo.isDevelopment,
        automaticInstall: Bool = AppAutoInstall.enabled(profileID: AppInfo.profileID),
        now: @escaping () -> Date = Date.init,
        terminate: @escaping @MainActor () -> Void = { NSApp.terminate(nil) }
    ) {
        self.defaults = defaults
        self.session = session
        self.development = development
        self.automaticInstall = automaticInstall
        self.currentVersion = currentVersion
        self.releasesRepository = releasesRepository
        self.releaseFeed = releaseFeed
        self.assetPrefix = assetPrefix
        self.feedPublicKey = feedPublicKey
        self.site = site
        self.productName = productName
        self.macOSMajorVersion = macOSMajorVersion
        self.now = now
        self.terminate = terminate
        includeBetaReleases = defaults.bool(forKey: Self.betaReleasesKey)
        if defaults.object(forKey: Self.automaticChecksKey) == nil {
            automaticallyChecksForUpdates = true
        } else {
            automaticallyChecksForUpdates = defaults.bool(forKey: Self.automaticChecksKey)
        }
        restoreCachedState()
    }

    var isBusy: Bool {
        switch state {
        case .checking, .downloading, .installing: return true
        default: return false
        }
    }

    /// Checks once a day while the app is alive, sleeping until the next
    /// check is due. A check that failed is tried again after 15 minutes, so
    /// a login-item launch does not wait for a relaunch when the network was
    /// not up yet.
    func runAutomaticChecks() async {
        while !Task.isCancelled {
            await checkAutomaticallyIfNeeded()
            do {
                try await Task.sleep(nanoseconds: UInt64(nextAutomaticCheck() * 1_000_000_000))
            } catch {
                return
            }
        }
    }

    /// Seconds until the daily check is due: a day after the last successful
    /// check, or the retry interval when none succeeded or it is overdue.
    /// With automatic checks off, it looks again a day later.
    func nextAutomaticCheck() -> TimeInterval {
        guard checksAutomatically else { return Self.automaticCheckInterval }
        guard let lastCheck = defaults.object(forKey: Self.lastCheckKey) as? Date else { return Self.automaticCheckRetryInterval }
        let due = checkInterval - now().timeIntervalSince(lastCheck)
        guard due > 0, due <= checkInterval else { return Self.automaticCheckRetryInterval }
        return due
    }

    /// A build that installs updates by itself checks every two hours,
    /// whatever the person chose.
    private var checksAutomatically: Bool { automaticallyChecksForUpdates || automaticInstall }
    private var checkInterval: TimeInterval {
        automaticInstall ? AppAutoInstall.checkInterval : Self.automaticCheckInterval
    }

    func checkAutomaticallyIfNeeded() async {
        guard checksAutomatically, !development,
              currentVersion != "development build" else { return }
        if let lastCheck = defaults.object(forKey: Self.lastCheckKey) as? Date {
            let elapsed = now().timeIntervalSince(lastCheck)
            if elapsed >= 0, elapsed < checkInterval { return }
        }
        await checkForUpdates()
    }

    func checkForUpdates() async {
        guard !isBusy else { return }
        guard !development, currentVersion != "development build" else {
            state = .unavailable("Update checks are available in installed release builds.")
            return
        }

        state = .checking
        let includeBeta = includeBetaReleases
        do {
            let release = try await releaseReader.latestRelease(includeBeta: includeBeta)
            guard includeBeta == includeBetaReleases else { return }
            let checkedAt = now()
            defaults.set(checkedAt, forKey: Self.lastCheckKey)
            defaults.set(includeBeta, forKey: Self.cachedChannelKey)
            defaults.set(cacheWriter, forKey: Self.cachedWriterKey)
            // A cloud feed with no newer release names none: nothing to cache
            // but that the check found none.
            defaults.set(release == nil, forKey: Self.cachedNoReleaseKey)
            guard let release else {
                defaults.removeObject(forKey: Self.cachedReleaseKey)
                state = .upToDate(checkedAt)
                automaticInstallChecked()
                return
            }
            if let encodedRelease = try? JSONEncoder().encode(release) {
                defaults.set(encodedRelease, forKey: Self.cachedReleaseKey)
            }
            state = AppUpdateMetadata.isNewer(release.version, than: currentVersion)
                ? .available(release)
                : .upToDate(checkedAt)
            automaticInstallChecked()
        } catch {
            guard includeBeta == includeBetaReleases else { return }
            state = .failed(Self.checkMessage(for: error))
            automaticInstallChecked()
        }
    }

    /// This build's release feed: its site's signed feed for a `cloud`
    /// build, else its GitHub repository's releases.
    private var releaseReader: any ReleaseFeed {
        if releaseFeed == AppUpdateMetadata.cloudReleaseFeed {
            return CloudFeed(
                site: site, publicKey: feedPublicKey, profileID: AppInfo.profileID(fromAssetPrefix: assetPrefix),
                assetPrefix: assetPrefix, installedVersion: currentVersion, productName: productName,
                architecture: .current, macOSMajorVersion: macOSMajorVersion, session: session,
                headers: feedHeaders)
        }
        return GitHubReleasesFeed(
            repository: releasesRepository, assetPrefix: assetPrefix, currentVersion: currentVersion,
            architecture: .current, macOSMajorVersion: macOSMajorVersion, session: session)
    }

    /// Update: cancels a scheduled automatic install, and installs from a
    /// release already downloaded and verified when there is one.
    func downloadAndInstall(_ release: AppRelease) async {
        guard !isBusy else { return }
        let prepared = schedule.take(release.version)
            .flatMap { FileManager.default.fileExists(atPath: $0.path) ? $0 : nil }
        automaticInstallTask?.cancel()
        automaticInstallTask = nil
        readyVersion = nil
        scheduleChanged()
        state = .downloading(release)
        await recordUpdateTelemetry(TelemetryEvent(operation: .updateInstall, outcome: .started))
        var temporaryURL: URL?
        do {
            let staged: URL
            if let prepared {
                state = .installing(release)
                staged = prepared
            } else {
                let downloadedURL = try await releaseReader.diskImage(of: release)
                temporaryURL = downloadedURL
                state = .installing(release)
                staged = try await Task.detached(priority: .userInitiated) {
                    try AppUpdateInstaller.prepare(diskImage: downloadedURL)
                }.value
            }
            do {
                try AppUpdateInstaller.launchReplacement(stagedApp: staged)
            } catch {
                try? FileManager.default.removeItem(at: staged)
                throw error
            }
            temporaryURL = nil
            await recordUpdateTelemetry(TelemetryEvent(operation: .updateInstall, outcome: .succeeded))
            terminate()
        } catch {
            if let temporaryURL { try? FileManager.default.removeItem(at: temporaryURL) }
            state = .failed(Self.downloadMessage(for: error))
            await recordUpdateTelemetry(TelemetryEvent(failure: .updateFailed, operation: .updateInstall, outcome: .failed))
        }
    }

    /// Bound the entire telemetry RPC, including connection and retries. A task
    /// group would still wait for an uncooperative RPC after cancelling it.
    /// Keep the success await before termination so the core can flush first.
    func recordUpdateTelemetry(_ event: TelemetryEvent) async {
        let record = recordTelemetry
        let timeout = telemetryTimeoutNanoseconds
        await withCheckedContinuation { continuation in
            let completion = UpdateTelemetryCompletion(continuation)
            let recording = Task {
                await record(event)
                completion.finish()
            }
            let deadline = Task {
                try? await Task.sleep(nanoseconds: timeout)
                completion.finish()
            }
            completion.tasks = [recording, deadline]
        }
    }

    /// The banner under the header: the scheduled install's or the prepared
    /// update's message, and whether it offers Later.
    var automaticUpdateBanner: (message: String, scheduled: Bool)? {
        guard automaticInstall, case let .available(release) = state, let message = automaticInstallMessage else { return nil }
        if automaticInstallVersion == release.version { return (message, true) }
        if readyVersion == release.version { return (message, false) }
        return nil
    }

    /// The notification's Update now: Software updates confirms it.
    func confirmUpdate() {
        confirmsUpdate = true
    }

    /// After a check: plans an automatic install of the release it found, in
    /// a build that installs updates by itself (`AppAutoInstall`), and
    /// cancels a scheduled one when it found none.
    private func automaticInstallChecked() {
        guard automaticInstall else { return }
        guard case let .available(release) = state else { return cancelAutomaticInstall() }
        let plan = AppAutoInstall.plan(
            enabled: true, version: release.version, installed: currentVersion,
            signedFeed: releaseFeed == AppUpdateMetadata.cloudReleaseFeed,
            restartStopsAgents: restartStopsAgents(), attempts: AppAutoInstall.Attempts.read(defaults))
        if plan != .install { cancelAutomaticInstall() }
        switch plan {
        case .off:
            automaticInstallMessage = nil
        case let .refused(message), let .gaveUp(message):
            automaticInstallMessage = message
        case let .manual(why):
            prepareUpdate(release, why: why)
        case .install:
            scheduleAutomaticInstall(release.version)
        }
    }

    private func cancelAutomaticInstall() {
        automaticInstallTask?.cancel()
        automaticInstallTask = nil
        schedule.cancel()
        scheduleChanged()
    }

    /// Later is offered while an install is scheduled and not yet running.
    private func scheduleChanged() {
        automaticInstallVersion = schedule.installing == nil ? schedule.current?.version : nil
    }

    private func scheduleAutomaticInstall(_ version: String) {
        let notice = AppAutoInstall.notice(version: version)
        switch schedule.planInstall(version) {
        case .busy:
            return
        case .unchanged:
            // A later check cleared the notice of the one already scheduled.
            automaticInstallMessage = notice
        case let .new(generation):
            scheduleChanged()
            automaticInstallMessage = notice
            notify(notice, true)
            scheduleDue(after: AppAutoInstall.noticeSeconds, generation)
        }
    }

    private func scheduleDue(after seconds: UInt64, _ generation: Int) {
        automaticInstallTask?.cancel()
        automaticInstallTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: seconds * 1_000_000_000)
            guard !Task.isCancelled else { return }
            await self?.automaticInstallDue(generation)
        }
    }

    private var offeredVersion: String? {
        if case let .available(release) = state { return release.version }
        return nil
    }

    /// The notice ended: installs now unless something holds it.
    private func automaticInstallDue(_ generation: Int) async {
        guard schedule.due(generation, offered: offeredVersion), let version = schedule.current?.version else {
            // Update was chosen, or a later check replaced the release.
            return scheduleChanged()
        }
        let windowActive = windowInUse()
        let (spawning, uploading) = await handover()
        switch schedule.weigh(generation, windowActive: windowActive, spawning: spawning, uploading: uploading, now: now()) {
        case .cancelled:
            scheduleChanged()
        case .install:
            startAutomaticInstall(generation)
        case let .hold(hold):
            holdAutomaticInstall(version, hold: hold, generation)
        }
    }

    private func holdAutomaticInstall(_ version: String, hold: AppAutoInstall.Hold, _ generation: Int) {
        automaticInstallMessage = AppAutoInstall.held(version: version, hold: hold)
        scheduleDue(after: AppAutoInstall.recheckSeconds, generation)
    }

    private func startAutomaticInstall(_ generation: Int) {
        guard case let .available(release) = state, schedule.start(generation, busy: isBusy) != nil else { return }
        automaticInstallTask = nil
        scheduleChanged()
        // Not the schedule's task, whose cancellation would cut the download.
        Task { await installAutomatically(release, generation) }
    }

    /// Downloads and verifies `release` (or takes what an earlier attempt
    /// staged), then quits into it once nothing holds it. Every way out
    /// releases the schedule's install.
    private func installAutomatically(_ release: AppRelease, _ generation: Int) async {
        let version = release.version
        if let why = restartStopsAgents() {
            schedule.lost()
            scheduleChanged()
            return prepareUpdate(release, why: why)
        }
        let earlier = schedule.preparedApp(version).flatMap { FileManager.default.fileExists(atPath: $0.path) ? $0 : nil }
        if earlier == nil {
            // Counted before installing, so a crash during it counts too.
            AppAutoInstall.Attempts.begin(AppAutoInstall.Attempts.read(defaults), version: version).save(defaults)
        }
        state = .downloading(release)
        await recordUpdateTelemetry(TelemetryEvent(operation: .updateInstall, outcome: .started))
        let app: URL
        if let earlier {
            app = earlier
        } else {
            do {
                app = try await stage(release)
            } catch {
                return await automaticInstallFailed(error)
            }
            let (stands, replaced) = schedule.staged(generation, version: version, app: app)
            remove(replaced)
            guard stands else {
                state = .available(release)
                return scheduleChanged()
            }
        }
        await beforeQuitting(release, generation, app: app)
    }

    /// Just before quitting into `app`: what holds the install, and whether
    /// quitting keeps the agents, read again.
    private func beforeQuitting(_ release: AppRelease, _ generation: Int, app: URL) async {
        let version = release.version
        let windowActive = windowInUse()
        let (spawning, uploading) = await handover()
        if let why = restartStopsAgents() { return lostAutomaticInstall(release, why: why, app: app) }
        let waited = schedule.handoverWaited(generation, inFlight: spawning || uploading, now: now())
        let hold = waited.flatMap {
            AppAutoInstall.hold(windowActive: windowActive, spawning: spawning, uploading: uploading, waited: $0)
        }
        if waited == nil || hold != nil {
            // Back to the update on offer, the staged app kept.
            state = .available(release)
            let waiting = schedule.held(generation)
            scheduleChanged()
            if waiting, let hold { holdAutomaticInstall(version, hold: hold, generation) }
            return
        }
        state = .installing(release)
        // Once more just before quitting.
        if let why = restartStopsAgents() { return lostAutomaticInstall(release, why: why, app: app) }
        do {
            try AppUpdateInstaller.launchReplacement(stagedApp: app)
        } catch {
            return await automaticInstallFailed(error)
        }
        _ = schedule.finish()
        scheduleChanged()
        await recordUpdateTelemetry(TelemetryEvent(operation: .updateInstall, outcome: .succeeded))
        terminate()
    }

    /// Quitting would no longer keep the agents: what was staged waits for
    /// Update now.
    private func lostAutomaticInstall(_ release: AppRelease, why: String, app: URL) {
        schedule.lost()
        let (new, replaced) = schedule.ready(release.version, app: app)
        remove(replaced)
        updateReady(release, why: why, new: new)
    }

    /// Downloads and verifies `release` into an app staged beside this one.
    private func stage(_ release: AppRelease) async throws -> URL {
        let image = try await releaseReader.diskImage(of: release)
        defer { try? FileManager.default.removeItem(at: image) }
        return try await Task.detached(priority: .userInitiated) {
            try AppUpdateInstaller.prepare(diskImage: image)
        }.value
    }

    private func remove(_ app: URL?) {
        if let app { try? FileManager.default.removeItem(at: app) }
    }

    /// A release this Mac does not install by itself: downloads and
    /// verifies it, then offers Update now.
    private func prepareUpdate(_ release: AppRelease, why: String) {
        let version = release.version
        if let app = schedule.preparedApp(version), FileManager.default.fileExists(atPath: app.path) {
            return updateReady(release, why: why, new: false)
        }
        automaticInstallMessage = AppAutoInstall.manual(version: version, why: why)
        // Busy meanwhile, so Update waits for it rather than racing it.
        state = .downloading(release)
        Task {
            do {
                let app = try await stage(release)
                let (new, replaced) = schedule.ready(version, app: app)
                remove(replaced)
                updateReady(release, why: why, new: new)
            } catch {
                state = .available(release)
                automaticInstallMessage = AppAutoInstall.notReady(
                    version: version, why: why, error: Self.downloadMessage(for: error))
            }
        }
    }

    /// Offers Update now for `release`, downloaded and verified; notifies
    /// when the offer is `new`.
    private func updateReady(_ release: AppRelease, why: String, new: Bool) {
        state = .available(release)
        readyVersion = release.version
        scheduleChanged()
        automaticInstallMessage = AppAutoInstall.ready(version: release.version, why: why)
        if new { notify(AppAutoInstall.readyNotice(version: release.version), false) }
    }

    /// Later: no automatic install until the next check, whose new schedule
    /// sends its notice again.
    func automaticInstallLater() {
        guard schedule.installing == nil, let version = schedule.cancel() else { return }
        automaticInstallTask?.cancel()
        automaticInstallTask = nil
        scheduleChanged()
        automaticInstallMessage = AppAutoInstall.later(version: version)
    }

    /// An automatic install failed: records why, for the next check.
    private func automaticInstallFailed(_ error: Error) async {
        let message = Self.downloadMessage(for: error)
        state = .failed(message)
        let (version, discarded) = schedule.finish()
        remove(discarded)
        scheduleChanged()
        if let version, let attempts = AppAutoInstall.Attempts.read(defaults), attempts.version == version {
            attempts.failed(message).save(defaults)
        }
        await recordUpdateTelemetry(TelemetryEvent(failure: .updateFailed, operation: .updateInstall, outcome: .failed))
    }

    private var cacheWriter: String { "\(currentVersion) macOS \(macOSMajorVersion)" }

    /// Restores the last check's result when this app version on this macOS
    /// wrote it. Otherwise the cache and its throttle are discarded, so the
    /// next automatic check looks the release up again.
    private func restoreCachedState() {
        guard defaults.string(forKey: Self.cachedWriterKey) == cacheWriter else {
            for key in [
                Self.lastCheckKey, Self.cachedReleaseKey, Self.cachedNoReleaseKey, Self.cachedChannelKey,
                Self.cachedWriterKey,
            ] {
                defaults.removeObject(forKey: key)
            }
            return
        }
        guard currentVersion != "development build",
              defaults.bool(forKey: Self.cachedChannelKey) == includeBetaReleases,
              let lastCheck = defaults.object(forKey: Self.lastCheckKey) as? Date else { return }
        // A cloud feed check that found no newer release is up to date.
        if defaults.bool(forKey: Self.cachedNoReleaseKey) {
            state = .upToDate(lastCheck)
            return
        }
        guard let data = defaults.data(forKey: Self.cachedReleaseKey),
              let release = try? JSONDecoder().decode(AppRelease.self, from: data) else { return }
        state = AppUpdateMetadata.isNewer(release.version, than: currentVersion)
            ? .available(release)
            : .upToDate(lastCheck)
    }

    private static func checkMessage(for error: Error) -> String {
        switch error {
        case let error as ReleaseFeedFailure:
            return error.message
        case AppUpdateMetadataError.missingAsset:
            return AppUpdateMetadata.noCompatibleUpdateMessage
        case let AppUpdateMetadataError.requiresNewerMacOS(floor):
            return AppUpdateMetadata.requiresNewerMacOSMessage(floor: floor)
        default:
            return AppUpdateMetadata.unreadableMessage
        }
    }

    private static func downloadMessage(for error: Error) -> String {
        switch error {
        case let error as AppUpdateInstallError:
            return error.localizedDescription
        case let error as ReleaseFeedFailure:
            return error.message
        case ReleaseFeedError.invalidChecksum, ReleaseFeedError.checksumMismatch:
            return AppUpdateMetadata.unverifiedMessage
        default:
            return AppUpdateMetadata.downloadFailedMessage
        }
    }
}

/// Main-actor isolation serializes the deadline and reply, including late replies.
@MainActor
private final class UpdateTelemetryCompletion {
    private var continuation: CheckedContinuation<Void, Never>?
    var tasks: [Task<Void, Never>] = []

    init(_ continuation: CheckedContinuation<Void, Never>) {
        self.continuation = continuation
    }

    func finish() {
        guard let continuation else { return }
        self.continuation = nil
        tasks.forEach { $0.cancel() }
        tasks = []
        continuation.resume()
    }
}
