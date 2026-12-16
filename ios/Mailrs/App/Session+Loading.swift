import Foundation
import SwiftUI

extension Session {
    func messages(threadId: String) async throws -> [Wire.Message] {
        guard let client else { throw MailrsError.badCredentials }
        let fresh = try await client.messages(threadId: threadId)
        guard self.client === client else { throw CancellationError() }
        cache.writeMessages(fresh, threadId: threadId)
        return fresh
    }

    /// The last fetch of this thread, from disk — what an opened
    /// conversation shows while (or without) the network answering.
    func cachedMessages(threadId: String) -> [Wire.Message]? {
        cache.readMessages(threadId: threadId)
    }

    func loadConversations() async {
        // Send is not served by /api/conversations; asking it with empty
        // axes would answer with the whole mailbox.
        guard activeList != .send else { return await loadSendRows() }
        guard let client else { return }
        // A cold screen opens on the last-known rows while the network
        // answers — a mailbox you saw an hour ago beats a spinner. A list
        // switch does not: it has already set `initialLoading`, and the
        // rows saved the last time that list was open were replaced in
        // front of the reader a moment later, read as the list flickering
        // from old mail to new. The switch shows placeholder rows instead
        // and falls back to the saved ones only if the fetch fails.
        let asked = listCacheKey
        let askedLabel = activeLabel?.id
        if conversations.isEmpty, !initialLoading, let cached = cache.readConversations(list: asked) {
            withAnimation { conversations = cached }
        }
        if conversations.isEmpty { initialLoading = true }
        do {
            let page = try await fetchPage(client, page: nil)
            guard self.client === client else { return }
            cache.writeConversations(page, list: asked)
            // Still the list that was asked for: an answer that lands
            // after the reader has moved on belongs to the list they left.
            guard listCacheKey == asked, activeLabel?.id == askedLabel else { return }
            // Rows slide in and the empty state cross-fades away, the
            // way a List is expected to move. Without the animation
            // block SwiftUI swaps the frames in one step.
            withAnimation { conversations = page }
            reachedEnd = false
        } catch MailrsError.server(status: 401) {
            if self.client === client { clearSession() }
            return
        } catch {
            guard self.client === client, listCacheKey == asked, activeLabel?.id == askedLabel else { return }
            // With cached rows on screen, a failed refresh is stale
            // mail, not a broken app — the error state would replace a
            // readable mailbox with an apology.
            if conversations.isEmpty, let cached = cache.readConversations(list: asked) {
                conversations = cached
            }
            if conversations.isEmpty {
                banner = error.localizedDescription
            }
        }
        initialLoading = false
        await refreshBadge()
    }

    /// What a return to the app asks for.
    ///
    /// The list as it stands now, plus the badge. Not while a search is
    /// on screen: the rows behind it are not what the reader is
    /// looking at, and replacing them under a result set is a change
    /// nobody asked for.
    func refreshForeground() async {
        guard case .signedIn = state else { return }
        await refreshRole()
        guard searchQuery == nil else { return }
        await loadConversations()
    }

    /// The icon's number, refreshed wherever the mailbox may have moved:
    /// after a list load, after marking read, after a delete. Server
    /// count, because the client only ever holds one page of one list.
    /// How many unread conversations the list on screen holds.
    ///
    /// Counted from the rows, not taken from `unseenCount`: that is one
    /// total for the account, and putting it beside a mailbox row would
    /// say "four unread in Archived" — wrong rather than merely
    /// missing. This is only true of the list actually loaded, which is
    /// why `MailboxRow` shows it on that row and nowhere else.
    var unreadInList: Int {
        conversations.reduce(0) { $0 + ($1.unreadCount > 0 ? 1 : 0) }
    }

    func refreshBadge() async {
        guard let client else { return }
        if let count = try? await client.unseenCount(), self.client === client {
            AppBadge.update(count)
        }
    }

    /// Run a search, or clear one.
    ///
    /// The results replace the list rather than filtering it: the server
    /// searches the whole folder, so a client-side filter over the page
    /// in hand would miss everything below it.
    func search(text: String) async {
        guard let client else { return }
        guard let query = SearchRule.query(from: text) else {
            withAnimation {
                searchQuery = nil
                searchResults = []
            }
            return
        }
        searchQuery = query
        do {
            let hits = try await client.search(query: query, axes: axes)
            // Only if this is still the current query — a slower earlier
            // request must not overwrite a later one's results.
            guard self.client === client, searchQuery == query else { return }
            withAnimation { searchResults = hits }
        } catch {
            guard self.client === client, searchQuery == query else { return }
            banner = error.localizedDescription
        }
    }

    /// The next page, keyed off the oldest row on screen.
    ///
    /// Guarded against re-entry as well as against the end: the list asks
    /// for more when its last row appears, and that row stays on screen
    /// while the request is in flight.
    func loadMore() async {
        // Never while searching. Search results come back ranked, and
        // the list pages by date — asking for "older than the last
        // result" would append date-ordered rows to a relevance-ordered
        // list and quietly mix two orderings.
        guard searchQuery == nil else { return }
        guard let client, !loadingMore, !reachedEnd else { return }
        guard let next = ThreadPage.next(after: conversations) else { return }
        loadingMore = true
        defer { if self.client === client { loadingMore = false } }
        do {
            let page = try await fetchPage(client, page: next)
            guard self.client === client else { return }
            let merged = ThreadPage.merge(conversations, with: page)
            conversations = merged.rows
            // Nothing new means the end — including the case where a page
            // came back entirely full of the boundary second's rows.
            if !merged.progressed { reachedEnd = true }
        } catch {
            guard self.client === client else { return }
            // A failed page is not the end of the mailbox; leave the flag
            // alone so pulling again retries.
            banner = error.localizedDescription
        }
    }
}
