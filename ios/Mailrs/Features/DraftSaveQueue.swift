import SwiftUI

/// Debounce typing, but let an already issued save finish assigning the draft ID
/// before closing the sheet or sending the message.
@Observable @MainActor
final class DraftSaveQueue {
    private var delay: Task<Void, Never>?
    private var write: Task<Void, Never>?
    private(set) var closing = false
    var closeError: String?

    func schedule(_ save: @escaping @MainActor () async -> Bool) {
        guard !closing else { return }
        delay?.cancel()
        delay = Task {
            try? await Task.sleep(for: .seconds(2))
            await write?.value
            guard !Task.isCancelled else { return }
            write = Task { _ = await save() }
        }
    }

    func settle() async {
        delay?.cancel()
        await write?.value
    }

    @discardableResult
    func close(files: DraftFiles, save: @escaping @MainActor () async -> Bool,
               dismiss: @escaping @MainActor () -> Void) -> Task<Void, Never>? {
        guard !closing else { return nil }
        closing = true
        closeError = nil
        return Task {
            await settle()
            defer { closing = false }
            guard files.unsaved.isEmpty else {
                closeError = AppText.string("Wait for attachments to finish uploading or remove them to save this draft.")
                return
            }
            guard await save() else {
                closeError = AppText.string("Your draft could not be saved. You can keep editing and try again.")
                return
            }
            dismiss()
        }
    }
}

extension View {
    func draftCloseAlert(_ queue: DraftSaveQueue, discard: @escaping () -> Void) -> some View {
        alert("Draft not saved", isPresented: Binding(
            get: { queue.closeError != nil },
            set: { if !$0 { queue.closeError = nil } }
        )) {
            Button("Keep editing", role: .cancel) {}
            Button("Discard unsaved changes", role: .destructive, action: discard)
        } message: {
            Text(verbatim: queue.closeError ?? "")
        }
    }
}
