import { useAtom } from 'jotai'
import { Fragment } from 'react'
import { useNavigate } from 'react-router'

import { ActionButton } from '@/components/ui/form-controls'
import { selectedDomainsAtom } from '@/store/ui'

/**
 * One button per domain the reader can see, under the inbox in the icon
 * rail: reading one domain's mail, or all of it again.
 *
 * The label is the whole domain, allowed to wrap after a dot. It was the
 * first three letters, which read as a cut-off word ("gol") and gave
 * golia.jp and golia.ai the same name.
 */
export function SidebarDomains({ domains, mailOpen }: { domains: string[]; mailOpen: boolean }) {
  const [selected, setSelected] = useAtom(selectedDomainsAtom)
  const navigate = useNavigate()
  return domains.map((d) => {
    const active = mailOpen && selected.length === 1 && selected[0] === d
    return (
      <ActionButton
        aria-label={d}
        aria-pressed={active}
        className="block w-12 px-0.5 py-1 text-center text-[9px] leading-tight break-words"
        key={d}
        onClick={() => {
          setSelected(nextSelection(active, d))
          if (!mailOpen) navigate('/mail')
        }}
        title={d}
        type="button"
        variant="tab"
      >
        {breakAfterDots(d)}
      </ActionButton>
    )
  })
}

function breakAfterDots(domain: string) {
  return domain.split('.').map((part, i, parts) => {
    if (i === parts.length - 1) return <Fragment key={i}>{part}</Fragment>
    return (
      <Fragment key={i}>
        {part}.<wbr />
      </Fragment>
    )
  })
}

function nextSelection(active: boolean, domain: string): string[] {
  if (active) return []
  return [domain]
}
