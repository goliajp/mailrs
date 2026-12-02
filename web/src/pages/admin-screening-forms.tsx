import type { HashBody, ObservationBody } from '@/wire/schemas/screening'

import { Button, toast } from '@goliapkg/gds'
import { useState } from 'react'

import { SelectField, TextField } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { wireAddScreeningHash, wireAddScreeningObservation } from '@/wire/endpoints/screening'

/** Record a file as known bad or known good. */
export function HashForm({ onDone }: { onDone: () => void }) {
  const t = useT()
  const [sha256, setSha] = useState('')
  const [stance, setStance] = useState<'allow' | 'deny'>('deny')
  const [reason, setReason] = useState('')
  const save = async () => {
    const body: HashBody = { reason, sha256: sha256.trim(), stance }
    try {
      await wireAddScreeningHash(body)
      toast.success(t('admin.screening.recorded'))
      setSha('')
      setReason('')
      onDone()
    } catch (e) {
      toast.error(errorText(e, t('admin.screening.failed')))
    }
  }
  return (
    <form
      className="flex flex-wrap items-end gap-2 text-sm"
      onSubmit={(e) => {
        e.preventDefault()
        void save()
      }}
    >
      <SelectField
        aria-label={t('admin.screening.hashStance')}
        onChange={(e) => setStance(e.target.value as 'allow' | 'deny')}
        value={stance}
      >
        <option value="deny">{t('admin.screening.knownBad')}</option>
        <option value="allow">{t('admin.screening.knownGood')}</option>
      </SelectField>
      <TextField
        aria-label="SHA-256"
        className="w-96 max-w-full font-mono"
        onChange={(e) => setSha(e.target.value)}
        placeholder={t('admin.screening.shaPlaceholder')}
        value={sha256}
      />
      <TextField
        aria-label={t('admin.screening.hashReason')}
        className="min-w-64 flex-1"
        onChange={(e) => setReason(e.target.value)}
        placeholder={t('admin.screening.why')}
        value={reason}
      />
      <Button disabled={sha256.trim().length !== 64 || !reason.trim()} size="sm" type="submit">
        {t('admin.screening.record')}
      </Button>
    </form>
  )
}

/** Record an incident or a manual allow or deny. */
export function ObservationForm({ onDone }: { onDone: () => void }) {
  const t = useT()
  const [source, setSource] = useState<ObservationBody['source']>('incident')
  const [kind, setKind] = useState<ObservationBody['kind']>('ip')
  const [stance, setStance] = useState<'allow' | 'deny'>('deny')
  const [value, setValue] = useState('')
  const [reason, setReason] = useState('')
  const save = async () => {
    try {
      await wireAddScreeningObservation({ kind, reason, source, stance, value })
      toast.success(t('admin.screening.recorded'))
      setValue('')
      setReason('')
      onDone()
    } catch (e) {
      toast.error(errorText(e, t('admin.screening.failed')))
    }
  }
  return (
    <form
      className="flex flex-wrap items-end gap-2 text-sm"
      onSubmit={(e) => {
        e.preventDefault()
        void save()
      }}
    >
      <SelectField
        aria-label={t('admin.aliases.source')}
        onChange={(e) => setSource(e.target.value as ObservationBody['source'])}
        value={source}
      >
        <option value="incident">{t('admin.screening.incident')}</option>
        <option value="manual">{t('admin.screening.manual')}</option>
      </SelectField>
      <SelectField
        aria-label={t('admin.screening.stance')}
        onChange={(e) => setStance(e.target.value as 'allow' | 'deny')}
        value={stance}
      >
        <option value="deny">{t('admin.screening.deny')}</option>
        <option value="allow">{t('admin.screening.allow')}</option>
      </SelectField>
      <SelectField
        aria-label={t('admin.col.type')}
        onChange={(e) => setKind(e.target.value as ObservationBody['kind'])}
        value={kind}
      >
        <option value="ip">{t('admin.col.address')}</option>
        <option value="cidr">{t('admin.screening.network')}</option>
        <option value="sender_domain">{t('admin.screening.senderDomain')}</option>
        <option value="link_domain">{t('admin.screening.linkDomain')}</option>
      </SelectField>
      <TextField
        aria-label={t('admin.greylist.value')}
        className="w-56 font-mono"
        onChange={(e) => setValue(e.target.value)}
        placeholder="203.0.113.9"
        value={value}
      />
      <TextField
        aria-label={t('admin.screening.reason')}
        className="min-w-64 flex-1"
        onChange={(e) => setReason(e.target.value)}
        placeholder={t('admin.screening.reasonPlaceholder')}
        value={reason}
      />
      <Button disabled={!value.trim() || !reason.trim()} size="sm" type="submit">
        {t('admin.screening.record')}
      </Button>
    </form>
  )
}

function errorText(e: unknown, fallback: string): string {
  if (e instanceof Error) return e.message
  return fallback
}
