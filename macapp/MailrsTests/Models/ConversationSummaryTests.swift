import Testing
import Foundation
@testable import Mailrs

@Suite("ConversationSummary decoding")
struct ConversationSummaryTests {
    private final class BundleMarker {}

    @Test("decodes the shared conversation list response")
    func decodeTypical() throws {
        let fixture = try #require(Bundle(for: BundleMarker.self)
            .url(forResource: "conversation-list", withExtension: "json"))
        let rows = try JSONCoders.decoder.decode([ConversationSummary].self, from: Data(contentsOf: fixture))
        let row = try #require(rows.first)
        #expect(row.nextPage == URLQueryItem(name: "cursor", value: "1785371752:4611686018427387904"))
        #expect(row.subject == "Re: Meeting")
        #expect(row.lastDateUnixSeconds == 1785371752)
        #expect(row.participantLabel == "nagata, lihao")
    }

    @Test("isUnread reflects unread_count")
    func unreadFlag() {
        var base = try! JSONCoders.decoder.decode(ConversationSummary.self, from: Data("""
        {
          "thread_id": "t", "subject": "", "snippet": "", "last_sender": "x",
          "last_date": 0, "message_count": 1, "unread_count": 0,
          "participants": [], "category": "general", "importance_level": "low",
          "importance_score": 0, "flagged": false, "pinned": false,
          "archived": false, "requires_action": false
        }
        """.utf8))
        #expect(base.isUnread == false)
        #expect(base.nextPage == URLQueryItem(name: "before", value: "0"))
        #expect(base.participantLabel == "x")
        base = ConversationSummary(
            thread_id: base.thread_id,
            subject: base.subject,
            snippet: base.snippet,
            last_sender: base.last_sender,
            last_date: base.last_date,
            message_count: base.message_count,
            unread_count: 5,
            participants: base.participants,
            category: base.category,
            importance_level: base.importance_level,
            importance_score: base.importance_score,
            flagged: base.flagged,
            pinned: base.pinned,
            archived: base.archived,
            requires_action: base.requires_action
        )
        #expect(base.isUnread == true)
    }
}
