/** Unknown is a dash. Both zero and a negative limit disable enforcement. */
export function quotaLabel(bytes: null | number | undefined, unlimited: string): string {
  if (bytes === null || bytes === undefined) return '—'
  if (bytes <= 0) return unlimited
  return formatBytes(bytes)
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`
}
