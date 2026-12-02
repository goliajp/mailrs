export function UsageMeter({
  capacity,
  label,
  used,
}: {
  capacity: number
  label: string
  used: number
}) {
  const share = capacity > 0 ? Math.max(0, Math.min(1, used / capacity)) : 0
  return (
    <div
      aria-label={label}
      aria-valuemax={100}
      aria-valuemin={0}
      aria-valuenow={Math.round(share * 100)}
      className="bg-border mt-2 h-2 overflow-hidden rounded-full"
      role="meter"
    >
      <div className={`h-full ${meterTone(share)}`} style={{ width: `${share * 100}%` }} />
    </div>
  )
}

function meterTone(share: number): string {
  if (share >= 0.9) return 'bg-danger'
  if (share >= 0.7) return 'bg-warning'
  return 'bg-accent'
}
