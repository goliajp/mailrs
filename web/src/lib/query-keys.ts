// Centralized query key factory.
//
// All cache reads and invalidations route through these helpers — never
// hand-write a query key inline. The factory exists so that:
//   1. Invalidation can be done at any prefix (e.g. `mailKeys.all()` busts
//      every mail query at once on logout). Conversation lists key on
//      `conversationKeys` in `store/query-keys-v21.ts`.
//   2. Filter shape changes show up as type errors at the call site instead
//      of silently mismatching keys.
//   3. Future per-namespace gcTime / staleTime overrides are localized.

export type MailListFilters = {
  /**
   * Which connected mailboxes to narrow to. `undefined`/`null` is every
   * account; an empty array is a filter nothing satisfies, and the two
   * must key differently or unticking every box would serve the
   * unfiltered cache.
   */
  accounts?: null | string[]
  archived?: boolean
  /** Only the reader's team conversations assigned to the reader. */
  assignedToMe?: boolean
  category?: null | string
  domains?: string[]
  folder?: null | string
  /** With `section: 'awaiting'`: only what has waited since this epoch second or earlier. */
  followupDueBy?: number
  /**
   * Show conversations held as suspected fraud, marked, in place.
   *
   * In the key as well as in the request: a reader who changes the
   * setting and is served the same rows out of cache has been told
   * their setting does nothing. Same hazard the `accounts` note
   * above describes.
   */
  includeQuarantined?: boolean
  /** One label's conversations, by label id. */
  label?: string
  pinned?: boolean
  /**
   * The review list: what was held as suspected fraud, and nothing
   * else.
   *
   * A different endpoint rather than a predicate, the same way
   * `query` switches the list to `/conversations/search` — so it must
   * be in the key, or arriving at the review screen would serve the
   * inbox out of cache.
   */
  quarantined?: boolean
  query?: string
  /** One section of the sectioned inbox (`reply`, `awaiting`, `new`, `feed`, `other`). */
  section?: null | string
  /** The Snoozed list: what is put away until a time still to come. */
  snoozed?: boolean
  starred?: boolean
  /** The Trash; the server ignores `archived` and `folder` with it. */
  trashed?: boolean
  unread?: boolean
}

// Normalize filters into a stable, JSON-serializable shape so equivalent
// filters produce the same query key regardless of property-set order or
// undefined-vs-missing distinctions. RQ compares keys via deep equality on
// the array, so consistency matters.
function normalizeFilters(f: MailListFilters): Record<string, boolean | number | string> {
  const out: Record<string, boolean | number | string> = {}
  // `null` and `[]` are different questions, so they must produce
  // different keys: a falsy check here would let "no accounts" read the
  // cache for "every account".
  if (f.accounts) out.accounts = `[${[...f.accounts].sort().join(',')}]`
  if (f.archived) out.archived = 1
  if (f.assignedToMe) out.assignedToMe = 1
  if (f.category) out.category = f.category
  if (f.domains && f.domains.length > 0) out.domains = [...f.domains].sort().join(',')
  if (f.folder) out.folder = f.folder
  if (f.includeQuarantined) out.includeQuarantined = 1
  if (f.quarantined) out.quarantined = 1
  if (f.query) out.query = f.query
  if (f.section) out.section = f.section
  if (f.followupDueBy) out.followupDueBy = f.followupDueBy
  if (f.starred) out.starred = 1
  if (f.pinned) out.pinned = 1
  if (f.snoozed) out.snoozed = 1
  if (f.trashed) out.trashed = 1
  if (f.label) out.label = f.label
  if (f.unread) out.unread = 1
  return out
}

export const mailKeys = {
  all: () => ['mail'] as const,
  categories: (domains: string[]) =>
    [...mailKeys.all(), 'categories', [...domains].sort().join(',')] as const,
  drafts: () => [...mailKeys.all(), 'drafts'] as const,
  search: (q: string, filters?: MailListFilters) =>
    [...mailKeys.all(), 'search', q, filters ? normalizeFilters(filters) : {}] as const,
  /** A re-edit's compose fields, keyed on the send it repairs. */
  redraft: (sendId: string) => [...mailKeys.all(), 'redraft', sendId] as const,
  sends: (status?: null | string) => [...mailKeys.all(), 'sends', status ?? ''] as const,
  sent: () => [...mailKeys.all(), 'sent'] as const,
  templates: () => [...mailKeys.all(), 'templates'] as const,
  thread: (threadId: null | string) => [...mailKeys.all(), 'thread', threadId ?? ''] as const,
}

export const adminKeys = {
  accountAgentKeys: (address: string) =>
    [...adminKeys.all(), 'account-agent-keys', address] as const,
  accounts: () => [...adminKeys.all(), 'accounts'] as const,
  aliases: () => [...adminKeys.all(), 'aliases'] as const,
  all: () => ['admin'] as const,
  auditLog: () => [...adminKeys.all(), 'audit-log'] as const,
  dmarcReports: () => [...adminKeys.all(), 'dmarc-reports'] as const,
  dmarcSources: (days: number) => [...adminKeys.all(), 'dmarc-sources', days] as const,
  domains: () => [...adminKeys.all(), 'domains'] as const,
  emailGroupMembers: (id: number) => [...adminKeys.all(), 'email-group-members', id] as const,
  emailGroups: () => [...adminKeys.all(), 'email-groups'] as const,
  greylistLocal: () => [...adminKeys.all(), 'greylist-local'] as const,
  greylistLocalHealth: () => [...adminKeys.all(), 'greylist-local-health'] as const,
  groupMembers: (id: number) => [...adminKeys.all(), 'group-members', id] as const,
  groupPermissions: (id: number) => [...adminKeys.all(), 'group-permissions', id] as const,
  groups: () => [...adminKeys.all(), 'groups'] as const,
  mailAuditAccounts: () => [...adminKeys.all(), 'mail-audit-accounts'] as const,
  mailAuditConversations: (address: string) =>
    [...adminKeys.all(), 'mail-audit-conversations', address] as const,
  mailAuditThread: (address: string, threadId: string) =>
    [...adminKeys.all(), 'mail-audit-thread', address, threadId] as const,
  mock: () => [...adminKeys.all(), 'mock'] as const,
  opsHistory: () => [...adminKeys.all(), 'ops-history'] as const,
  opsState: () => [...adminKeys.all(), 'ops-state'] as const,
  outboundPaused: () => [...adminKeys.all(), 'outbound-paused'] as const,
  overviewAuditLog: () => [...adminKeys.all(), 'overview-audit-log'] as const,
  overviewFlow: () => [...adminKeys.all(), 'overview-flow'] as const,
  overviewHealth: () => [...adminKeys.all(), 'overview-health'] as const,
  overviewPushStats: () => [...adminKeys.all(), 'overview-push-stats'] as const,
  overviewSmtp: () => [...adminKeys.all(), 'overview-smtp'] as const,
  overviewStatus: () => [...adminKeys.all(), 'overview-status'] as const,
  permissions: () => [...adminKeys.all(), 'permissions'] as const,
  queues: () => [...adminKeys.all(), 'queues'] as const,
  recallBatches: () => [...adminKeys.all(), 'recall-batches'] as const,
  signIns: (query: string) => [...adminKeys.all(), 'sign-ins', query] as const,
  systemConfig: () => [...adminKeys.all(), 'system-config'] as const,
}

export const settingsKeys = {
  agentKeys: () => [...settingsKeys.all(), 'agent-keys'] as const,
  all: () => ['settings'] as const,
  calendarFeeds: () => [...settingsKeys.all(), 'calendar-feeds'] as const,
  encryptionKeysStatus: () => [...settingsKeys.all(), 'encryption-keys-status'] as const,
  externalAccounts: () => [...settingsKeys.all(), 'external-accounts'] as const,
  externalSettings: (email: string) => [...settingsKeys.all(), 'external-settings', email] as const,
  imapImport: () => [...settingsKeys.all(), 'imap-import'] as const,
  maskedEmails: () => [...settingsKeys.all(), 'masked-emails'] as const,
  recoveryEmail: () => [...settingsKeys.all(), 'recovery-email'] as const,
  resetCode: (address: string) => [...settingsKeys.all(), 'reset-code', address] as const,
  serviceGrants: () => [...settingsKeys.all(), 'service-grants'] as const,
  signatures: () => [...settingsKeys.all(), 'signatures'] as const,
  totpStatus: () => [...settingsKeys.all(), 'totp-status'] as const,
  webhooks: () => [...settingsKeys.all(), 'webhooks'] as const,
}

export const dashboardKeys = {
  all: () => ['dashboard'] as const,
  folders: () => [...dashboardKeys.all(), 'folders'] as const,
  stats: () => [...dashboardKeys.all(), 'stats'] as const,
}

export const calendarKeys = {
  all: () => ['calendar'] as const,
  conflicts: (startIso: string, endIso: string, excludeUid: string) =>
    [...calendarKeys.all(), 'conflicts', startIso, endIso, excludeUid] as const,
  events: (startIso: string, endIso: string) =>
    [...calendarKeys.all(), 'events', startIso, endIso] as const,
}

export const messageKeys = {
  all: () => ['message'] as const,
  detail: (uid: number) => [...messageKeys.all(), 'detail', uid] as const,
}

export const contactsKeys = {
  all: () => ['contacts'] as const,
  search: (q: string) => [...contactsKeys.all(), 'search', q] as const,
}

export const mockKeys = {
  all: () => ['mock'] as const,
  message: (ns: string, id: string) => [...mockKeys.all(), 'message', ns, id] as const,
  messages: (ns: string) => [...mockKeys.all(), 'messages', ns] as const,
  namespaces: (scope?: 'all' | 'mine') => {
    if (scope === undefined) return [...mockKeys.all(), 'namespaces'] as const
    return [...mockKeys.all(), 'namespaces', scope] as const
  },
}
