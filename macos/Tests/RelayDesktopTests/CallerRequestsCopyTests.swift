import RelayDesktopCore
@testable import RelayDesktop
import XCTest

final class CallerRequestsCopyTests: XCTestCase {
    func testUnavailablePeerCheckExplainsRecovery() {
        XCTAssertEqual(
            CallerRequestsCopy.error(CoreError(kind: "refused", message: "peer_check_unavailable")),
            "Caller requests aren't available because this core can't verify the calling process. Update Agent Relay and try again."
        )
        XCTAssertEqual(
            CallerRequestsCopy.error(CoreError(kind: "refused", message: "app_attestation_unavailable")),
            CallerRequestsCopy.unattested
        )
    }
}
