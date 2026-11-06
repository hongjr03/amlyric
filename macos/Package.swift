// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "amlyric-macos",
    platforms: [.macOS(.v13)],
    products: [
        .executable(name: "amlyric", targets: ["AmlyricApp"]),
    ],
    targets: [
        .target(
            name: "AmlyricCore",
            path: "Sources/AmlyricCore"
        ),
        // Assertion cases live here so both `swift test` (Xcode/XCTest) and
        // `amlyric selftest` (CommandLineTools only) run exactly one suite.
        .target(
            name: "AmlyricChecks",
            dependencies: ["AmlyricCore"],
            path: "Sources/AmlyricChecks"
        ),
        .executableTarget(
            name: "AmlyricApp",
            dependencies: ["AmlyricCore", "AmlyricChecks"],
            path: "Sources/AmlyricApp"
        ),
        .testTarget(
            name: "AmlyricCoreTests",
            dependencies: ["AmlyricChecks"],
            path: "Tests/AmlyricCoreTests"
        ),
    ]
)
