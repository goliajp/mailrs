import type { Lang } from '@/i18n'

import { useAtom } from 'jotai'

import { ActionButton } from '@/components/ui/form-controls'
import { chosenLangAtom, LANGS, useT } from '@/i18n'

import { Field } from './_shared'

const NAME: Record<Lang, 'lang.name.en' | 'lang.name.ja' | 'lang.name.zh'> = {
  en: 'lang.name.en',
  ja: 'lang.name.ja',
  zh: 'lang.name.zh',
}

/** The interface language: the browser's, or one chosen here. */
export function LanguageField() {
  const t = useT()
  const [chosen, setChosen] = useAtom(chosenLangAtom)
  return (
    <Field label={t('lang.setting')}>
      <div className="flex flex-wrap gap-1">
        <ActionButton
          aria-pressed={chosen === null}
          onClick={() => setChosen(null)}
          type="button"
          variant="tab"
        >
          {t('lang.setting.browser')}
        </ActionButton>
        {LANGS.map((l) => (
          <ActionButton
            aria-pressed={chosen === l}
            key={l}
            lang={l}
            onClick={() => setChosen(l)}
            type="button"
            variant="tab"
          >
            {t(NAME[l])}
          </ActionButton>
        ))}
      </div>
    </Field>
  )
}
