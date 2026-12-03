import { ConfirmAction } from '@/components/ui/confirm-action'
import { useT } from '@/i18n'

// shared types reused by multiple sections — colocated here so the section
// files don't import each other for type-only references.

// v2.1 §10-audit (2026-07-08): schemas at `wire/schemas/settings.ts`
// now `.transform()` raw backend shapes into these UI-facing types,
// so this file stays as-is even though field-name aliasing happens
// at the wire boundary.

export type AgentKey = {
  created_at: string
  id: string
  name: string
  prefix: string
  /**
   * Empty = full owner access. Enforced server-side by
   * `crates/webapi/src/session.rs:80 — agent_scopes_allow`.
   */
  scopes: string[]
}

export type CalendarFeed = {
  enabled: boolean
  id: number
  last_error: null | string
  last_synced_at: null | string
  name: string
  refresh_interval_secs: number
  url: string
}

export type CreatedAgentKey = {
  id: string
  key: string
  prefix: string
}

export type CreatedWebhook = {
  id: string
  signing_secret: string
}

export type KeyStatus = {
  pgp_fingerprint: null | string
  smime_fingerprint: null | string
}

export type Signature = {
  html_content: string
  id: number
  is_default: boolean
  name: string
  text_content: string
}

export type TotpSetup = {
  otpauth_url: string
  recovery_codes: string[]
  secret: string
}

export type TotpStatus = {
  enabled: boolean
}

export type Webhook = {
  active: boolean
  event_type: string
  filter_sender: null | string
  filter_thread_id: null | string
  id: string
  url: string
}

export function ConfirmDialog({
  message,
  onCancel,
  onConfirm,
}: {
  message: string
  onCancel: () => void
  onConfirm: () => void
}) {
  const t = useT()
  return (
    <ConfirmAction
      confirmLabel={t('common.confirm')}
      onCancel={onCancel}
      onConfirm={onConfirm}
      title={message}
    />
  )
}

export function Field({
  children,
  htmlFor,
  label,
}: {
  children: React.ReactNode
  htmlFor?: string
  label: string
}) {
  const Caption = htmlFor ? 'label' : 'span'
  return (
    <div className="flex items-center justify-between gap-4">
      <Caption className="text-fg-secondary text-sm font-medium" htmlFor={htmlFor}>
        {label}
      </Caption>
      {children}
    </div>
  )
}

export function SubsectionHeading({ title }: { title: string }) {
  return <h3 className="text-fg mb-3 text-sm font-medium">{title}</h3>
}
