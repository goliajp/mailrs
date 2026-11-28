import Foundation

/// Only debug builds take configuration from the UI test runner.
enum UITestLaunchArguments {
    #if DEBUG
    static let current = ProcessInfo.processInfo.arguments
    #else
    static let current: [String] = []
    #endif
}
