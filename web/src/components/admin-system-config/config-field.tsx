import type { ConfigEntry } from './entry'

import { useEffect, useState } from 'react'

import { ActionButton, TextField } from '@/components/ui/form-controls'
import { currentLocale, type Key, useT } from '@/i18n'

import { resetVerb } from './entry'
import { ReadOnlyField } from './read-only-field'

const SOURCE_STYLES: Record<string, string> = {
  database: 'bg-accent/10 text-accent',
  default: 'bg-bg-secondary text-fg-muted',
  env: 'bg-warning/10 text-warning',
  unknown: 'bg-bg-secondary text-fg-muted',
}

// "database" is the wire name; the value is kept in the network kevy hash
const SOURCE_LABELS: Record<string, Key> = {
  database: 'admin.config.source.database',
  default: 'admin.config.source.default',
  env: 'admin.config.source.env',
  unknown: 'admin.config.source.unknown',
}

/** One setting: an input when a running process reads it, otherwise where it is set. */
export function ConfigField({
  entry,
  onReset,
  onSave,
  saving,
}: {
  entry: ConfigEntry
  onReset: (entry: ConfigEntry) => void
  onSave: (key: string, value: string) => void
  saving: boolean
}) {
  const t = useT()
  const [localValue, setLocalValue] = useState(entry.value ?? '')

  // a draft follows the stored value whenever that changes
  useEffect(() => {
    setLocalValue(entry.value ?? '')
  }, [entry.value])

  const dirty = localValue !== (entry.value ?? '')
  const saved = savedBy(entry, t)

  const resetButton = entry.source === 'database' && (
    <ActionButton
      className="text-xs"
      onClick={() => onReset(entry)}
      type="button"
      variant="destructiveLink"
    >
      {t(resetVerb(entry))}
    </ActionButton>
  )

  if (!entry.editable) {
    return (
      <ReadOnlyField
        badge={<SourceBadge source={entry.source} />}
        description={entry.description}
        envVar={entry.env_var}
        label={entry.key}
        note={entry.note}
        reset={resetButton}
        value={entry.value}
      />
    )
  }

  return (
    <div className="border-border border-b px-4 py-4 last:border-0">
      <div className="mb-1.5 flex flex-wrap items-center gap-2">
        <code className="text-fg text-sm font-medium">{entry.key}</code>
        <SourceBadge source={entry.source} />
        {saved && <span className="text-fg-muted text-xs">{saved}</span>}
      </div>
      {entry.description && <p className="text-fg-secondary mb-2 text-xs">{entry.description}</p>}
      <div className="flex flex-wrap items-center gap-3">
        <TextField
          aria-label={entry.key}
          className="w-full max-w-md tabular-nums"
          onChange={(e) => setLocalValue(e.target.value)}
          type="text"
          value={localValue}
        />
        <ActionButton
          disabled={!dirty || saving}
          onClick={() => onSave(entry.key, localValue)}
          type="button"
          variant="primary"
        >
          {t(saveLabel(saving))}
        </ActionButton>
        {resetButton}
      </div>
    </div>
  )
}

function savedBy(entry: ConfigEntry, t: ReturnType<typeof useT>): null | string {
  if (entry.updated_at === undefined) return null
  const on = new Date(entry.updated_at * 1000).toLocaleString(currentLocale())
  if (entry.updated_by) return t('admin.config.savedBy', { by: entry.updated_by, on })
  return t('admin.config.savedOn', { on })
}

function saveLabel(saving: boolean): Key {
  if (saving) return 'admin.saving'
  return 'admin.save'
}

function SourceBadge({ source }: { source: string }) {
  const t = useT()
  const style = SOURCE_STYLES[source] ?? SOURCE_STYLES.default
  const label = sourceLabel(source, t)
  return <span className={`rounded px-1.5 py-0.5 text-xs font-medium ${style}`}>{label}</span>
}

function sourceLabel(source: string, t: ReturnType<typeof useT>): string {
  const key = SOURCE_LABELS[source]
  if (key) return t(key)
  return source
}
