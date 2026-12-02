export function SectionHeader({
  actions,
  id,
  subtitle,
  title,
}: {
  actions?: React.ReactNode
  id?: string
  subtitle?: string
  title: string
}) {
  return (
    <header className="border-border mb-5 grid content-start items-center gap-x-4 gap-y-1.5 border-b pb-4 @xl:min-h-24 @xl:grid-cols-[minmax(0,1fr)_auto] @5xl:min-h-20">
      <h2 className="pane-heading" id={id}>
        {title}
      </h2>
      {actions && <div className="flex min-w-0 flex-wrap items-center gap-2">{actions}</div>}
      {subtitle && <p className="text-fg-secondary text-sm @xl:col-span-full">{subtitle}</p>}
    </header>
  )
}
