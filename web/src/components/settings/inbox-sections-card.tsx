import { Switch, toast } from '@goliapkg/gds'
import { useAtom } from 'jotai'

import { SelectField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { useSectionedInbox, useSetSectionedInbox } from '@/hooks/use-sectioned-inbox'
import { useT } from '@/i18n'
import { FOLLOWUP_DAY_CHOICES, followupDaysAtom } from '@/store/inbox-sections'

import { Field } from './_shared'
import { errorText } from './rules-shared'

/**
 * The sectioned inbox: on or off, saved on the server for the phone apps
 * too, and when a follow-up is due, kept in this browser.
 */
export function InboxSectionsCard() {
  const t = useT()
  const on = useSectionedInbox()
  const save = useSetSectionedInbox()
  const [days, setDays] = useAtom(followupDaysAtom)
  const turn = (value: boolean) => save.mutate(value, { onError: (e) => toast.error(errorText(e)) })
  return (
    <Panel>
      <div className="space-y-3">
        <Field label={t('settings.sections.toggle')}>
          <Switch aria-label={t('settings.sections.toggle')} checked={on} onChange={turn} />
        </Field>
        <Field label={t('settings.sections.days')}>
          <label className="flex items-center gap-2 text-sm">
            <SelectField
              aria-label={t('settings.sections.days')}
              onChange={(e) => setDays(Number(e.target.value))}
              value={days}
            >
              {FOLLOWUP_DAY_CHOICES.map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </SelectField>
            {t('settings.sections.daysUnit')}
          </label>
        </Field>
        <p className="text-fg-muted text-xs">{t('settings.sections.help')}</p>
      </div>
    </Panel>
  )
}
