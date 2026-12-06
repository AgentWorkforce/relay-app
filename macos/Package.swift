// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "RelayDesktop",
    platforms: [
        .macOS("15.0")
    ],
    products: [
        .executable(name: "RelayDesktop", targets: ["RelayDesktop"]),
        .library(name: "RelayDesktopCore", targets: ["RelayDesktopCore"])
    ],
    dependencies: [
        .package(path: "../shared/RelaySessionOverview"),
        // Calls with Skip (GPT-Live over WebRTC); the same pin as the Skip app.
        .package(url: "https://github.com/stasel/WebRTC.git", exact: "156.0.0"),
    ],
    targets: [
        .target(
            name: "RelayDesktopCore",
            path: "Sources/RelayDesktopCore"
        ),
        .executableTarget(
            name: "RelayDesktop",
            dependencies: [
                "RelayDesktopCore",
                .product(name: "RelaySessionOverview", package: "RelaySessionOverview"),
                .product(name: "WebRTC", package: "WebRTC"),
            ],
            path: "Sources/RelayDesktop",
            resources: [.process("Resources")],
            // The app carries WebRTC.framework in Contents/Frameworks.
            linkerSettings: [.unsafeFlags(["-Xlinker", "-rpath", "-Xlinker", "@executable_path/../Frameworks"])]
        ),
        .testTarget(
            name: "RelayDesktopTests",
            dependencies: ["RelayDesktopCore", "RelayDesktop"],
            path: "Tests/RelayDesktopTests"
        )
    ]
)
