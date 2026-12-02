import type { ComponentProps } from 'react'

import { cn } from '@/lib/cn'

const positions = {
  aboveEnd: 'absolute right-0 bottom-full mb-1',
  aboveStart: 'absolute bottom-full left-0 mb-1',
  belowEnd: 'absolute right-0 top-full mt-1',
  cursor: 'fixed hidden md:block',
}

export function MenuSurface({
  className,
  position,
  ...props
}: ComponentProps<'div'> & { position: keyof typeof positions }) {
  return (
    <div
      className={cn(
        'border-border bg-surface shadow-elevation-2 z-50 max-h-[calc(100dvh-1rem)] w-48 max-w-[calc(100vw-1rem)] overflow-y-auto overscroll-contain rounded-md border py-1',
        positions[position],
        className
      )}
      {...props}
    />
  )
}
