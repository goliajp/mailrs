import type { ScopePreset } from './scopes'

import { useState } from 'react'

import { ActionButton, ChoiceField, TextField } from '@/components/ui/form-controls'
import { useT } from '@/i18n'

import { SCOPE_PRESETS } from './scopes'

export function CreateKeyForm({
  busy,
  onCancel,
  onCreate,
}: {
  busy: boolean
  onCancel: () => void
  onCreate: (values: { expiresAt?: string; name: string; preset: ScopePreset }) => void
}) {
  const t = useT()
  const [expiry, setExpiry] = useState('')
  const [name, setName] = useState('')
  const [preset, setPreset] = useState<ScopePreset>('mail:write')

  const validExpiry = !expiry || Date.parse(expiry) > Date.now()
  const canSubmit = name.trim().length > 0 && validExpiry && !busy

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault()
    if (!canSubmit) return
    onCreate({
      expiresAt: expiry ? new Date(expiry).toISOString() : undefined,
      name: name.trim(),
      preset,
    })
  }

  return (
    <form
      className="border-border bg-surface shadow-elevation-1 rounded-lg border p-4"
      onSubmit={handleSubmit}
    >
      <div className="grid gap-4 sm:grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)]">
        <div className="space-y-4">
          <label className="block">
            <span className="text-fg-secondary mb-1.5 block text-xs font-medium">
              {t('settings.rules.name')}
            </span>
            <TextField
              autoFocus
              className="w-full"
              onChange={(e) => setName(e.target.value)}
              placeholder="ci-deploy-bot"
              value={name}
            />
            <span className="text-fg-muted text-mini mt-1.5 block">
              {t('settings.apiKeys.nameHelp')}
            </span>
          </label>

          <label className="block">
            <span className="text-fg-secondary mb-1.5 block text-xs font-medium">
              {t('settings.apiKeys.expiry')}
            </span>
            <TextField
              onChange={(e) => setExpiry(e.target.value)}
              type="datetime-local"
              value={expiry}
            />
          </label>
        </div>
        <fieldset>
          <legend className="text-fg-secondary mb-1.5 block text-xs font-medium">
            {t('settings.apiKeys.access')}
          </legend>
          <div className="space-y-1">
            {SCOPE_PRESETS.map((option) => (
              <ScopeOption
                checked={option.value === preset}
                description={t(option.description)}
                key={option.value}
                label={t(option.label)}
                onSelect={() => setPreset(option.value)}
              />
            ))}
          </div>
        </fieldset>
      </div>

      <div className="mt-4 flex gap-2">
        <ActionButton disabled={!canSubmit} type="submit" variant="primary">
          {t('settings.apiKeys.createKey')}
        </ActionButton>
        <ActionButton onClick={onCancel} type="button" variant="secondary">
          {t('common.cancel')}
        </ActionButton>
      </div>
    </form>
  )
}

function optionClass(checked: boolean): string {
  const base = 'flex cursor-pointer items-start gap-2 rounded-md border px-3 py-2 transition-colors'
  if (checked) return `${base} border-accent bg-accent/5`
  return `${base} border-border hover:bg-bg-secondary`
}

function ScopeOption({
  checked,
  description,
  label,
  onSelect,
}: {
  checked: boolean
  description: string
  label: string
  onSelect: () => void
}) {
  return (
    <label className={optionClass(checked)}>
      <ChoiceField
        checked={checked}
        className="mt-0.5"
        name="agent-key-scope"
        onChange={onSelect}
        type="radio"
      />
      <span className="min-w-0">
        <span className="block text-sm">{label}</span>
        <span className="text-fg-muted text-mini block">{description}</span>
      </span>
    </label>
  )
}
