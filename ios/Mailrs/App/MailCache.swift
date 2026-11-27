import CryptoKit
import Foundation

/// Last-known mail, on disk, so a cold launch opens on the mailbox
/// instead of a spinner.
///
/// Strictly a display cache: every successful fetch overwrites it, a
/// missing or unreadable file answers `nil` and the caller fetches as
/// if it never existed. Nothing here is a source of truth — the server
/// is — so corruption is handled by deletion, not repair.
struct MailCache {
    private let directory: URL

    init(directory: URL? = nil) {
        self.directory = directory ?? FileManager.default
            .urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("mail-cache", isDirectory: true)
    }

    /// `-mailrsFreshCache` wipes at boot: UI tests assert empty-start
    /// behaviours (spinners, empty states) that yesterday's rows would
    /// satisfy or contradict at random.
    /// The accounts go with it: wiping one store and keeping the other
    /// left a run half-empty, and a mailbox connected by one test was
    /// still connected on the next **run**. One flag, both stores, in
    /// one place — the alternative was every entry point remembering
    /// to call the second half.
    static func bootstrap() -> MailCache {
        let cache = MailCache()
        if ProcessInfo.processInfo.arguments.contains("-mailrsFreshCache") {
            cache.clear()
            AccountStore.forgetEverything()
        }
        return cache
    }

    func clear() {
        try? FileManager.default.removeItem(at: directory)
    }

    func readConversations(list: String) -> [Wire.Conversation]? {
        read([Wire.Conversation].self, from: listFile(list))
    }

    func writeConversations(_ rows: [Wire.Conversation], list: String) {
        write(rows, to: listFile(list))
    }

    func readMessages(threadId: String) -> [Wire.Message]? {
        read([Wire.Message].self, from: "thread.v2-\(digest(threadId)).json")
    }

    func writeMessages(_ messages: [Wire.Message], threadId: String) {
        write(messages, to: "thread.v2-\(digest(threadId)).json")
    }

    private func read<T: Decodable>(_ type: T.Type, from name: String) -> T? {
        let url = directory.appendingPathComponent(name)
        guard let data = try? Data(contentsOf: url) else { return nil }
        guard let value = try? JSONDecoder().decode(type, from: data) else {
            // A file that no longer parses is yesterday's schema.
            // Deleting it is the repair.
            try? FileManager.default.removeItem(at: url)
            return nil
        }
        return value
    }

    private func write<T: Encodable>(_ value: T, to name: String) {
        guard let data = try? JSONEncoder().encode(value) else { return }
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try? data.write(to: directory.appendingPathComponent(name), options: .atomic)
    }

    private func listFile(_ key: String) -> String {
        if key.hasPrefix("label:") {
            return "label.\(digest(key)).json"
        }
        // Keep existing offline copies of the built-in lists and inbox sections.
        let name = key.unicodeScalars.map { CharacterSet.alphanumerics.contains($0) ? Character($0) : "-" }
        return "conversations-\(String(name)).json"
    }

    private func digest(_ key: String) -> String {
        SHA256.hash(data: Data(key.utf8)).map { String(format: "%02x", $0) }.joined()
    }
}
