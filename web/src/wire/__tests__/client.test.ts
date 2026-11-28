import { getDefaultStore } from 'jotai'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { chosenLangAtom } from '@/i18n'
import { PERSIST_KEY, queryClient } from '@/lib/query-client'
import { z } from '@/lib/zod'

import { wireFetch } from '../client'
import { wireTotpDisable } from '../endpoints/auth'
import { isWireError, WireErrorException } from '../errors'

const SCHEMA = z.object({ ok: z.boolean() })

function respond(body: unknown, init?: ResponseInit): typeof fetch {
  return vi.fn(async () => new Response(JSON.stringify(body), init))
}

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('wireFetch', () => {
  it('parses a well-formed response through the schema', async () => {
    vi.stubGlobal('fetch', respond({ ok: true }))
    const out = await wireFetch(SCHEMA, { path: '/hi' })
    expect(out).toEqual({ ok: true })
  })

  it('explains how to recover an unavailable pasted image', async () => {
    vi.stubGlobal('fetch', respond({ code: 'inline_image_unavailable' }, { status: 409 }))
    await expect(wireFetch(SCHEMA, { method: 'POST', path: '/mail/send' })).rejects.toThrow(
      'Remove it or paste it again before sending.'
    )
  })

  // the session is the HttpOnly cookie; a script never handles the token
  it('sends no Authorization header', async () => {
    const mock = respond({ ok: true })
    vi.stubGlobal('fetch', mock)
    await wireFetch(SCHEMA, { path: '/hi' })
    const call = vi.mocked(mock).mock.calls[0]
    const opts = call[1] as { headers: Record<string, string> }
    expect(opts.headers.Authorization).toBeUndefined()
  })

  it('throws a validation WireError on schema mismatch', async () => {
    vi.stubGlobal('fetch', respond({ oops: 1 }))
    await expect(wireFetch(SCHEMA, { path: '/hi' })).rejects.toSatisfy(
      (err: unknown) => isWireError(err) && err.detail.kind === 'validation'
    )
  })

  it('maps 401 to WireError.kind=auth', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response('{}', { status: 401 }))
    )
    await expect(wireFetch(SCHEMA, { path: '/hi' })).rejects.toSatisfy(
      (err: unknown) => isWireError(err) && err.detail.kind === 'auth'
    )
  })

  /**
   * Throwing was not enough. Almost nothing catches `kind: 'auth'`, so React
   * Query turned it into `data: undefined` and the mailbox rendered empty.
   * On 2026-07-31 a session expired and the app polled `/api/conversations`,
   * `/api/mail/drafts` and `/api/events` for fifteen minutes — 166 requests,
   * every one a 401 — while telling the user nothing.
   */
  it('sends the user to log in on 401, not just an exception nobody catches', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response('{}', { status: 401 }))
    )
    queryClient.setQueryData(['private-thread'], 'private subject')
    localStorage.setItem(PERSIST_KEY, 'old mailbox')
    const loc = { hash: '', href: '', pathname: '/chat', search: '' }
    vi.stubGlobal('location', loc as unknown as Location)

    await expect(wireFetch(SCHEMA, { path: '/hi' })).rejects.toThrow()
    expect(queryClient.getQueryData(['private-thread'])).toBeUndefined()
    expect(localStorage.getItem(PERSIST_KEY)).toBeNull()
    expect(loc.href).toContain('/login')
    // The page the user was on comes back after logging in.
    expect(loc.href).toContain('return_to=%2Fchat')
  })

  it('returns to login when the authenticator change and the session check both return 401', async () => {
    const mock = respond({}, { status: 401 })
    vi.stubGlobal('fetch', mock)
    const loc = { hash: '', href: '', pathname: '/settings', search: '?tab=security' }
    vi.stubGlobal('location', loc as unknown as Location)
    await expect(wireTotpDisable('123456')).rejects.toMatchObject({ detail: { kind: 'auth' } })
    expect(vi.mocked(mock).mock.calls.map(([url]) => url)).toEqual([
      '/api/auth/totp/disable',
      '/api/auth/me',
    ])
    expect(loc.href).toBe('/login?return_to=%2Fsettings%3Ftab%3Dsecurity')
  })

  // a sign-in to an account whose password was cleared: the login page asks
  // for the reset code, so the error names whom to ask and nothing redirects
  it('maps a 401 password_cleared body to WireError.kind=password-cleared', async () => {
    const body = {
      contact: { address: 'lihao@golia.jp', name: 'Li Hao' },
      error: 'password_cleared',
    }
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(JSON.stringify(body), { status: 401 }))
    )
    const loc = { hash: '', href: '', pathname: '/login', search: '' }
    vi.stubGlobal('location', loc as unknown as Location)
    await expect(wireFetch(SCHEMA, { method: 'POST', path: '/auth/login' })).rejects.toSatisfy(
      (err: unknown) =>
        isWireError(err) &&
        err.detail.kind === 'password-cleared' &&
        err.detail.contact.name === 'Li Hao'
    )
    expect(loc.href).toBe('')
  })

  it('maps 403 to WireError.kind=forbidden', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response('{}', { status: 403 }))
    )
    await expect(wireFetch(SCHEMA, { path: '/hi' })).rejects.toSatisfy(
      (err: unknown) => isWireError(err) && err.detail.kind === 'forbidden'
    )
  })

  it('maps a 403 temporarily_disabled body to WireError.kind=disabled', async () => {
    const body = { detail: 'Closed for security', error: 'temporarily_disabled' }
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(JSON.stringify(body), { status: 403 }))
    )
    await expect(wireFetch(SCHEMA, { path: '/hi' })).rejects.toSatisfy(
      (err: unknown) =>
        isWireError(err) && err.detail.kind === 'disabled' && err.message === 'Closed for security'
    )
  })

  it('maps 404 to WireError.kind=not-found', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response('{}', { status: 404 }))
    )
    await expect(wireFetch(SCHEMA, { path: '/hi' })).rejects.toSatisfy(
      (err: unknown) => isWireError(err) && err.detail.kind === 'not-found'
    )
  })

  it('says the server is restarting when a write gets a 503, and does not repeat it', async () => {
    const mock = vi.fn(async () => new Response('', { status: 503 }))
    vi.stubGlobal('fetch', mock)
    await expect(
      wireFetch(SCHEMA, { body: {}, method: 'POST', path: '/mail/send' })
    ).rejects.toSatisfy(
      (err: unknown) =>
        isWireError(err) && err.message === 'The server is restarting. Try again in a moment'
    )
    expect(mock).toHaveBeenCalledTimes(1)
  })

  it('lifts server body.error into WireError.message', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(JSON.stringify({ error: 'bad input' }), { status: 422 }))
    )
    try {
      await wireFetch(SCHEMA, { path: '/hi' })
      expect.fail('should have thrown')
    } catch (err) {
      if (!isWireError(err)) throw err
      expect(err.detail.kind).toBe('server')
      if (err.detail.kind === 'server') {
        expect(err.detail.status).toBe(422)
        expect(err.detail.message).toBe('bad input')
      }
    }
  })

  it("says why a new password was refused in the reader's language", async () => {
    const refusedWith = async (body: unknown) => {
      vi.stubGlobal('fetch', respond(body, { status: 400 }))
      return wireFetch(SCHEMA, { body: {}, method: 'POST', path: '/x' }).catch((e: unknown) =>
        isWireError(e) ? e.message : 'not a wire error'
      )
    }
    const store = getDefaultStore()
    store.set(chosenLangAtom, 'zh')
    try {
      expect(
        await refusedWith({ code: 'password_too_short', error: 'Use at least 12 characters' })
      ).toBe('密码至少 12 位')
      expect(await refusedWith({ code: 'password_common', error: 'common' })).toBe(
        '这个密码太常见，请换一个'
      )
      // a code this client does not know keeps the server's words
      expect(await refusedWith({ code: 'something_new', error: 'server words' })).toBe(
        'server words'
      )
    } finally {
      store.set(chosenLangAtom, null)
    }
  })

  it('resolves undefined for a 204 when allowEmpty is set', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(null, { status: 204 }))
    )
    const out = await wireFetch(SCHEMA.optional(), { allowEmpty: true, path: '/hi' })
    expect(out).toBeUndefined()
  })

  it('maps network failure to WireError.kind=network', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => {
        throw new TypeError('network')
      })
    )
    await expect(wireFetch(SCHEMA, { path: '/hi' })).rejects.toSatisfy(
      (err: unknown) => isWireError(err) && err.detail.kind === 'network'
    )
  })

  it('maps AbortError to WireError.kind=aborted', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => {
        throw new DOMException('aborted', 'AbortError')
      })
    )
    await expect(wireFetch(SCHEMA, { path: '/hi' })).rejects.toSatisfy(
      (err: unknown) => isWireError(err) && err.detail.kind === 'aborted'
    )
  })

  it('exposes WireErrorException with detail on thrown error', () => {
    const e = new WireErrorException({ kind: 'auth' })
    expect(e.detail.kind).toBe('auth')
  })
})
