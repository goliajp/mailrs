type AdminSectionProps = {
  children: React.ReactNode
  description?: string
  title: string
}

/** A titled, bordered block of an admin page — one group of settings or figures. */
export function AdminSection({ children, description, title }: AdminSectionProps) {
  return (
    <section aria-label={title} className="border-border overflow-hidden rounded-lg border">
      <div className="border-border bg-bg-secondary border-b px-4 py-2.5">
        <h3 className="text-sm font-semibold">{title}</h3>
        {description && <p className="text-fg-secondary mt-1 text-xs">{description}</p>}
      </div>
      {children}
    </section>
  )
}
