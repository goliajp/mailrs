import { describe, expect, it } from 'vitest'

import { loginReturnUrl } from '../login-return-url'

const origin = 'https://mail.example.test:8443'

describe('login return destination', () => {
  it('preserves the local mailbox view and the authorization request', () => {
    for (const path of ['/settings?tab=security#devices', '/oidc/authorize?client_id=calendar']) {
      expect(loginReturnUrl(path, origin)).toBe(origin + path)
      expect(loginReturnUrl(origin + path, origin)).toBe(origin + path)
    }
  })

  it('falls back to the inbox for missing, invalid or off-site destinations', () => {
    for (const value of [null, '', 'https://[', 'https://other.example.test/', 'mailto:a@b.test']) {
      expect(loginReturnUrl(value, origin)).toBeNull()
    }
    expect(loginReturnUrl('https://mail.example.test/', origin)).toBeNull()
  })
})
