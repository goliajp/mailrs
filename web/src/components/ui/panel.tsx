import type { ComponentProps, HTMLAttributes } from 'react'

import { cn } from '@/lib/cn'

type PanelProps =
  | (ComponentProps<'form'> & { as: 'form' })
  | (HTMLAttributes<HTMLElement> & { as?: 'div' | 'li' | 'section' | 'ul' })

export function Panel(props: PanelProps) {
  const style = cn(
    'border-border min-w-0 rounded-lg border wrap-anywhere',
    props.as === 'ul' ? 'divide-border divide-y' : 'p-4',
    props.className
  )
  if (props.as === 'form') {
    const { as: Tag, ...rest } = props
    return <Tag {...rest} className={style} />
  }
  const { as: Tag = 'div', ...rest } = props
  return <Tag {...rest} className={style} />
}
