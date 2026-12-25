// swift-tools-version: 6.2
// Shared code of the iOS and macOS apps: models, services, design tokens and views.
import PackageDescription

let package = Package(
    name: "CandelaKit",
    defaultLocalization: "en",
    platforms: [.iOS(.v26), .macOS(.v26)],
    products: [.library(name: "CandelaKit", targets: ["CandelaKit"])],
    dependencies: [.package(path: "../CandelaCore")],
    targets: [
        .target(name: "CandelaKit", dependencies: ["CandelaCore"], path: "Sources/CandelaKit"),
        .testTarget(name: "CandelaKitTests", dependencies: ["CandelaKit"], path: "Tests/CandelaKitTests"),
    ]
)
