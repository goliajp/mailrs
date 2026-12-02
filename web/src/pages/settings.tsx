import { useAtomValue } from 'jotai'
import {
  Bell,
  CalendarDays,
  Fingerprint,
  Forward,
  KeyRound,
  ListFilter,
  Mail,
  Palette,
  PenLine,
  ScrollText,
  Shield,
  ShieldCheck,
  UserRound,
  VenetianMask,
  Webhook,
} from 'lucide-react'
import { lazy, Suspense, useId, useRef } from 'react'
import { useSearchParams } from 'react-router'

import { SectionMenu, SectionMenuGroup, SectionMenuTab } from '@/components/ui/section-menu'
import { useActiveMenuItem } from '@/hooks/use-active-menu-item'
import { useIsMobile } from '@/hooks/use-is-mobile'
import { type Key, useT } from '@/i18n'
import { SectionContent, SectionLayout } from '@/layouts/section-layout'
import { authAtom } from '@/store/auth'

const AccountSection = lazy(() =>
  import('@/components/settings/account-section').then((m) => ({ default: m.AccountSection }))
)
const ApiKeysSection = lazy(() =>
  import('@/components/settings/api-keys-section').then((m) => ({ default: m.ApiKeysSection }))
)
const AppearanceSection = lazy(() =>
  import('@/components/settings/appearance-section').then((m) => ({
    default: m.AppearanceSection,
  }))
)
const CalendarFeedsSection = lazy(() =>
  import('@/components/settings/calendar-feeds-section').then((m) => ({
    default: m.CalendarFeedsSection,
  }))
)
const EncryptionKeysSection = lazy(() =>
  import('@/components/settings/encryption-keys-section').then((m) => ({
    default: m.EncryptionKeysSection,
  }))
)
const ForwardingSection = lazy(() =>
  import('@/components/settings/forwarding-section').then((m) => ({
    default: m.ForwardingSection,
  }))
)
const MaskedEmailsSection = lazy(() =>
  import('@/components/settings/masked-emails-section').then((m) => ({
    default: m.MaskedEmailsSection,
  }))
)
const NotificationsSection = lazy(() =>
  import('@/components/settings/notifications-section').then((m) => ({
    default: m.NotificationsSection,
  }))
)
const ResetCodesSection = lazy(() =>
  import('@/components/settings/reset-codes-section').then((m) => ({
    default: m.ResetCodesSection,
  }))
)
const RulesSection = lazy(() =>
  import('@/components/settings/rules-section').then((m) => ({ default: m.RulesSection }))
)
const SecuritySection = lazy(() =>
  import('@/components/settings/security-section').then((m) => ({ default: m.SecuritySection }))
)
const SendersSection = lazy(() =>
  import('@/components/settings/senders-section').then((m) => ({
    default: m.SendersSection,
  }))
)

const SignaturesSection = lazy(() =>
  import('@/components/settings/signatures-section').then((m) => ({
    default: m.SignaturesSection,
  }))
)
const TemplatesSection = lazy(() =>
  import('@/components/settings/templates-section').then((m) => ({
    default: m.TemplatesSection,
  }))
)
const WebhooksSection = lazy(() =>
  import('@/components/settings/webhooks-section').then((m) => ({ default: m.WebhooksSection }))
)

type Category =
  | 'account'
  | 'api-keys'
  | 'appearance'
  | 'calendar-feeds'
  | 'forwarding'
  | 'keys'
  | 'masked'
  | 'notifications'
  | 'reset-codes'
  | 'rules'
  | 'security'
  | 'senders'
  | 'signatures'
  | 'templates'
  | 'webhooks'

type Group = 'account' | 'appearance' | 'developer' | 'mail'

const GROUPS: { key: Group; label: Key }[] = [
  { key: 'account', label: 'settings.group.account' },
  { key: 'mail', label: 'settings.group.mail' },
  { key: 'appearance', label: 'settings.group.appearance' },
  { key: 'developer', label: 'settings.group.developer' },
]

// in display order, group by group
const CATEGORIES: { group: Group; key: Category; label: Key }[] = [
  { group: 'account', key: 'account', label: 'settings.cat.account' },
  { group: 'account', key: 'security', label: 'settings.cat.security' },
  { group: 'account', key: 'keys', label: 'settings.cat.keys' },
  // issuers only
  { group: 'account', key: 'reset-codes', label: 'settings.cat.reset-codes' },
  { group: 'mail', key: 'signatures', label: 'settings.cat.signatures' },
  { group: 'mail', key: 'templates', label: 'settings.cat.templates' },
  { group: 'mail', key: 'rules', label: 'settings.cat.rules' },
  { group: 'mail', key: 'forwarding', label: 'settings.cat.forwarding' },
  { group: 'mail', key: 'senders', label: 'settings.cat.senders' },
  { group: 'mail', key: 'masked', label: 'settings.cat.masked' },
  { group: 'appearance', key: 'appearance', label: 'settings.cat.appearance' },
  { group: 'appearance', key: 'notifications', label: 'settings.cat.notifications' },
  { group: 'developer', key: 'api-keys', label: 'settings.cat.api-keys' },
  { group: 'developer', key: 'webhooks', label: 'settings.cat.webhooks' },
  { group: 'developer', key: 'calendar-feeds', label: 'settings.cat.calendar-feeds' },
]

const CATEGORY_KEYS = new Set(CATEGORIES.map((c) => c.key))

const icons = {
  account: UserRound,
  'api-keys': KeyRound,
  appearance: Palette,
  'calendar-feeds': CalendarDays,
  forwarding: Forward,
  keys: Fingerprint,
  masked: VenetianMask,
  notifications: Bell,
  'reset-codes': ShieldCheck,
  rules: ListFilter,
  security: Shield,
  senders: Mail,
  signatures: PenLine,
  templates: ScrollText,
  webhooks: Webhook,
} satisfies Record<Category, typeof Mail>

// Table state (search / sort / page) lives in the URL; it belongs to the
// section that put it there, so switching sections clears it.
const TABLE_PARAMS = ['dir', 'page', 'q', 'size', 'sort']

export function Settings() {
  const t = useT()
  const tabIds = useId()
  const compactMenu = useIsMobile()
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([])
  const [searchParams, setSearchParams] = useSearchParams()
  const active = parseTab(searchParams.get('tab'))
  // the server refuses a reset code to anyone else; the tab is only a convenience
  const issuer = useAtomValue(authAtom)?.is_reset_issuer === true
  const shown = CATEGORIES.filter((c) => c.key !== 'reset-codes' || issuer)

  const nav = useActiveMenuItem(active, shown.length)

  const setActive = (key: Category) => {
    setSearchParams((prev) => {
      const next = new URLSearchParams(prev)
      for (const name of TABLE_PARAMS) next.delete(name)
      if (key === 'account') next.delete('tab')
      else next.set('tab', key)
      return next
    })
  }

  return (
    <div className="flex h-full flex-col overflow-hidden">
      <header className="sr-only">
        <h1 className="text-lg font-semibold tracking-tight">{t('settings.title')}</h1>
      </header>

      <SectionLayout>
        {/* sidebar - horizontal on mobile, vertical on desktop */}
        <SectionMenu
          aria-label={t('settings.sections')}
          onKeyDown={(e) => {
            const from = shown.findIndex((c) => c.key === active)
            const to = nextTabIndex(e.key, from, shown.length)
            if (to === null) return
            e.preventDefault()
            setActive(shown[to].key)
            tabRefs.current[to]?.focus()
          }}
          ref={nav}
        >
          {GROUPS.map((group) => {
            const tabs = shown.filter((c) => c.group === group.key)
            if (tabs.length === 0) return null
            return (
              <SectionMenuGroup
                id={`${tabIds}-group-${group.key}`}
                key={group.key}
                label={t(group.label)}
                orientation={compactMenu ? 'horizontal' : 'vertical'}
              >
                {tabs.map((cat) => {
                  const i = shown.indexOf(cat)
                  const Icon = icons[cat.key]
                  return (
                    <SectionMenuTab
                      aria-controls={`${tabIds}-panel`}
                      aria-selected={active === cat.key}
                      id={`${tabIds}-tab-${cat.key}`}
                      key={cat.key}
                      onClick={() => setActive(cat.key)}
                      ref={(el) => {
                        tabRefs.current[i] = el
                      }}
                      role="tab"
                      tabIndex={active === cat.key ? 0 : -1}
                      type="button"
                    >
                      <Icon aria-hidden className="size-4 shrink-0" />
                      {t(cat.label)}
                    </SectionMenuTab>
                  )
                })}
              </SectionMenuGroup>
            )
          })}
        </SectionMenu>

        {/* content panel */}
        <SectionContent
          aria-labelledby={`${tabIds}-tab-${active}`}
          id={`${tabIds}-panel`}
          key={active}
          padded
          role="tabpanel"
        >
          <div className="@container w-full">
            <Suspense fallback={<SectionFallback />}>
              {active === 'account' && <AccountSection />}
              {active === 'security' && <SecuritySection />}
              {active === 'signatures' && <SignaturesSection />}
              {active === 'templates' && <TemplatesSection />}
              {active === 'rules' && <RulesSection />}
              {active === 'forwarding' && <ForwardingSection />}
              {active === 'senders' && <SendersSection />}
              {active === 'masked' && <MaskedEmailsSection />}
              {active === 'notifications' && <NotificationsSection />}
              {active === 'keys' && <EncryptionKeysSection />}
              {active === 'api-keys' && <ApiKeysSection />}
              {active === 'webhooks' && <WebhooksSection />}
              {active === 'calendar-feeds' && <CalendarFeedsSection />}
              {active === 'appearance' && <AppearanceSection />}
              {active === 'reset-codes' && <ResetCodesSection />}
            </Suspense>
          </div>
        </SectionContent>
      </SectionLayout>
    </div>
  )
}

/// Where an arrow key lands, or nothing when the key was not one.
///
/// The section list is a roving-tabindex tablist: eight of the nine
/// tabs carry `tabIndex={-1}`, which is correct **only** if arrow keys
/// move the roving point. There were none, so a keyboard user reached
/// the one active tab and could not get to the other eight — nine
/// settings screens behind a wall.
function nextTabIndex(key: string, from: number, count: number): null | number {
  switch (key) {
    case 'ArrowDown':
    case 'ArrowRight':
      return (from + 1) % count
    case 'ArrowLeft':
    case 'ArrowUp':
      return (from - 1 + count) % count
    case 'End':
      return count - 1
    case 'Home':
      return 0
    default:
      return null
  }
}

function parseTab(raw: null | string): Category {
  if (raw && CATEGORY_KEYS.has(raw as Category)) return raw as Category
  return 'account'
}

function SectionFallback() {
  const t = useT()
  return (
    <div className="text-fg-muted flex items-center gap-2 py-4 text-sm" role="status">
      <div className="h-4 w-4 animate-spin rounded-full border-2 border-current border-t-transparent" />
      {t('common.loading')}
    </div>
  )
}
