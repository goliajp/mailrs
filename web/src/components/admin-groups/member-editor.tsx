import { ActionButton, TextField } from '@/components/ui/form-controls'
import { useT } from '@/i18n'

type MemberEditorProps = {
  adding: boolean
  canAdd?: boolean
  canRemove?: boolean
  draft: string
  empty: string
  members: string[]
  onAdd: () => void
  onChange: (address: string) => void
  onRemove: (address: string) => void
}

export function MemberEditor({
  adding,
  canAdd = true,
  canRemove = true,
  draft,
  empty,
  members,
  onAdd,
  onChange,
  onRemove,
}: MemberEditorProps) {
  const t = useT()
  return (
    <section aria-label={t('admin.members')}>
      <h4 className="text-fg-secondary mb-2 text-xs font-medium">{t('admin.members')}</h4>
      {canAdd && (
        <form
          className="mb-2 flex max-w-xl gap-2"
          onSubmit={(event) => {
            event.preventDefault()
            if (!adding && draft.trim()) onAdd()
          }}
        >
          <TextField
            aria-label={t('admin.newMemberAddress')}
            className="min-w-0 flex-1"
            onChange={(event) => onChange(event.target.value)}
            placeholder="user@example.com"
            value={draft}
          />
          <ActionButton disabled={adding || !draft.trim()} type="submit" variant="primary">
            {t(adding ? 'admin.adding' : 'admin.addMember')}
          </ActionButton>
        </form>
      )}
      {members.length ? (
        <ul className="divide-border divide-y text-sm">
          {members.map((address) => (
            <li className="flex items-center justify-between gap-3 py-1.5" key={address}>
              <span className="text-fg-secondary break-all">{address}</span>
              {canRemove && (
                <ActionButton
                  onClick={() => onRemove(address)}
                  type="button"
                  variant="destructiveLink"
                >
                  {t('admin.remove')}
                </ActionButton>
              )}
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-fg-muted text-xs">{empty}</p>
      )}
    </section>
  )
}
