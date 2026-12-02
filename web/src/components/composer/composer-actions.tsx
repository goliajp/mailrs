import type { Composer } from './use-composer'
import type { ComposerAi } from './use-composer-ai'

import { Clock, Eye, Loader2, Send, X } from 'lucide-react'
import { useState } from 'react'

import { ActionButton, SelectField, TextField } from '@/components/ui/form-controls'
import { currentLocale, type Key, useT } from '@/i18n'
import { sendLabel } from '@/lib/compose-labels'

const TONES: readonly { label: Key; value: string }[] = [
  { label: 'compose.tone.professional', value: 'professional' },
  { label: 'compose.tone.casual', value: 'casual' },
  { label: 'compose.tone.formal', value: 'formal' },
  { label: 'compose.tone.friendly', value: 'friendly' },
  { label: 'compose.tone.concise', value: 'concise' },
]

/** Send, schedule, template, the assistant and preview: the same bar in every shell. */
export function ComposerActions({
  ai,
  c,
  compact,
  onCancel,
  onPreview,
}: {
  ai: ComposerAi
  c: Composer
  /** Tighter padding, for the floating window. */
  compact?: boolean
  /** Shells that can be closed get a Cancel. */
  onCancel?: () => void
  onPreview: () => void
}) {
  const t = useT()
  const [picking, setPicking] = useState(false)
  const busy = c.sending
  return (
    <div className={barClass(compact)}>
      {c.scheduledAt && (
        <span className="bg-accent/10 text-accent inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-xs">
          {new Date(c.scheduledAt).toLocaleString(currentLocale(), {
            day: 'numeric',
            hour: 'numeric',
            minute: '2-digit',
            month: 'short',
          })}
          <ActionButton
            aria-label={t('compose.clearSchedule')}
            className="size-5"
            onClick={() => {
              c.setScheduledAt('')
              setPicking(false)
            }}
            type="button"
            variant="icon"
          >
            <X className="h-3 w-3" />
          </ActionButton>
        </span>
      )}
      <ActionButton
        className="h-8 min-h-8 px-4"
        disabled={busy || c.offline}
        onClick={() => void c.send()}
        type="button"
        variant="primary"
      >
        <Send className="h-3.5 w-3.5" />
        {t(sendLabel(busy))}
      </ActionButton>
      <ActionButton
        aria-label={t('compose.schedule')}
        aria-pressed={picking}
        disabled={busy}
        onClick={() => setPicking((v) => !v)}
        title={t('compose.schedule')}
        type="button"
        variant="icon"
      >
        <Clock className="h-4 w-4" />
      </ActionButton>
      {picking && (
        <TextField
          aria-label={t('compose.scheduleTime')}
          className="w-44 max-w-full"
          min={localDatetimeMin()}
          onChange={(e) => c.setScheduledAt(e.target.value)}
          type="datetime-local"
          value={c.scheduledAt}
        />
      )}

      <div className="bg-border mx-0.5 h-4 w-px" />

      <div className="relative flex shrink-0">
        <ActionButton
          aria-label={t('compose.polishWithTone', { tone: toneName(ai.tone, t) })}
          density="compact"
          disabled={ai.polishing || busy}
          onClick={() => void ai.polish()}
          title={t('compose.polishWithTone', { tone: toneName(ai.tone, t) })}
          type="button"
          variant="secondary"
        >
          {ai.polishing && <Loader2 className="h-3 w-3 animate-spin" />}
          {!ai.polishing && t('compose.polish')}
        </ActionButton>
        <SelectField
          aria-label={t('compose.polishTone')}
          className="h-8 px-1 text-xs"
          disabled={ai.polishing || busy}
          onChange={(e) => ai.setTone(e.target.value)}
          value={ai.tone}
        >
          {TONES.map((o) => (
            <option key={o.value} value={o.value}>
              {t(o.label)}
            </option>
          ))}
        </SelectField>
      </div>

      {ai.canSuggest && (
        <ActionButton
          aria-label={t('compose.suggestReplies')}
          density="compact"
          disabled={ai.suggesting || busy}
          onClick={() => void ai.suggest()}
          title={t('compose.suggestTitle')}
          type="button"
          variant="secondary"
        >
          {ai.suggesting && <Loader2 className="h-3 w-3 animate-spin" />}
          {!ai.suggesting && t('compose.suggest')}
        </ActionButton>
      )}

      {c.templates.length > 0 && (
        <SelectField
          aria-label={t('compose.applyTemplate')}
          className="max-w-32"
          defaultValue=""
          disabled={busy}
          onChange={(e) => {
            const picked = c.templates.find((tpl) => tpl.id === Number(e.target.value))
            if (picked) c.applyTemplate(picked)
            e.target.value = ''
          }}
        >
          <option disabled value="">
            {t('compose.templates')}
          </option>
          {c.templates.map((tpl) => (
            <option key={tpl.id} value={tpl.id}>
              {tpl.name}
            </option>
          ))}
        </SelectField>
      )}

      <div className="ml-auto flex items-center gap-1">
        <ActionButton
          className="h-8 shrink-0 whitespace-nowrap"
          density="compact"
          disabled={busy}
          onClick={onPreview}
          title={t('compose.previewTitle')}
          type="button"
          variant="outline"
        >
          <Eye className="h-3.5 w-3.5" />
          {t('compose.preview')}
        </ActionButton>
        {onCancel && (
          <ActionButton
            className="h-8 shrink-0"
            density="compact"
            disabled={busy}
            onClick={onCancel}
            type="button"
            variant="secondary"
          >
            {t('common.cancel')}
          </ActionButton>
        )}
      </div>
    </div>
  )
}

function barClass(compact: boolean | undefined): string {
  const base = 'border-border flex shrink-0 items-center gap-1 border-t py-2 select-none'
  // wraps in every shell: a row that scrolled sideways hid Preview and
  // Cancel past the floating window's edge with no sign they were there
  if (compact) return `${base} flex-wrap px-3`
  return `${base} flex-wrap px-2 min-[360px]:px-4`
}

function localDatetimeMin(): string {
  const d = new Date()
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`
}

function toneName(tone: string, t: ReturnType<typeof useT>): string {
  const option = TONES.find((o) => o.value === tone)
  if (option) return t(option.label)
  return tone
}
