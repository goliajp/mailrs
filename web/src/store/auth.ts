import { atom } from 'jotai'

import { clearMailboxCache } from '@/lib/query-client'

import { composerWindowsAtom } from './composer-windows'
import { inboxSectionAtom } from './inbox-sections'
import * as ui from './ui'

export type AuthInfo = {
  accessible_domains: string[]
  address: string
  display_name: string
  /** Server-decided: may this account use the admin console. */
  is_admin: boolean
  /**
   * Server-decided: may hand out reset codes. Read from `/auth/me` only, so
   * it is missing until the profile has been refreshed once.
   */
  is_reset_issuer?: boolean
  /**
   * Server-decided: holds `*`. The server and monitor pages show other
   * people's mail traffic and are for this account only.
   */
  is_super: boolean
  management_console_url?: string
  mock_mail_enabled?: boolean
  permissions: string[]
  /** Other addresses this account may send as, from `/auth/me`. */
  send_as?: string[]
}

const STORAGE_KEY = 'mailrs_auth'

function loadAuth(): AuthInfo | null {
  const raw = localStorage.getItem(STORAGE_KEY)
  if (!raw) return null
  try {
    const parsed = JSON.parse(raw) as AuthInfo & { token?: string }
    // The session lives in an HttpOnly cookie; a script must never be able
    // to read it. Builds before that kept the token here — drop it.
    if ('token' in parsed) {
      const { token: _dropped, ...rest } = parsed
      localStorage.setItem(STORAGE_KEY, JSON.stringify(rest))
      return { ...rest, is_admin: rest.is_admin ?? false, is_super: rest.is_super ?? false }
    }
    // a profile from before `is_admin` existed shows no admin entries
    // until `/auth/me` refreshes it
    return { ...parsed, is_admin: parsed.is_admin ?? false, is_super: parsed.is_super ?? false }
  } catch {
    // A blob that will not parse is not a session. Returning null signs
    // the reader out, which is recoverable; throwing here happens at
    // module scope and takes the whole app down before it renders.
    localStorage.removeItem(STORAGE_KEY)
    return null
  }
}

/**
 * The session is the one thing that must fit.
 *
 * `localStorage.setItem` throws `QuotaExceededError` when the origin's
 * storage is full, and on 2026-08-11 it did: React Query's persister
 * had been writing a fresh snapshot under a new key on every deploy
 * and deleting none of them. Signing in answered 200 and then failed
 * here, and the login page reported "Network error" — the message its
 * catch-all uses for anything it does not recognise.
 *
 * A few hundred bytes of session must never lose to a cache. When the
 * write fails, the caches go and the write is tried again; only if
 * *that* fails is there nothing more this can do, and then the session
 * lives in memory for the tab rather than the sign-in being refused.
 */
function saveAuth(info: AuthInfo | null) {
  if (!info) {
    localStorage.removeItem(STORAGE_KEY)
    return
  }
  const blob = JSON.stringify(info)
  try {
    localStorage.setItem(STORAGE_KEY, blob)
  } catch {
    for (const key of Object.keys(localStorage)) {
      if (key.startsWith('mailrs:rq:')) localStorage.removeItem(key)
    }
    try {
      localStorage.setItem(STORAGE_KEY, blob)
    } catch {
      // Storage is full of something this app did not put there.
      // Staying signed in for this tab is better than refusing a
      // sign-in that the server accepted.
    }
  }
}

const baseAuthAtom = atom<AuthInfo | null>(loadAuth())

export const signedInAtom = atom((get) => get(baseAuthAtom) !== null)

export const authAtom = atom(
  (get) => get(baseAuthAtom),
  (get, set, value: AuthInfo | null) => {
    const previous = get(baseAuthAtom)
    if (previous && previous.address !== value?.address) {
      clearMailboxCache()
      set(composerWindowsAtom, [])
      set(inboxSectionAtom, null)
      set(ui.activeListAtom, 'inbox')
      set(ui.activeLabelAtom, null)
      set(ui.pickedItemAtom, null)
      set(ui.labelPickerAtom, null)
      set(ui.snoozePickerAtom, null)
      set(ui.sendStatusFilterAtom, null)
      set(ui.composingNewAtom, false)
      set(ui.searchQueryAtom, '')
      set(ui.categoryFilterAtom, null)
      set(ui.selectedDomainsAtom, [])
      set(ui.selectedAccountsAtom, null)
      set(ui.mobileViewAtom, 'list')
      set(ui.batchModeAtom, false)
      set(ui.selectedThreadIdsAtom, new Set())
      set(ui.importanceSectionAtom, null)
      set(ui.stickyUnreadIdsAtom, new Set())
      set(ui.threadShortcutAtom, null)
      set(ui.lastUndoAtom, null)
      set(ui.composeReplySourceAtom, null)
      set(ui.composeDraftSourceAtom, null)
      set(ui.composeRedraftSourceAtom, null)
      set(ui.composeCarrySourceAtom, null)
    }
    saveAuth(value)
    set(baseAuthAtom, value)
  }
)
