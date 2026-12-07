import type { ComponentProps } from 'react'

import { Link } from 'react-router'

import { cn } from '@/lib/cn'

const buttons = {
  card: 'border-border justify-start gap-3 rounded-lg border px-4 py-3 text-left enabled:hover:bg-bg-secondary aria-current:border-accent aria-current:bg-accent/5',
  checkedBox: 'touch-target border-accent bg-accent size-5 shrink-0 rounded border-2',
  confirmLink: 'text-success hover:underline',
  danger:
    'bg-danger min-h-9 rounded-md px-3 py-1.5 text-sm font-medium text-white hover:opacity-90',
  destructiveIcon: 'text-fg-muted hover:bg-danger/10 hover:text-danger size-8 shrink-0 rounded-md',
  destructiveLink: 'text-danger whitespace-nowrap hover:underline',
  destructiveMenuItem:
    'flex w-full justify-start gap-2.5 px-3 py-2 text-left text-sm text-danger hover:bg-danger/10 focus-visible:bg-danger/10',
  destructiveSecondary:
    'text-fg-secondary hover:bg-danger/10 hover:text-danger min-h-9 rounded-md px-3 py-1.5 text-sm',
  detailLink: 'inline-block rounded underline decoration-dotted underline-offset-2 hover:text-fg',
  disclosure: 'text-fg gap-2 rounded-sm font-medium whitespace-nowrap hover:text-accent',
  event:
    'bg-accent/10 text-fg hover:bg-accent/20 block w-full truncate rounded px-1.5 py-0.5 text-left text-xs data-[cancelled=true]:text-fg-muted data-[cancelled=true]:line-through',
  floating: 'bg-accent text-accent-fg size-14 rounded-full shadow-lg active:scale-95',
  icon: 'text-fg-muted hover:bg-bg-secondary hover:text-fg inline-flex size-8 shrink-0 items-center justify-center rounded-md aria-expanded:bg-bg-secondary aria-expanded:text-fg aria-pressed:bg-accent/10 aria-pressed:text-accent aria-busy:animate-spin',
  link: 'text-accent whitespace-nowrap hover:underline',
  menuItem:
    'flex w-full justify-start gap-2.5 px-3 py-2 text-left text-sm text-fg-secondary hover:bg-bg-secondary focus-visible:bg-bg-secondary',
  mutedLink: 'text-fg-muted hover:text-fg hover:underline',
  navigationItem:
    'flex w-full justify-start gap-2.5 rounded-md px-2.5 py-1.5 text-left text-sm text-fg-secondary hover:bg-bg-secondary aria-selected:bg-accent/10 aria-selected:text-fg aria-selected:font-medium aria-pressed:bg-accent/10 aria-pressed:text-fg aria-pressed:font-medium',
  option:
    'w-full justify-start gap-3 px-3 py-2 text-left text-sm text-fg-secondary hover:bg-bg-secondary aria-selected:bg-accent/10 aria-selected:text-fg',
  outline:
    'border-border text-fg-secondary hover:bg-bg-secondary rounded-md border px-2 py-1 text-sm',
  overlay: 'size-11 rounded-md bg-black/60 text-white hover:bg-black/80',
  primary: 'pane-primary',
  row: 'flex w-full justify-start gap-2.5 rounded-md text-left hover:bg-bg-secondary focus-visible:ring-inset',
  secondary:
    'shrink-0 whitespace-nowrap text-fg-secondary hover:bg-bg-secondary min-h-9 rounded-md px-3 py-1.5 text-sm',
  segment:
    'h-full w-full rounded-md px-1.5 py-1 text-xs leading-tight whitespace-nowrap bg-bg-secondary text-fg-muted font-medium hover:bg-bg-tertiary aria-selected:bg-border-strong aria-selected:text-fg aria-selected:font-semibold',
  sortHeader: 'text-fg-muted hover:text-fg text-mini font-semibold tracking-wider uppercase',
  star: 'text-fg-muted hover:bg-bg-secondary aria-pressed:text-warning rounded',
  swatch: 'size-5 rounded-full aria-pressed:ring-fg aria-pressed:ring-2 aria-pressed:ring-offset-1',
  tab: 'text-fg-secondary hover:bg-bg-secondary aria-pressed:bg-accent/10 aria-selected:bg-accent/10 aria-selected:text-fg aria-pressed:text-fg rounded-md px-2.5 py-1 text-sm',
  thumbnail:
    'border-border max-w-full overflow-hidden rounded-md border hover:shadow-md focus-visible:ring-inset',
  viewToggle:
    'text-fg-secondary hover:bg-bg-secondary aria-pressed:bg-fg aria-pressed:text-bg aria-pressed:hover:bg-fg shrink-0 rounded-md px-3 py-1.5 text-sm font-medium whitespace-nowrap transition-none',
}

export function ActionButton({
  className,
  density = 'standard',
  revealOnHover = false,
  variant,
  ...props
}: ComponentProps<'button'> & {
  density?: 'compact' | 'standard'
  revealOnHover?: boolean
  variant: keyof typeof buttons
}) {
  return (
    <button
      className={cn(
        'focus-visible:ring-accent inline-flex items-center justify-center gap-1.5 transition-colors focus-visible:ring-2 disabled:opacity-50',
        buttons[variant],
        revealOnHover &&
          'pointer-fine:opacity-0 pointer-fine:group-hover/action:opacity-100 pointer-fine:focus-visible:opacity-100',
        density === 'compact' && 'min-h-0 text-xs pointer-coarse:min-h-11',
        className
      )}
      {...props}
    />
  )
}

const fieldStyle = {
  inline: 'text-fg min-w-0 flex-1 bg-transparent py-2 text-sm outline-none',
  standard: 'pane-field',
}

const links = {
  filename: 'text-fg-secondary hover:underline',
  icon: buttons.icon,
  inline: 'text-accent hover:underline',
  inverse: 'text-white hover:underline',
  join: 'bg-accent text-accent-fg sm:text-accent flex min-h-11 w-full items-center justify-center gap-1.5 rounded-md text-sm font-medium sm:inline-flex sm:min-h-0 sm:w-auto sm:justify-start sm:bg-transparent sm:text-xs sm:font-normal sm:hover:underline',
  link: cn(buttons.link, 'inline-flex min-h-9 items-center justify-center gap-1.5'),
  outline: cn(buttons.outline, 'inline-flex min-h-9 items-center justify-center gap-1.5'),
  quiet: 'text-fg-muted underline hover:text-fg',
  secondary: cn(buttons.secondary, 'inline-flex min-h-9 items-center justify-center gap-1.5'),
}

export function ActionLink({
  className,
  variant = 'secondary',
  ...props
}: ComponentProps<'a'> & { variant?: keyof typeof links }) {
  return (
    <a
      className={cn('focus-visible:ring-accent focus-visible:ring-2', links[variant], className)}
      {...props}
    />
  )
}

export function AppNavLink({
  placement,
  ...props
}: ComponentProps<typeof Link> & { placement: 'bottom' | 'rail' }) {
  return (
    <Link
      className={cn(
        'text-fg-muted focus-visible:ring-accent relative flex items-center justify-center transition-colors focus-visible:ring-2',
        placement === 'rail'
          ? 'hover:bg-bg-tertiary hover:text-fg-secondary aria-[current=page]:bg-bg-tertiary aria-[current=page]:text-fg size-9 rounded-md'
          : 'text-mini aria-[current=page]:text-accent flex-1 flex-col gap-0.5 py-2'
      )}
      {...props}
    />
  )
}

export function ChoiceField({
  className,
  ...props
}: ComponentProps<'input'> & { type: 'checkbox' | 'radio' }) {
  return (
    <input className={cn('accent-accent size-4 shrink-0 align-middle', className)} {...props} />
  )
}

export function FilePickerInput(props: Omit<ComponentProps<'input'>, 'className' | 'type'>) {
  return <input hidden type="file" {...props} />
}

export function SelectField({
  appearance = 'standard',
  className,
  ...props
}: ComponentProps<'select'> & { appearance?: keyof typeof fieldStyle }) {
  return <select className={cn(fieldStyle[appearance], className)} {...props} />
}

export function TextAreaField({
  appearance = 'standard',
  className,
  ...props
}: ComponentProps<'textarea'> & { appearance?: 'editor' | 'standard' }) {
  return (
    <textarea
      className={cn(
        appearance === 'editor'
          ? 'text-fg placeholder:text-fg-muted block w-full resize-none border-0 bg-transparent px-3 py-2 text-sm leading-[normal] outline-none'
          : 'pane-field',
        className
      )}
      {...props}
    />
  )
}

export function TextField({
  appearance = 'standard',
  className,
  ...props
}: ComponentProps<'input'> & { appearance?: keyof typeof fieldStyle }) {
  return <input className={cn(fieldStyle[appearance], className)} {...props} />
}
export function TextLink({
  className,
  variant = 'link',
  ...props
}: ComponentProps<typeof Link> & { variant?: 'link' | 'mutedLink' | 'panel' }) {
  return (
    <Link
      className={cn(
        variant === 'panel'
          ? 'hover:bg-bg-secondary focus-visible:ring-accent flex transition-colors focus-visible:ring-2'
          : ['text-sm', buttons[variant]],
        className
      )}
      {...props}
    />
  )
}
