import Foundation
import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor
final class StartupSettingsTests: XCTestCase {
    func testOneStartupChoiceControlsBothRegistrations() {
        let service = FakeService(status: .enabled)
        let login = FakeLoginItem()
        let suite = "startup-settings-test-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        let model = AppModel(client: CoreClient(socketPath: "/tmp/startup-test-\(UUID()).sock"),
                             service: service, manageSystemServices: false, defaults: defaults, loginItem: login)
        defer { model.shutdown(); defaults.removePersistentDomain(forName: suite) }

        model.setLaunchAtLogin(false)
        XCTAssertFalse(login.isEnabled)
        XCTAssertFalse(service.startsAtLogin)
        XCTAssertFalse(model.launchAtLogin)
        XCTAssertEqual(service.status, .enabled, "manual use must still have a core")
        XCTAssertEqual(service.unregistered, 0)

        model.setLaunchAtLogin(true)
        XCTAssertTrue(login.isEnabled)
        XCTAssertTrue(service.startsAtLogin)
        XCTAssertTrue(model.launchAtLogin)
        XCTAssertNil(model.lastError)
    }

    func testServiceFailureRestoresTheGUIStartupChoice() {
        let service = FakeService(status: .enabled)
        service.startupError = NSError(domain: "startup-test", code: 1,
            userInfo: [NSLocalizedDescriptionKey: "service registration failed"])
        let login = FakeLoginItem()
        let suite = "startup-settings-test-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        let model = AppModel(client: CoreClient(socketPath: "/tmp/startup-test-\(UUID()).sock"),
                             service: service, manageSystemServices: false, defaults: defaults, loginItem: login)
        defer { model.shutdown(); defaults.removePersistentDomain(forName: suite) }

        model.setLaunchAtLogin(false)
        XCTAssertTrue(login.isEnabled)
        XCTAssertTrue(service.startsAtLogin)
        XCTAssertTrue(model.launchAtLogin)
        XCTAssertTrue(model.lastError?.contains("service registration failed") == true)
    }

    func testGUIFailureLeavesTheServiceStartupChoiceAlone() {
        let service = FakeService(status: .enabled)
        let login = FakeLoginItem()
        login.refusesChange = true
        let suite = "startup-settings-test-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        let model = AppModel(client: CoreClient(socketPath: "/tmp/startup-test-\(UUID()).sock"),
                             service: service, manageSystemServices: false, defaults: defaults, loginItem: login)
        defer { model.shutdown(); defaults.removePersistentDomain(forName: suite) }

        model.setLaunchAtLogin(false)
        XCTAssertTrue(login.isEnabled)
        XCTAssertTrue(service.startsAtLogin)
        XCTAssertTrue(model.launchAtLogin)
        XCTAssertNotNil(model.lastError)
    }

    /// Each launch repairs the core's registration with no click: a core that
    /// is not registered is registered, and one registered for an earlier
    /// copy of the app is registered again for this one.
    func testLaunchRepairsAMissingOrStaleServiceRegistration() async {
        for (status, known, unregisters) in [(CoreServiceStatus.notRegistered, nil as String?, 0),
                                             (.enabled, "build-0", 1)] {
            let service = FakeService(status: status)
            let suite = "startup-settings-test-\(UUID())"
            let defaults = UserDefaults(suiteName: suite)!
            if let known { defaults.set(known, forKey: AppModel.registeredCoreKey) }
            let model = AppModel(client: CoreClient(socketPath: "/tmp/startup-test-\(UUID().uuidString.prefix(8)).sock"),
                                 service: service, unregisterSettle: 0, startupTimeout: 60_000_000_000,
                                 manageSystemServices: false, defaults: defaults, loginItem: FakeLoginItem(),
                                 connectionBackoffLimit: 0.003)
            await model.bootstrapIfNeeded()
            XCTAssertEqual(service.registered, 1, "\(status)")
            XCTAssertEqual(service.unregistered, unregisters, "\(status)")
            XCTAssertEqual(service.status, .enabled, "\(status)")
            XCTAssertEqual(defaults.string(forKey: AppModel.registeredCoreKey), "build-1", "\(status)")
            model.shutdown()
            defaults.removePersistentDomain(forName: suite)
        }
    }
}
