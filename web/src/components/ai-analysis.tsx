import type { ThreadMessage } from '@/lib/types'

import { ChevronDown, ChevronRight } from 'lucide-react'
import { useState } from 'react'

import { Copyable } from '@/components/copy-button'
import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'

type Props = {
  message: ThreadMessage
}

export function AiAnalysisPanel({ message }: Props) {
  const t = useT()
  const [expanded, setExpanded] = useState(false)

  if (!message.ai_analyzed) return null

  const people = safePeople(message.people)
  const dates = safeDates(message.dates)
  const amounts = safeAmounts(message.amounts)
  const actions = Array.isArray(message.action_items)
    ? message.action_items.filter((s) => typeof s === 'string' && s.trim())
    : []
  const hasDetails =
    people.length > 0 || dates.length > 0 || amounts.length > 0 || actions.length > 0

  return (
    <div className="border-border bg-bg-secondary border-b px-5 py-2">
      {/* summary — always visible, clickable to expand */}
      <ActionButton
        className="items-start gap-1.5"
        onClick={() => setExpanded((v) => !v)}
        variant="row"
      >
        {hasDetails ? (
          expanded ? (
            <ChevronDown className="text-fg-muted mt-0.5 h-3.5 w-3.5 shrink-0" />
          ) : (
            <ChevronRight className="text-fg-muted mt-0.5 h-3.5 w-3.5 shrink-0" />
          )
        ) : null}
        <div className="min-w-0 flex-1">
          {message.summary ? (
            <p className="text-fg-secondary text-sm select-text">{message.summary}</p>
          ) : hasDetails ? (
            <p className="text-fg-muted text-xs">{t('ai.details')}</p>
          ) : null}

          {/* deadline */}
          {message.action_deadline && (
            <p className="text-danger mt-1 text-xs font-medium select-text">
              {t('ai.deadline', { deadline: message.action_deadline })}
            </p>
          )}

          {/* risk reason */}
          {message.risk_score > 0 && message.risk_reason && (
            <p className="text-warning mt-1 text-xs select-text">
              {t('ai.risk', { reason: message.risk_reason })}
            </p>
          )}
        </div>
      </ActionButton>

      {expanded && hasDetails && (
        <div className="mt-2 flex flex-wrap gap-x-6 gap-y-2">
          {people.length > 0 && (
            <div className="min-w-0">
              <span className="text-fg-muted text-xs font-medium tracking-wide uppercase">
                {t('ai.people')}
              </span>
              <div className="mt-0.5 flex flex-wrap gap-1">
                {people.map((p, i) => (
                  <span
                    className="bg-accent/10 text-accent inline-flex max-w-full items-center gap-1 overflow-hidden rounded px-2 py-0.5 text-xs select-text"
                    key={i}
                  >
                    {p.label}
                    {p.role && <span className="opacity-70">({p.role})</span>}
                    {p.email && p.email !== p.label && (
                      <span className="min-w-0 truncate">
                        <Copyable value={p.email}>{p.email}</Copyable>
                      </span>
                    )}
                  </span>
                ))}
              </div>
            </div>
          )}

          {dates.length > 0 && (
            <div className="min-w-0">
              <span className="text-fg-muted text-xs font-medium tracking-wide uppercase">
                {t('ai.dates')}
              </span>
              <div className="mt-0.5 flex flex-wrap gap-1">
                {dates.map((d, i) => (
                  <span
                    className="bg-success/10 text-success inline-flex items-center rounded px-2 py-0.5 text-xs select-text"
                    key={i}
                    title={d.context}
                  >
                    {d.text}
                  </span>
                ))}
              </div>
            </div>
          )}

          {amounts.length > 0 && (
            <div className="min-w-0">
              <span className="text-fg-muted text-xs font-medium tracking-wide uppercase">
                {t('ai.amounts')}
              </span>
              <div className="mt-0.5 flex flex-wrap gap-1">
                {amounts.map((a, i) => (
                  <span
                    className="bg-warning/10 text-warning inline-flex items-center rounded px-2 py-0.5 text-xs select-text"
                    key={i}
                    title={a.context}
                  >
                    <Copyable value={a.text}>{a.text}</Copyable>
                  </span>
                ))}
              </div>
            </div>
          )}

          {actions.length > 0 && (
            <div className="min-w-0">
              <span className="text-fg-muted text-xs font-medium tracking-wide uppercase">
                {t('ai.actionItems')}
              </span>
              <ul className="mt-0.5 space-y-0.5">
                {actions.map((item, i) => (
                  <li
                    className="text-fg-secondary flex items-start gap-1.5 text-xs break-words select-text"
                    key={i}
                  >
                    <span className="bg-accent mt-0.5 h-1.5 w-1.5 shrink-0 rounded-full" />
                    {item}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
    </div>
  )
}

function safeAmounts(raw: any[]): { context?: string; text: string }[] {
  if (!Array.isArray(raw)) return []
  const results: { context?: string; text: string }[] = []
  for (const a of raw) {
    if (typeof a === 'string' && a.trim()) {
      results.push({ text: a })
      continue
    }
    if (a && typeof a === 'object') {
      const text = a.text || (a.value != null ? `${a.currency ?? ''}${a.value}` : '')
      if (text) results.push({ context: a.context || undefined, text })
    }
  }
  return results
}

function safeDates(raw: any[]): { context?: string; text: string }[] {
  if (!Array.isArray(raw)) return []
  const results: { context?: string; text: string }[] = []
  for (const d of raw) {
    if (typeof d === 'string' && d.trim()) {
      results.push({ text: d })
      continue
    }
    if (d && typeof d === 'object') {
      const text = d.text || d.iso_date || ''
      if (text) results.push({ context: d.context || undefined, text })
    }
  }
  return results
}

// safely extract display text from potentially malformed AI data

function safePeople(raw: any[]): { email?: string; label: string; role?: string }[] {
  if (!Array.isArray(raw)) return []
  const results: { email?: string; label: string; role?: string }[] = []
  for (const p of raw) {
    if (typeof p === 'string' && p.trim()) {
      results.push({ label: p })
      continue
    }
    if (p && typeof p === 'object') {
      const label = p.name || p.email || ''
      if (label)
        results.push({
          email: p.email || undefined,
          label,
          role: p.role || undefined,
        })
    }
  }
  return results
}
