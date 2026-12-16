import Foundation

extension AppAutoInstall {
    /// What planning an install did.
    enum Scheduling: Equatable {
        /// A new schedule: its notice goes out, then the install is due.
        case new(Int)
        /// That version is already scheduled.
        case unchanged
        /// An automatic install is running.
        case busy
    }

    /// What weighing a due install gave.
    enum Weighed: Equatable {
        /// Later, Update or another check cancelled it.
        case cancelled
        case install
        case hold(Hold)
    }

    /// The automatic install's schedule, kept apart from the updater so every
    /// step of it is tested: planned, due, weighed, started, held after
    /// staging, finished. The GTK counterpart is
    /// `gtk/src/ui/auto_update/machine.rs`.
    struct Schedule {
        struct Scheduled: Equatable {
            var version: String
            var generation: Int
            /// When a spawn or an upload in flight first held it, since
            /// nothing was in flight.
            var handoverSince: Date?
        }

        /// A verified release already on this Mac: the app staged beside the
        /// running one, waiting for its install.
        struct Prepared: Equatable {
            var version: String
            var app: URL
        }

        private(set) var current: Scheduled?
        private(set) var generation = 0
        /// The version an automatic install is running for.
        private(set) var installing: String?
        private(set) var prepared: Prepared?
        /// The version whose "ready to install" notice was sent (a manual
        /// install's, sent once per version).
        private(set) var offered: String?

        /// A check planned an automatic install of `version`. Every new
        /// schedule (after Later, a failure, or another plan) sends its
        /// notice again.
        mutating func planInstall(_ version: String) -> Scheduling {
            if installing != nil { return .busy }
            if current?.version == version { return .unchanged }
            generation += 1
            current = Scheduled(version: version, generation: generation)
            return .new(generation)
        }

        /// No automatic install until a check plans one again: any plan but
        /// install, Later, Update, or a different release on offer. Returns
        /// the version that was scheduled.
        @discardableResult
        mutating func cancel() -> String? {
            generation += 1
            defer { current = nil }
            return current?.version
        }

        private func isCurrent(_ generation: Int) -> Bool { current?.generation == generation }

        /// Whether the install `generation` is still due while `offered` is
        /// the release on offer (nil when none is). A different offer, or
        /// none, cancels it.
        mutating func due(_ generation: Int, offered: String?) -> Bool {
            guard let current, current.generation == generation else { return false }
            guard offered == current.version else {
                cancel()
                return false
            }
            return true
        }

        /// How long a spawn or an upload has held `generation`, as of `now`:
        /// their allowance starts again whenever neither is in flight. Nil
        /// when it was cancelled.
        mutating func handoverWaited(_ generation: Int, inFlight: Bool, now: Date) -> TimeInterval? {
            guard isCurrent(generation) else { return nil }
            guard inFlight else {
                current?.handoverSince = nil
                return 0
            }
            let since = current?.handoverSince ?? now
            current?.handoverSince = since
            return max(0, now.timeIntervalSince(since))
        }

        /// Whether `generation` may install now.
        mutating func weigh(_ generation: Int, windowActive: Bool, spawning: Bool, uploading: Bool,
                            now: Date) -> Weighed {
            guard let waited = handoverWaited(generation, inFlight: spawning || uploading, now: now) else {
                return .cancelled
            }
            guard let hold = AppAutoInstall.hold(
                windowActive: windowActive, spawning: spawning, uploading: uploading, waited: waited) else {
                return .install
            }
            return .hold(hold)
        }

        /// Starts installing `generation`, unless it was cancelled or an
        /// install (`busy`: one the person started included) is running.
        /// The schedule stays, so a hold found after staging keeps it.
        mutating func start(_ generation: Int, busy: Bool) -> String? {
            guard !busy, installing == nil, let current, current.generation == generation else { return nil }
            installing = current.version
            return current.version
        }

        /// The app prepared for `version`, when it is.
        func preparedApp(_ version: String) -> URL? {
            prepared?.version == version ? prepared?.app : nil
        }

        /// Keeps `app`, verified and staged for `version`; returns an app
        /// staged earlier that it replaces, for removal.
        mutating func keep(_ version: String, app: URL) -> URL? {
            let replaced = prepared?.app
            prepared = Prepared(version: version, app: app)
            return replaced == app ? nil : replaced
        }

        /// What staging gave for `generation`: kept for the next attempt.
        /// Returns whether the schedule still stands (Later or Update may
        /// have come meanwhile), and an app it replaced.
        mutating func staged(_ generation: Int, version: String, app: URL) -> (stands: Bool, replaced: URL?) {
            let replaced = keep(version, app: app)
            if isCurrent(generation) { return (true, replaced) }
            installing = nil
            return (false, replaced)
        }

        /// Held after staging: the staged app stays and the schedule waits
        /// again. Returns whether it still stands.
        mutating func held(_ generation: Int) -> Bool {
            installing = nil
            return isCurrent(generation)
        }

        /// A restart would no longer keep the agents: the install stops, and
        /// what it staged waits for Update now.
        mutating func lost() {
            installing = nil
            cancel()
        }

        /// An install ended (installed or failed): returns the automatic
        /// one's version and the app it staged, which is not used again (the
        /// next attempt downloads and counts afresh).
        mutating func finish() -> (version: String?, discarded: URL?) {
            current = nil
            generation += 1
            let discarded = prepared?.app
            prepared = nil
            defer { installing = nil }
            return (installing, discarded)
        }

        /// A manual install's release was prepared: whether its notice is
        /// new, and an app it replaced.
        mutating func ready(_ version: String, app: URL) -> (new: Bool, replaced: URL?) {
            let replaced = keep(version, app: app)
            defer { offered = version }
            return (offered != version, replaced)
        }

        /// Update was chosen: takes the app prepared for `version`, if any.
        mutating func take(_ version: String) -> URL? {
            cancel()
            guard let app = preparedApp(version) else { return nil }
            prepared = nil
            return app
        }
    }
}
