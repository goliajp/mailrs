import Foundation
import Testing

@testable import Mailrs

@MainActor
struct DraftSaveQueueTests {
    @Test func failedCloseLeavesTheComposerOpenAndRetryCanDismiss() async {
        let queue = DraftSaveQueue()
        let files = DraftFiles()
        var dismissed = false
        await queue.close(files: files, save: { false }) { dismissed = true }?.value
        #expect(!dismissed)
        #expect(queue.closeError != nil)
        await queue.close(files: files, save: { true }) { dismissed = true }?.value
        #expect(dismissed)
        #expect(queue.closeError == nil)
    }

    @Test func closingWaitsForAnIssuedAutosaveToAssignTheFirstDraftID() async {
        let queue = DraftSaveQueue()
        var draftID: Int?
        var finishSave: CheckedContinuation<Void, Never>?
        await withCheckedContinuation { (began: CheckedContinuation<Void, Never>) in
            queue.schedule {
                await withCheckedContinuation { waiting in
                    finishSave = waiting
                    began.resume()
                }
                draftID = 42
                return true
            }
        }
        var idAtClose: Int?
        var dismissed = false
        let close = queue.close(files: DraftFiles(), save: {
            idAtClose = draftID
            return draftID != nil
        }) { dismissed = true }
        #expect(queue.closing)
        finishSave?.resume()
        await close?.value
        #expect(idAtClose == 42)
        #expect(dismissed)
    }

    @Test func aRefusedUploadCannotDisappearOnClose() async {
        let files = DraftFiles()
        let part = MultipartForm.FilePart(name: "file", filename: "notes.bin",
                                          contentType: "application/octet-stream", data: Data([1]))
        await files.add(part) { _ in throw URLError(.notConnectedToInternet) }
        let queue = DraftSaveQueue()
        var dismissed = false
        await queue.close(files: files, save: { true }) { dismissed = true }?.value
        #expect(!dismissed)
        #expect(files.unsaved == [part])
        #expect(queue.closeError != nil)
    }
}
