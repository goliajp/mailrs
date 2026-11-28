package jp.golia.mailrs

import androidx.lifecycle.viewModelScope
import jp.golia.mailrs.wire.MailrsClient
import jp.golia.mailrs.wire.Texts
import jp.golia.mailrs.wire.ServerDraft
import jp.golia.mailrs.wire.deleteDraft
import jp.golia.mailrs.wire.drafts
import jp.golia.mailrs.wire.saveDraft
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * Leave the composer, keeping what was written.
 *
 * **Leaving saves.** Every mail client on the phone does, and a
 * half-written message is the one thing a person cannot get back by
 * trying again. An empty composer is not saved, or the drafts list
 * fills with blanks from every mis-tapped compose button.
 */
fun MailViewModel.cancelCompose() {
    val state = _state.value
    val draft = state.composing ?: return
    if (state.savingDraftId == draft.id || state.sending) return
    if (draft.attachments.isNotEmpty()) {
        _state.update { it.copy(unsavedDraftId = draft.id, error = Texts.get(R.string.compose_draft_pending_files)) }
        return
    }
    if (draft.isEmpty && draft.serverId == null) {
        _state.update { it.copy(composing = null, error = null, unsavedDraftId = null) }
        return
    }
    val request = draft.saveRequest()
    _state.update { it.copy(savingDraftId = draft.id, unsavedDraftId = null, error = null) }
    viewModelScope.launch {
        val result = client.saveDraft(request)
        _state.update { latest ->
            val current = latest.composing
            if (latest.savingDraftId != draft.id) return@update latest
            if (current?.id != draft.id) return@update latest.copy(savingDraftId = null)
            when (result) {
                is MailrsClient.Outcome.Err -> latest.copy(
                    savingDraftId = null, unsavedDraftId = draft.id, error = Texts.get(R.string.compose_draft_retry),
                )
                is MailrsClient.Outcome.Ok -> {
                    if (current.saveRequest() == request && current.attachments.isEmpty()) {
                        latest.copy(composing = null, savingDraftId = null, draftSaved = true)
                    } else {
                        latest.copy(composing = current.copy(serverId = result.value), savingDraftId = null)
                    }
                }
            }
        }
    }
}

fun MailViewModel.leaveUnsavedDraft(id: Int) {
    _state.update {
        if (it.composing?.id == id && it.unsavedDraftId == id && it.savingDraftId != id && !it.sending)
            it.copy(composing = null, unsavedDraftId = null, error = null)
        else it
    }
}

fun MailViewModel.draftNoticeShown() {
    _state.update { it.copy(draftSaved = false) }
}

fun MailViewModel.openDrafts() {
    _state.update { it.copy(draftsOpen = true, busy = true, error = null) }
    viewModelScope.launch {
        _state.update {
            when (val r = client.drafts()) {
            is MailrsClient.Outcome.Ok ->
                it.copy(busy = false, drafts = r.value.sortedByDescending { it.updatedAt })
            is MailrsClient.Outcome.Err -> it.copy(busy = false, error = r.message)
        }
        }
    }
}

fun MailViewModel.closeDrafts() {
    _state.update { it.copy(draftsOpen = false) }
}

/**
 * Reopen a saved draft.
 *
 * Its server id travels with it, so saving again updates the same
 * row rather than leaving a copy behind on every edit.
 */
fun MailViewModel.editSavedDraft(d: ServerDraft) {
    _state.update { it.copy(
        draftsOpen = false,
        composing = Draft(
            id = nextDraftId++,
            to = d.to,
            cc = d.cc,
            bcc = d.bcc,
            subject = d.subject,
            body = d.body,
            replyToThreadId = d.replyToThreadId,
            serverId = d.id,
            from = d.from,
            scheduledAt = d.scheduledAt,
            stored = d.attachments,
        ),
    ) }
}

fun MailViewModel.discardDraft(d: ServerDraft) {
    // Optimistic, and rightly so — a discard that waits for the server
    // feels broken. But the answer has to be read: dropping it showed
    // a draft discarded and left it on the server, to reappear next
    // time the list was opened with no account of where it had been.
    val before = _state.value.drafts
    _state.update { it.copy(drafts = before.filterNot { row -> row.id == d.id }) }
    viewModelScope.launch {
        when (val r = client.deleteDraft(d.id)) {
            is MailrsClient.Outcome.Ok -> Unit
            is MailrsClient.Outcome.Err -> _state.update { it.copy(drafts = before, error = r.message) }
        }
    }
}
