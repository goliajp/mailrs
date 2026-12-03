/**
 * The one place this app calls `fetch`.
 *
 * The session is an HttpOnly cookie the browser attaches to every request,
 * including one a page on another site makes it send. So a request that
 * changes something must also carry the session's CSRF token in a header,
 * which another site can neither read nor set. The server hands the token
 * out as the readable `mailrs_csrf` cookie.
 *
 * A session from before the token existed gets its cookie on the response
 * that refuses it (`csrf_missing`); the request is then sent once more with
 * the token.
 *
 * An operation that needs a recent password confirmation is refused with
 * `confirm_required`; the user is asked for the password and the request
 * is sent once more.
 *
 * A read answered 503 — the server restarting during a deploy — is sent
 * once more after the `Retry-After` it gives. A write is not: sending,
 * moving or deleting twice could do it twice, so the caller says the
 * server is restarting and leaves the retry to the person. Everything else
 * is the caller's: status handling, parsing.
 */

import { askToConfirm } from './confirm-asker'
import {
  displayedManagementSession,
  managementLoginFor,
  managementSessionAccess,
  usesManagementSession,
} from './management-pages'

const CSRF_COOKIE = 'mailrs_csrf'
const SAFE_METHODS = new Set(['GET', 'HEAD', 'OPTIONS'])
const MAX_WAIT_MS = 30_000

export async function http(input: string, init?: RequestInit): Promise<Response> {
  const management = usesManagementSession(input, init?.method)
  // The login screen sends the proof belonging to the session it displays.
  // Do not substitute a newer tab's proof on sign-out or session revocation.
  if (input === '/api/management/logout' || input === '/api/management/sessions/revoke')
    return fetch(input, init)
  // Enrollment and login flows handle their own challenges and cookies.
  if (init?.credentials === 'omit' || (input.startsWith('/api/management/') && !management))
    return fetch(input, init)
  if (management) {
    const method = (init?.method ?? 'GET').toUpperCase()
    let request = init
    if (!SAFE_METHODS.has(method)) {
      const displayed = displayedManagementSession()
      const session = await fetch('/api/management/session', {
        cache: 'no-store',
        signal: init?.signal,
      })
      if (!session.ok) return session
      const current = await session.json()
      if (
        displayed !== undefined &&
        (displayedManagementSession() !== displayed ||
          managementSessionAccess(current).key !== displayed)
      ) {
        return new Response(null, { status: 401 })
      }
      const { csrf_token } = current
      if (typeof csrf_token !== 'string' || !csrf_token) {
        throw new Error('Management session has no CSRF token')
      }
      const headers = new Headers(init?.headers)
      headers.set('X-Mailrs-Admin-CSRF', csrf_token)
      request = { ...init, headers }
    }
    const res = await fetch(input, request)
    if (res.status === 403 && (await errorCode(res)) === 'management_reauthentication_required') {
      window.location.assign(managementLoginFor(window.location.pathname))
    }
    return res
  }
  const owner = csrfToken()
  let res = await send(input, init)
  if (res.status === 503 && SAFE_METHODS.has((init?.method ?? 'GET').toUpperCase())) {
    await waitForRetry(retryAfterMs(res), init?.signal)
    if (csrfToken() !== owner) throw new DOMException('Session changed', 'AbortError')
    res = await send(input, init)
  }
  if (res.status !== 403 || (await errorCode(res)) !== 'confirm_required') return res
  if (!(await askToConfirm())) return res
  return send(input, init)
}

function csrfToken(): null | string {
  if (typeof document === 'undefined') return null
  for (const part of document.cookie.split(';')) {
    const [name, ...rest] = part.trim().split('=')
    if (name === CSRF_COOKIE) return rest.join('=')
  }
  return null
}

async function errorCode(res: Response): Promise<unknown> {
  const body: unknown = await res
    .clone()
    .json()
    .catch(() => null)
  if (typeof body !== 'object' || body === null) return null
  return (body as { error?: unknown }).error
}

function retryAfterMs(res: Response): number {
  const value = res.headers.get('Retry-After')?.trim()
  if (!value || !/^\d+$/.test(value) || Number(value) === 0) return 5_000
  return Math.min(Number(value) * 1000, MAX_WAIT_MS)
}

async function send(input: string, init?: RequestInit): Promise<Response> {
  if (init === undefined) return fetch(input)
  const method = (init.method ?? 'GET').toUpperCase()
  if (SAFE_METHODS.has(method)) return fetch(input, init)
  const first = await fetch(input, withToken(init))
  if (first.status !== 403 || (await errorCode(first)) !== 'csrf_missing') return first
  return fetch(input, withToken(init))
}

function waitForRetry(ms: number, signal?: AbortSignal | null): Promise<void> {
  return new Promise((resolve, reject) => {
    signal?.throwIfAborted()
    const timer = setTimeout(() => {
      signal?.removeEventListener('abort', abort)
      resolve()
    }, ms)
    function abort() {
      clearTimeout(timer)
      reject(signal?.reason)
    }
    signal?.addEventListener('abort', abort, { once: true })
  })
}

function withToken(init: RequestInit): RequestInit {
  const headers = new Headers(init.headers)
  const token = csrfToken()
  if (token) headers.set('X-CSRF-Token', token)
  return { ...init, headers }
}
