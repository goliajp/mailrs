import { tNow } from '@/i18n'
/**
 * Wire-layer transport client — layer 2 (see RFC §2.2).
 *
 * The ONE module in the app that talks to `fetch`. Callers pass a Zod
 * schema for the response; anything the wire returns is parsed through
 * that schema before it leaves this file. A parse failure is loud,
 * structured, and thrown as a `WireError.kind='validation'` — never
 * a silent `as any`.
 *
 * `fetchJson<T>` in `lib/api.ts` still exists during the migration; it
 * will be deleted once every screen reads through `wire/endpoints/`.
 */
import { redirectToLogin } from '@/lib/api'
import { http } from '@/lib/http'
import { isManagementPage, managementLoginFor, usesManagementSession } from '@/lib/management-pages'
import { z } from '@/lib/zod'

import { type WireError, WireErrorException } from './errors'
import { passwordClearedSchema } from './schemas/auth'

const API_BASE = '/api'

export type WireRequest = {
  /**
   * When true, a 204 No Content resolves as `undefined`. Otherwise
   * a 204 is a validation error against the schema.
   */
  readonly allowEmpty?: boolean
  readonly body?: unknown
  /**
   * When set, treat `body` as an already-encoded body (`FormData`,
   * `Blob`, `ReadableStream`, raw string). Skip `JSON.stringify`,
   * skip the `Content-Type: application/json` header — the browser
   * fills in the correct multipart boundary for `FormData`, and
   * caller can set custom headers via `extraHeaders`.
   */
  readonly bodyRaw?: BodyInit
  readonly extraHeaders?: Record<string, string>
  readonly method?: 'DELETE' | 'GET' | 'PATCH' | 'POST' | 'PUT'
  readonly onUnauthorized?: () => Promise<never>
  readonly path: string
  readonly signal?: AbortSignal
}

/**
 * Fetch a JSON endpoint and parse it through `schema`.
 * On any non-2xx, throw a structured `WireErrorException` — the caller
 * matches on `error.detail.kind`.
 */
export async function wireFetch<T>(schema: z.ZodType<T>, req: WireRequest): Promise<T> {
  const url = `${API_BASE}${req.path}`
  // the session rides in the HttpOnly cookie a same-origin fetch sends
  const headers: Record<string, string> = {}
  let body: BodyInit | undefined
  if (req.bodyRaw !== undefined) {
    body = req.bodyRaw
  } else if (req.body !== undefined) {
    headers['Content-Type'] = 'application/json'
    body = JSON.stringify(req.body)
  }
  if (req.extraHeaders) {
    for (const [k, v] of Object.entries(req.extraHeaders)) headers[k] = v
  }

  let res: Response
  try {
    res = await http(url, {
      body,
      headers,
      method: req.method ?? 'GET',
      signal: req.signal,
    })
  } catch (err) {
    if (err instanceof DOMException && err.name === 'AbortError') {
      throw new WireErrorException({ kind: 'aborted' })
    }
    throw new WireErrorException({ kind: 'network' })
  }

  if (res.status === 401 && req.onUnauthorized) return req.onUnauthorized()
  if (res.status === 401 && usesManagementSession(url, req.method)) {
    const current = window.location.pathname
    if (isManagementPage(current)) window.location.assign(managementLoginFor(current))
    throw new WireErrorException({ kind: 'auth' })
  }
  return handleResponse(schema, res, Boolean(req.allowEmpty))
}

/** 409 `already_replied`: another team member answered first. */
function alreadyReplied(status: number, body: Record<string, unknown>): null | WireError {
  if (status !== 409 || body.error !== 'already_replied') return null
  return {
    at: Number(body.at ?? 0),
    by: String(body.by ?? ''),
    kind: 'already-replied',
    seq: Number(body.seq ?? 0),
  }
}

// a feature switched off for everyone answers 403 with
// `{"error": "temporarily_disabled", "detail": ...}`; that is not a
// missing permission, so the reason is shown instead
async function forbidden(res: Response): Promise<WireErrorException> {
  const body: unknown = await res.json().catch(() => undefined)
  if (body && typeof body === 'object') {
    const { detail, error } = body as Record<string, unknown>
    if (error === 'temporarily_disabled' && typeof detail === 'string') {
      return new WireErrorException({ kind: 'disabled', message: detail })
    }
    // `http` already asked for the password; reaching here means it was not given
    if (error === 'confirm_required') return new WireErrorException({ kind: 'unconfirmed' })
  }
  return new WireErrorException({ kind: 'forbidden' })
}

async function handleResponse<T>(
  schema: z.ZodType<T>,
  res: Response,
  allowEmpty: boolean
): Promise<T> {
  if (res.status === 401) {
    // a sign-in to an account whose password was cleared: the login page
    // asks for the reset code instead
    const cleared = passwordClearedSchema.safeParse(await res.json().catch(() => undefined))
    if (cleared.success) {
      throw new WireErrorException({ contact: cleared.data.contact, kind: 'password-cleared' })
    }
    // Send them to log in rather than letting an uncaught exception render
    // as an empty mailbox. The throw stays so any caller that does handle
    // `kind: 'auth'` still sees it, and so the in-flight query rejects
    // instead of resolving with nothing.
    redirectToLogin()
    throw new WireErrorException({ kind: 'auth' })
  }
  if (res.status === 403) throw await forbidden(res)
  if (res.status === 404) throw new WireErrorException({ kind: 'not-found' })
  // `http` has already repeated a read once; a write is never repeated
  if (res.status === 503)
    throw new WireErrorException({
      kind: 'server',
      message: tNow('wire.restarting'),
      status: 503,
    })

  if (!res.ok) {
    let message = res.statusText || `HTTP ${res.status}`
    try {
      const body = await res.json()
      if (body && typeof body === 'object') {
        const asRecord = body as Record<string, unknown>
        const replied = alreadyReplied(res.status, asRecord)
        if (replied) throw new WireErrorException(replied)
        const weak = weakPassword(asRecord.code)
        if (res.status === 409 && asRecord.code === 'inline_image_unavailable')
          message = tNow('compose.inlineImageUnavailable')
        else if (res.status === 422 && asRecord.code === 'alias_domain_not_hosted')
          message = tNow('admin.aliases.domainRequired')
        else if (weak) message = weak
        else if (typeof asRecord.error === 'string') message = asRecord.error
        else if (typeof asRecord.message === 'string') message = asRecord.message
      }
    } catch (e) {
      if (e instanceof WireErrorException) throw e
      /* body wasn't json; keep the default message */
    }
    const detail: WireError = { kind: 'server', message, status: res.status }
    throw new WireErrorException(detail)
  }

  if (res.status === 204) {
    if (allowEmpty) return undefined as T
    // 204 without allowEmpty means caller expected a body — parse
    // failure at the schema.
    const parsed = schema.safeParse(undefined)
    if (!parsed.success) {
      throw new WireErrorException({
        issues: parsed.error.issues,
        kind: 'validation',
      })
    }
    return parsed.data
  }

  const raw = await res.json().catch(() => undefined)
  const parsed = schema.safeParse(raw)
  if (!parsed.success) {
    throw new WireErrorException({
      issues: parsed.error.issues,
      kind: 'validation',
    })
  }
  return parsed.data
}

/** A refused new password, in the reader's language. */
function weakPassword(code: unknown): string | undefined {
  switch (code) {
    case 'password_common':
      return tNow('wire.passwordCommon')
    case 'password_too_long':
      return tNow('wire.passwordTooLong')
    case 'password_too_short':
      return tNow('wire.passwordTooShort')
    default:
      return undefined
  }
}
