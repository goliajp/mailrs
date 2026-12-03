/** Labelled measurements that reflow with their containing section. */
export function AdminFigures({
  items,
}: {
  items: readonly { detail?: string; label: string; value: string }[]
}) {
  return (
    <dl className="grid grid-cols-2 gap-x-6 gap-y-4 text-sm @2xl:grid-cols-4">
      {items.map((item) => (
        <div key={item.label}>
          <dt className="text-fg-muted text-xs">{item.label}</dt>
          <dd className="text-fg mt-1 text-lg font-semibold tabular-nums">{item.value}</dd>
          {item.detail && <dd className="text-fg-muted text-xs">{item.detail}</dd>}
        </div>
      ))}
    </dl>
  )
}
