import type { ComposerStart } from './start'
import type { DraftFiles } from './use-draft-files'
import type { DraftBodyLayout, WireDraftAttachment } from '@/wire/schemas/mail'

import { useCallback, useEffect, useRef } from 'react'

import { useAutosaveStatus } from '@/hooks/use-autosave-status'
import { useSaveDraftMutation } from '@/hooks/use-drafts'
import { epochSecondsFromLocalInput } from '@/lib/send-mail'

import { initialAttachments, initialDraftId, isPrefilled, replyThreadOf } from './start'
import { filesKey } from './use-draft-files'

export type DraftFields = {
  bcc: string
  cc: string
  from: string
  scheduledAt: string
  subject: string
  to: string
}

/**
 * What a save compares to tell an edit from nothing new; a restored draft
 * builds the same shape so coming back to it is not taken for an edit.
 */
export function draftSnapshot(
  fields: DraftFields & {
    attachments: readonly WireDraftAttachment[]
    body: string
    body_layout?: DraftBodyLayout
  }
): string {
  const { attachments, bcc, body, cc, from, scheduledAt, subject, to } = fields
  return JSON.stringify({
    attachments: filesKey(attachments),
    bcc,
    body,
    body_layout: fields.body_layout,
    cc,
    from,
    scheduledAt,
    subject,
    to,
  })
}

/**
 * The server draft of a session: the first save allocates an id, later
 * saves reuse it, a send deletes it; `sent` stops a trailing tick from
 * bringing it back. Saved every three seconds while something changed.
 * Every save names the session's uploaded files, so the draft holds what
 * the composer shows.
 */
export function useComposerDraft(
  start: ComposerStart,
  readBody: () => string,
  readLayout: () => DraftBodyLayout | undefined,
  fields: DraftFields,
  files: DraftFiles,
  onSaved: (draftId: null | number) => void,
  resolveSender: () => Promise<string>
) {
  const draftIdRef = useRef<null | number>(initialDraftId(start))
  const sentRef = useRef(false)
  const lastSavedRef = useRef('')
  // the files the server's draft names, as of the last save that landed
  const savedFilesRef = useRef(filesKey(initialAttachments(start)))
  const saveDraftMut = useSaveDraftMutation()
  const autosave = useAutosaveStatus()
  const latest = useRef({ ...fields, attachments: files.stored, resolveSender })
  latest.current = { ...fields, attachments: files.stored, resolveSender }
  const prefilled = isPrefilled(start)
  const threadId = replyThreadOf(start)

  const pendingSave = useRef<null | Promise<boolean>>(null)
  const saveNow = useCallback(async () => {
    if (sentRef.current) return true
    const body = readBody()
    const body_layout = readLayout()
    const draft = latest.current
    const { attachments, bcc, cc, scheduledAt, subject, to } = draft
    const fieldsTyped =
      !prefilled && Boolean(to.trim() || cc.trim() || bcc.trim() || subject.trim())
    if (!body.trim() && !fieldsTyped && attachments.length === 0 && !lastSavedRef.current)
      return true
    const snapshot = draftSnapshot({ ...draft, body, body_layout })
    // Each new draft gets its server ID from its first successful write.
    // A close or send can capture newer edits while that write is in flight.
    const persist = async () => {
      if (sentRef.current || snapshot === lastSavedRef.current) return true
      if (!navigator.onLine) return false
      // a failure retries on the next tick, and says so once retrying has
      // stopped being an explanation — see use-autosave-status
      return autosave.record(async () => {
        const from = await draft.resolveSender()
        const res = await saveDraftMut.mutateAsync({
          attachments,
          bcc,
          body,
          body_layout,
          cc,
          from,
          id: draftIdRef.current ?? undefined,
          reply_to_thread_id: threadId,
          scheduled_at: epochSecondsFromLocalInput(scheduledAt) ?? undefined,
          subject,
          to,
        })
        if (res.id !== undefined) draftIdRef.current = Number(res.id)
        lastSavedRef.current = draftSnapshot({ ...draft, body, body_layout, from })
        savedFilesRef.current = filesKey(attachments)
        onSaved(draftIdRef.current)
      })
    }
    const pending = pendingSave.current ? pendingSave.current.then(persist) : persist()
    pendingSave.current = pending
    try {
      return await pending
    } finally {
      if (pendingSave.current === pending) pendingSave.current = null
    }
  }, [autosave, onSaved, prefilled, readBody, readLayout, saveDraftMut, threadId])

  const unsavedFiles = useRef(files.unsaved)
  unsavedFiles.current = files.unsaved
  const saveBeforeClose = async () => {
    const currentSnapshot = () =>
      draftSnapshot({ ...latest.current, body: readBody(), body_layout: readLayout() })
    const before = currentSnapshot()
    return (
      unsavedFiles.current.length === 0 &&
      (await saveNow()) &&
      unsavedFiles.current.length === 0 &&
      currentSnapshot() === before
    )
  }

  const saveNowRef = useRef(saveNow)
  saveNowRef.current = saveNow
  useEffect(() => {
    function autosaveIfConnected() {
      if (navigator.onLine && !pendingSave.current) void saveNowRef.current()
    }
    const timer = setInterval(autosaveIfConnected, 3000)
    window.addEventListener('online', autosaveIfConnected)
    return () => {
      clearInterval(timer)
      window.removeEventListener('online', autosaveIfConnected)
    }
  }, [])

  return {
    autosave,
    draftIdRef,
    lastSavedRef,
    prefilled,
    saveBeforeClose,
    savedFilesRef,
    saveNow,
    sentRef,
    threadId,
  }
}
