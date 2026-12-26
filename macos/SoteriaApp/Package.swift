// swift-tools-version: 5.10
import PackageDescription

let package = Package(
    name: "SoteriaApp",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .executable(name: "Soteria", targets: ["Soteria"])
    ],
    targets: [
        .executableTarget(
            name: "Soteria",
            path: "Sources/Soteria",
            linkerSettings: [
                .linkedFramework("AppKit"),
                .linkedFramework("ApplicationServices"),
                .linkedFramework("AVFoundation"),
                .linkedFramework("Carbon"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("ScreenCaptureKit"),
                .linkedFramework("WebKit")
            ]
        ),
        .testTarget(
            name: "SoteriaTests",
            dependencies: ["Soteria"],
            path: "Tests/SoteriaTests"
        )
    ]
)
