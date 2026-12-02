import type { ComponentProps } from 'react'

import { cn } from '@/lib/cn'
import {
  MAIL_ROW_CONTENT,
  MAIL_ROW_FOCUS,
  mailRowClass,
  type MailRowState,
} from '@/lib/list-row-class'

/** An independent row, its content button, or a hit area underneath sibling actions. */
export function MailRowButton({
  layout,
  state = {},
  ...props
}: Omit<ComponentProps<'button'>, 'className'> & {
  layout: 'content' | 'overlay' | 'row'
  state?: MailRowState
}) {
  const style =
    layout === 'row'
      ? cn(mailRowClass(state), 'min-w-0 flex-1')
      : cn(MAIL_ROW_FOCUS, layout === 'overlay' ? 'absolute inset-0 z-0' : MAIL_ROW_CONTENT)
  return <button className={style} type="button" {...props} />
}
