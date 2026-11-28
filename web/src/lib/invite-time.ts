import { currentLocale } from '@/i18n'
// Turning an iCalendar date-time into something a person reads. Split out
// of invite-card on 2026-08-02; the component is JSX, this is not.

// Mirrors crates/server/src/ical/mod.rs CalDateTime — externally-tagged
// enum from Rust derive(Serialize). Real wire shapes:
//   { "Utc": "2026-05-01T14:00:00Z" }
//   { "Floating": "2026-05-01T14:00:00" }
//   { "Zoned": { "tz_name": "Asia/Tokyo", "local": "2026-05-01T14:00:00" } }
//   { "Date": "2026-05-01" }
export type CalDateTime =
  | string // tolerant fallback
  | { Date: string }
  | { Floating: string }
  | { Utc: string }
  | { Zoned: { local: string; tz_name: string } }

export function fmtHm(d: Date): string {
  return d.toLocaleTimeString(currentLocale(), { hour: '2-digit', minute: '2-digit' })
}

/// Narrow timeline render: drop the year, and if start and end fall on the
/// same calendar day, render only the time of `end`. So a 60-min meeting
/// becomes `4月16日 19:30 → 20:00` instead of `2026年4月16日 19:30 →
/// 2026年4月16日 20:00`. Returns '' when there's no start to show.
export function formatCompactRange(
  start: CalDateTime | null | undefined,
  end: CalDateTime | null | undefined
): string {
  const shortDate: Intl.DateTimeFormatOptions = { day: 'numeric', month: 'short' }
  if (isDateOnly(start)) return allDayRange(start, end, shortDate)
  const sd = toLocalDate(start)
  if (!sd) return ''
  const sLabel = `${sd.toLocaleDateString(currentLocale(), shortDate)} ${fmtHm(sd)}`
  const ed = toLocalDate(end)
  if (!ed) return sLabel
  const sameDay =
    sd.getFullYear() === ed.getFullYear() &&
    sd.getMonth() === ed.getMonth() &&
    sd.getDate() === ed.getDate()
  const eLabel = sameDay
    ? fmtHm(ed)
    : `${ed.toLocaleDateString(currentLocale(), shortDate)} ${fmtHm(ed)}`
  return `${sLabel} → ${eLabel}`
}

export function formatDateTime(dt: CalDateTime | null | undefined): string {
  const iso = pickIso(dt)
  if (!iso) return ''
  const d = toLocalDate(dt)
  if (!d) return iso
  // A date is a date. An all-day event has no offset, and giving it one
  // is how it lands on the wrong day for readers west of the organiser.
  if (isDateOnly(dt)) {
    return d.toLocaleDateString(currentLocale(), { dateStyle: 'medium', timeZone: 'UTC' })
  }
  return d.toLocaleString(currentLocale(), {
    dateStyle: 'medium',
    timeStyle: 'short',
  })
}

/// When an answer was recorded, as a person reads it.
///
/// `rsvp_at` is stored as **Unix seconds in a string** — the server
/// writes `now_secs().to_string()` — and `formatDateTime` reads ISO
/// strings, so it handed the digits straight back and the card said
/// "You accepted 1787223869". Anything that is all digits is seconds.
export function formatEpochOrIso(v: null | string | undefined): string {
  if (!v) return ''
  if (/^\d+$/.test(v)) {
    const d = new Date(Number(v) * 1000)
    return isNaN(d.getTime())
      ? ''
      : d.toLocaleString(currentLocale(), { dateStyle: 'medium', timeStyle: 'short' })
  }
  return formatDateTime(v)
}

export function formatLocalRange(
  start: CalDateTime | null | undefined,
  end: CalDateTime | null | undefined
): string {
  if (isDateOnly(start)) return allDayRange(start, end, { dateStyle: 'medium' })
  const s = formatDateTime(start)
  if (!s) return ''
  const from = toLocalDate(start)
  const until = toLocalDate(end)
  if (from && until && !isDateOnly(end) && from.toDateString() === until.toDateString()) {
    return `${s} → ${until.toLocaleTimeString(currentLocale(), { timeStyle: 'short' })}`
  }
  const e = formatDateTime(end)
  if (!e) return s
  return `${s} → ${e}`
}

/// The organiser's clock at an instant: "22:00 PDT", or `null` when the
/// reader is in the organiser's zone.
///
/// `zone` is the IANA name the server resolved the `TZID` to (a Windows
/// name like "Pacific Standard Time" included). The instant is formatted
/// in it with the platform's zone database, so the time and the
/// abbreviation are the ones in force on that date — PDT in October, PST
/// in November — never a fixed label read off the `TZID`.
export function formatOrganiserClock(
  instantIso: string,
  zone: string,
  readerZone: string = Intl.DateTimeFormat().resolvedOptions().timeZone
): null | string {
  if (zone === readerZone) return null
  const d = new Date(instantIso)
  if (isNaN(d.getTime())) return null
  const clock = d.toLocaleTimeString(currentLocale(), {
    hour: '2-digit',
    minute: '2-digit',
    timeZone: zone,
  })
  const date = d.toLocaleDateString(currentLocale(), { dateStyle: 'medium', timeZone: zone })
  const readerDate = d.toLocaleDateString(currentLocale(), {
    dateStyle: 'medium',
    timeZone: readerZone,
  })
  const time = date === readerDate ? clock : `${date} ${clock}`
  // abbreviations like PDT exist in English; other locales spell GMT-7
  const abbreviation = new Intl.DateTimeFormat('en-US', { timeZone: zone, timeZoneName: 'short' })
    .formatToParts(d)
    .find((p) => p.type === 'timeZoneName')?.value
  if (!abbreviation) return time
  return `${time} ${abbreviation}`
}

/// The event's own zone, when it is not the reader's.
///
/// Gmail shows both, and it is right to: "08:00" alone is a different
/// claim from "08:00 here, 16:00 where the organiser scheduled it", and
/// the second is what somebody joining a call across the Pacific needs
/// to check.
export function formatOrganiserTime(
  dt: CalDateTime | null | undefined,
  tzName: null | string | undefined,
  readerStart?: CalDateTime | null
): null | string {
  if (!dt || !tzName) return null
  const iso = pickIso(dt)
  if (!iso || isDateOnly(dt)) return null
  const reader = Intl.DateTimeFormat().resolvedOptions().timeZone
  if (!reader || sameZone(reader, tzName)) return null
  // The wall-clock the organiser wrote, which is already in their zone —
  // no conversion, just a label. Converting it again through Intl would
  // require the browser to know a Windows zone name, which it does not.
  const wall = iso.replace(/Z$/, '')
  const hhmm = wall.slice(11, 16)
  if (!hhmm) return null
  const at = toLocalDate(readerStart)
  const day = new Date(wall.slice(0, 10) + 'T00:00:00Z')
  if (at && !isNaN(day.getTime())) {
    const date = day.toLocaleDateString(currentLocale(), { dateStyle: 'medium', timeZone: 'UTC' })
    if (date !== at.toLocaleDateString(currentLocale(), { dateStyle: 'medium' })) {
      return `${date} ${hhmm} ${tzName}`
    }
  }
  return `${hhmm} ${tzName}`
}

export function isDateOnly(dt: CalDateTime | null | undefined): boolean {
  return typeof dt === 'string' ? /^\d{4}-\d{2}-\d{2}$/.test(dt) : !!dt && 'Date' in dt
}

export function isUtc(dt: CalDateTime | null | undefined): boolean {
  if (!dt) return false
  if (typeof dt === 'string') return dt.endsWith('Z')
  return 'Utc' in dt
}

export function pickIso(dt: CalDateTime | null | undefined): null | string {
  if (!dt) return null
  if (typeof dt === 'string') return dt
  if ('Utc' in dt) return dt.Utc
  if ('Floating' in dt) return dt.Floating
  if ('Zoned' in dt) return dt.Zoned.local
  if ('Date' in dt) return dt.Date
  return null
}

export function toLocalDate(dt: CalDateTime | null | undefined): Date | null {
  const iso = pickIso(dt)
  if (!iso) return null
  // `Zoned` and `Floating` carry a wall-clock with no offset. Reading
  // one as UTC — which this did until 2026-08-20 — put a 16:00 meeting
  // in Santa Clara at 01:00 the next morning in Tokyo. The instant now
  // arrives resolved from the server (`dtstart_utc`), computed against
  // the invitation's own VTIMEZONE; callers pass it here as a `Utc`.
  // What is left in this branch is a floating time, which means "local
  // to whoever is reading" — so reading it as local is correct.
  const parseable = isUtc(dt) ? iso : iso.replace(/Z$/, '')
  const d = new Date(parseable)
  return isNaN(d.getTime()) ? null : d
}

/// The zone the organiser wrote the time in, when the wire carries one.
export function zoneNameOf(dt: CalDateTime | null | undefined): null | string {
  if (!dt || typeof dt === 'string') return null
  return 'Zoned' in dt ? dt.Zoned.tz_name : null
}

function allDayRange(
  start: CalDateTime | null | undefined,
  end: CalDateTime | null | undefined,
  options: Intl.DateTimeFormatOptions
): string {
  const first = toLocalDate(start)
  if (!first) return pickIso(start) ?? ''
  const format = new Intl.DateTimeFormat(currentLocale(), { ...options, timeZone: 'UTC' })
  const label = format.format(first)
  const last = isDateOnly(end) ? toLocalDate(end) : null
  if (!last) return label
  last.setUTCDate(last.getUTCDate() - 1)
  return last > first ? `${label} → ${format.format(last)}` : label
}

/// Two zone names that mean the same place. Exact match, plus the
/// Windows spellings Exchange sends, which are the ones that turn up on
/// every Teams invitation.
function sameZone(reader: string, event: string): boolean {
  if (reader === event) return true
  const windowsToIana: Record<string, string> = {
    'Central Standard Time': 'America/Chicago',
    'China Standard Time': 'Asia/Shanghai',
    'Eastern Standard Time': 'America/New_York',
    'GMT Standard Time': 'Europe/London',
    'Pacific Standard Time': 'America/Los_Angeles',
    'Tokyo Standard Time': 'Asia/Tokyo',
    'W. Europe Standard Time': 'Europe/Berlin',
  }
  return windowsToIana[event] === reader
}
