import { describe, expect, it } from 'vitest'

import { formatRecipients } from '@/components/thread-view-helpers'

import { replyAddressees, splitAddressList } from './recipients'

describe('splitAddressList', () => {
  it('keeps a quoted display name with a comma in one entry', () => {
    expect(splitAddressList('"Example, Inc." <invoice@mail.example.org>, c@d.com')).toEqual([
      '"Example, Inc." <invoice@mail.example.org>',
      'c@d.com',
    ])
  })

  it('drops empty entries', () => {
    expect(splitAddressList(' a@b.com ,, ,c@d.com,')).toEqual(['a@b.com', 'c@d.com'])
    expect(splitAddressList('')).toEqual([])
  })
})

describe('formatRecipients', () => {
  it('names a "Lastname, Firstname" addressee once', () => {
    expect(formatRecipients('"Doe, Jane" <jane@x.com>, bob@y.com')).toBe('Doe, Jane, bob')
  })
})

describe('replyAddressees', () => {
  const sent = {
    cc: 'colleague@example.org',
    recipients: '"Doe, Jane" <jane@example.org>, me@example.org, Jane <JANE@example.org>',
    sender: 'Me <ME@example.org>',
  }
  it('follows up with the original recipients and adds Cc only for reply all', () => {
    expect(replyAddressees(sent, 'me@example.org')).toEqual({
      reply: 'jane@example.org',
      replyAll: 'jane@example.org, colleague@example.org',
    })
  })
  it('replies to the sender of incoming mail', () => {
    expect(
      replyAddressees({ ...sent, sender: 'external@example.org' }, 'me@example.org').reply
    ).toBe('external@example.org')
  })
  it('preserves mail to myself and leaves a hidden recipient unspecified', () => {
    expect(replyAddressees({ ...sent, recipients: 'me@example.org' }, 'me@example.org').reply).toBe(
      'me@example.org'
    )
    expect(replyAddressees({ ...sent, recipients: '' }, 'me@example.org').reply).toBe('')
  })
})
