import { ActionButton } from '@/components/ui/form-controls'
import { cn } from '@/lib/cn'
/**
 * A button in the reading pane's header bar.
 *
 * `disabled` is a real prop now. The prev/next arrows faked it with
 * `pointer-events-none opacity-30`, which blocks the mouse and not the
 * keyboard — tab to the greyed arrow, press Enter, and it moved. It
 * also announced as an ordinary enabled button, and `opacity-30` on
 * `text-fg-muted` is below any readable contrast.
 */
export function HdrBtn({
  children,
  className,
  disabled,
  onClick,
  title,
}: {
  children: React.ReactNode
  className?: string
  disabled?: boolean
  onClick: () => void
  title: string
}) {
  return (
    <ActionButton
      className={cn('size-7', className)}
      disabled={disabled}
      onClick={onClick}
      title={title}
      type="button"
      variant="icon"
    >
      {children}
    </ActionButton>
  )
}

export function SmBtn({
  children,
  onClick,
  title,
}: {
  children: React.ReactNode
  onClick: () => void
  title: string
}) {
  return (
    <ActionButton className="h-7 w-7" onClick={onClick} title={title} variant="icon">
      {children}
    </ActionButton>
  )
}
