import type { Stage } from './flow-model'
import type { AdminFlow } from '@/wire/schemas/admin-flow'

import { AdminSection } from '@/components/admin-page'
import { TextLink } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { cn } from '@/lib/cn'

import { lanesOf } from './flow-model'
import { count } from './format'

export function FlowStrip({ flow }: { flow: AdminFlow }) {
  const t = useT()
  return (
    <div
      aria-label={t('admin.flow.label')}
      className="grid items-start gap-4 @3xl:grid-cols-2"
      role="group"
    >
      {lanesOf(flow, t).map((lane) => (
        <AdminSection description={lane.note} key={lane.name} title={lane.name}>
          <ol
            aria-label={t('admin.flow.steps', { lane: lane.name })}
            className="divide-border divide-y"
          >
            {lane.stages.map((stage) => (
              <StageRow key={stage.name} stage={stage} />
            ))}
          </ol>
        </AdminSection>
      ))}
    </div>
  )
}

function StageRow({ stage }: { stage: Stage }) {
  return (
    <li className="grid grid-cols-[minmax(0,1fr)_auto] items-baseline gap-x-4 gap-y-1 px-4 py-3">
      <div className="min-w-0">
        {stage.to ? (
          <TextLink to={stage.to}>{stage.name}</TextLink>
        ) : (
          <span className="text-fg text-sm font-medium">{stage.name}</span>
        )}
        <span className="text-fg-secondary ml-2 text-xs">{stage.caption}</span>
      </div>
      <strong
        className={cn(
          'text-fg text-xl font-semibold tabular-nums',
          stage.tone === 'danger' && 'text-danger',
          stage.tone === 'warning' && 'text-warning'
        )}
      >
        {count(stage.value)}
      </strong>
      <ul className="text-fg-muted col-span-2 flex flex-wrap gap-x-4 text-xs">
        {stage.details.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ul>
    </li>
  )
}
