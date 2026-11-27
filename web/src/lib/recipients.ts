import { extractEmail, extractName } from '@/lib/avatar'

export type Person = { address: string; name: string }

export function insertContactSuggestion(value: string, suggestion: string): string {
  const pending = pendingRecipient(value).trimStart()
  const prefix = value.slice(0, value.length - pending.length)
  // Saved contacts may supply an unquoted display name with a list separator.
  const match = suggestion.match(/^(.+?)\s*<([^<>]+)>$/)
  if (match) {
    const name = match[1].trim()
    if (/[",;\\]/.test(name) && !/^"(?:[^"\\]|\\.)*"$/.test(name)) {
      const quoted = name.replace(/["\\]/g, '\\$&')
      suggestion = `"${quoted}" <${match[2]}>`
    }
  }
  return prefix + suggestion + ', '
}

export function recipientSearchTerm(value: string): string {
  const term = pendingRecipient(value).trim()
  if (!term.startsWith('"')) return term
  return term.slice(1).replace(/"$/, '').replace(/\\(.)/g, '$1')
}

/** A follow-up to mail I sent goes to its original To addresses. */
export function replyAddressees(
  message: undefined | { cc?: null | string; recipients: string; sender: string },
  myEmail: string
) {
  const sender = extractEmail(message?.sender ?? '').trim()
  const mine = myEmail.trim().toLowerCase()
  const to = splitAddressList(message?.recipients ?? '').map(extractEmail)
  const cc = splitAddressList(message?.cc ?? '').map(extractEmail)
  const others = (addresses: string[]) =>
    [...new Set(addresses)].filter((address) => address && address !== mine).join(', ')
  const reply = mine && sender === mine ? others(to) || (to.includes(mine) ? mine : '') : sender
  return { reply, replyAll: others([sender, ...to, ...cc]) || reply }
}

/**
 * One entry per addressee, keeping both halves.
 *
 * Split on commas **outside quotes**: a display name is allowed to
 * contain one — `"Lastname, Firstname" <x@y>` is ordinary in corporate
 * mail — and splitting naively turns one person into two, the second
 * of whom has no address at all.
 */
export function splitAddresses(value: string): { address: string; name: string }[] {
  return splitAddressList(value).map((entry) => {
    const address = extractEmail(entry)
    const name = extractName(entry)
    return { address: address || entry, name: name || address || entry }
  })
}

/** The entries of an address list as written, trimmed, empties dropped. */
export function splitAddressList(value: string, allowSemicolon = false): string[] {
  return addressListParts(value, allowSemicolon)
    .map((entry) => entry.trim())
    .filter(Boolean)
}

// Preserve spacing and the last (possibly empty) entry while the user is typing.
function addressListParts(value: string, allowSemicolon: boolean): string[] {
  const parts: string[] = []
  let start = 0
  let quoted = false
  for (let i = 0; i < value.length; i++) {
    const ch = value[i]
    if (quoted && ch === '\\') {
      i++
    } else if (ch === '"') {
      quoted = !quoted
    } else if (!quoted && (ch === ',' || (allowSemicolon && ch === ';'))) {
      parts.push(value.slice(start, i))
      start = i + 1
    }
  }
  parts.push(value.slice(start))
  return parts
}

function pendingRecipient(value: string): string {
  return addressListParts(value, true).at(-1) ?? ''
}

/**
 * Above this many addressees (to and cc together) the header shows one
 * summary line instead of every name. Eight short names already fill
 * about two lines of a reading pane; a list longer than that is a
 * mailing, and the names past the first few are not what the reader
 * opened the message for.
 */
export const COLLAPSE_ABOVE = 8

/** How many addressees besides the reader the summary line names. */
const NAMED_IN_SUMMARY = 3

export type RecipientSummary = {
  /** The reader is among the to / cc addressees (not true of a Bcc). */
  me: boolean
  named: Person[]
  /** Addressees neither named nor the reader. */
  rest: number
  total: number
}

/**
 * The summary line for a long list, or `null` when the list is short
 * enough to show whole. The reader goes first when they are on it.
 */
export function summarizeRecipients(
  to: Person[],
  cc: Person[],
  myEmail: string
): null | RecipientSummary {
  const total = to.length + cc.length
  if (total <= COLLAPSE_ABOVE) return null
  const mine = myEmail.trim().toLowerCase()
  let mineCount = 0
  const named: Person[] = []
  for (const person of [...to, ...cc]) {
    if (mine && person.address.toLowerCase() === mine) {
      mineCount += 1
      continue
    }
    if (named.length < NAMED_IN_SUMMARY) named.push(person)
  }
  return { me: mineCount > 0, named, rest: total - mineCount - named.length, total }
}
