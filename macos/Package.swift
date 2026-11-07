// swift-tools-version: 5.9
import Foundation
import PackageDescription

let packageDirectory = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
// Built by Scripts/build-ffi.sh; the package links the shared Rust core.
let ffiDirectory = packageDirectory.appendingPathComponent(".build/ffi").path
let ffiLinker: [LinkerSetting] = [
    .unsafeFlags(["-L", ffiDirectory, "-lamlyric_ffi"]),
]

let package = Package(
    name: "amlyric-macos",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "amlyric", targets: ["AmlyricApp"]),
    ],
    targets: [
        .systemLibrary(
            name: "CAmlyric",
            path: "Sources/CAmlyric"
        ),
        .target(
            name: "AmlyricCore",
            dependencies: ["CAmlyric"],
            path: "Sources/AmlyricCore",
            linkerSettings: ffiLinker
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
            path: "Sources/AmlyricApp",
            linkerSettings: ffiLinker
        ),
        .testTarget(
            name: "AmlyricCoreTests",
            dependencies: ["AmlyricChecks"],
            path: "Tests/AmlyricCoreTests"
        ),
    ]
)
