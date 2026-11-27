import type { ComposerStart } from './start'
import type { WireMaskedEmail } from '@/wire/schemas/masked-email'

import { useQuery, useQueryClient } from '@tanstack/react-query'

import { extractEmail } from '@/lib/avatar'
import { settingsKeys } from '@/lib/query-keys'
import { splitAddressList } from '@/lib/recipients'
import { wireListMaskedEmails } from '@/wire/endpoints/masked-email'

import { originalReplyRecipients, replyMaskOf } from './start'

export function useReplyMask(start: ComposerStart, own: string) {
  const client = useQueryClient()
  const needed = originalReplyRecipients(start).some((address) => address !== own.toLowerCase())
  const options = {
    queryKey: settingsKeys.maskedEmails(),
    queryFn: ({ signal }: { signal: AbortSignal }) => wireListMaskedEmails(signal),
  }
  const { data } = useQuery({ ...options, enabled: needed })
  const match = (rows: WireMaskedEmail[]) =>
    replyMaskOf(
      start,
      rows.map((row) => row.email)
    )
  const mask = needed && data ? match(data) : ''
  // A reply can be submitted before the settings request finishes. Resolve
  // the address before handing the draft to another composer or sending it.
  const resolve = async () => (needed && !data ? match(await client.fetchQuery(options)) : mask)
  return { mask, resolve }
}

export function withoutMask(list: string, mask: string): string {
  if (!mask) return list
  const addresses = splitAddressList(list)
  const keep = addresses.filter((entry) => extractEmail(entry) !== mask.toLowerCase())
  return keep.length === addresses.length ? list : keep.join(', ')
}
