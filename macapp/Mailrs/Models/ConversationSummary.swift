import Foundation

struct ConversationSummary: Codable, Identifiable, Hashable, Sendable {
    var thread_id: String
    var subject: String
    var snippet: String
    var last_sender: String?
    var last_date: Date
    var message_count: Int
    var unread_count: Int
    var participants: [String]
    var category: String
    var importance_level: String
    var importance_score: Double
    var flagged: Bool
    var pinned: Bool
    var archived: Bool
    var requires_action: Bool

    var cursor: String?

    var nextPage: URLQueryItem {
        if let cursor, !cursor.isEmpty { return URLQueryItem(name: "cursor", value: cursor) }
        return URLQueryItem(name: "before", value: String(lastDateUnixSeconds))
    }

    var id: String { thread_id }
    var participantLabel: String {
        if let sender = last_sender, !sender.isEmpty { return sender.extractedName }
        return participants.map(\.extractedName).filter { !$0.isEmpty }.joined(separator: ", ")
    }
    var isUnread: Bool { unread_count > 0 }
    var lastDateUnixSeconds: Int64 { Int64(last_date.timeIntervalSince1970) }
}

private extension String {
    /// Parses "Name <email>" → "Name"; falls back to email local-part.
    var extractedName: String {
        if let lt = firstIndex(of: "<") {
            let name = self[..<lt].trimmingCharacters(in: .whitespacesAndNewlines)
            if !name.isEmpty { return name.trimmingCharacters(in: CharacterSet(charactersIn: "\"")) }
        }
        if let at = firstIndex(of: "@") {
            return String(self[..<at])
        }
        return self
    }
}
