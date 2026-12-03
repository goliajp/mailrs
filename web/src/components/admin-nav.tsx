import type { Key } from '@/i18n'

import {
  Activity,
  ArrowLeftRight,
  Bot,
  Eye,
  Filter,
  Flag,
  FlaskConical,
  Globe,
  KeyRound,
  LayoutGrid,
  ListOrdered,
  LockKeyhole,
  Mail,
  MailMinus,
  ScrollText,
  Settings,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Users,
} from 'lucide-react'
export type NavItem = { icon: React.ReactNode; label: Key; to: string }

// grouped by what an operator comes to do: watch mail move, manage who
// and what the server hosts, look back at what happened, change settings
export const navGroups: { items: NavItem[]; label: Key }[] = [
  {
    items: [
      {
        icon: <LayoutGrid className="h-4 w-4" />,
        label: 'admin.nav.overview',
        to: '/admin/overview',
      },
      {
        icon: <MailMinus className="h-4 w-4" />,
        label: 'admin.audit.group.suppressions',
        to: '/admin/suppressions',
      },
      { icon: <ListOrdered className="h-4 w-4" />, label: 'admin.nav.queues', to: '/admin/queues' },
      {
        icon: <ShieldAlert className="h-4 w-4" />,
        label: 'admin.nav.monitor',
        to: '/admin/monitor',
      },
      { icon: <Activity className="h-4 w-4" />, label: 'monitor.title', to: '/protocol' },
      { icon: <ShieldCheck className="h-4 w-4" />, label: 'admin.nav.dmarc', to: '/admin/dmarc' },
      {
        icon: <Filter className="h-4 w-4" />,
        label: 'admin.nav.senderLists',
        to: '/admin/greylist',
      },
      { icon: <FlaskConical className="h-4 w-4" />, label: 'admin.nav.mock', to: '/admin/mock' },
    ],
    label: 'admin.nav.groupFlow',
  },
  {
    items: [
      {
        icon: <ShieldCheck className="h-4 w-4" />,
        label: 'adminDirectory.title',
        to: '/admin/administrators',
      },
      { icon: <Globe className="h-4 w-4" />, label: 'admin.nav.domains', to: '/admin/domains' },
      { icon: <Users className="h-4 w-4" />, label: 'admin.nav.accounts', to: '/admin/accounts' },
      {
        icon: <LockKeyhole className="h-4 w-4" />,
        label: 'admin.nav.clearPasswords',
        to: '/admin/password-clear',
      },
      {
        icon: <ArrowLeftRight className="h-4 w-4" />,
        label: 'admin.nav.aliases',
        to: '/admin/aliases',
      },
      {
        icon: <Mail className="h-4 w-4" />,
        label: 'admin.nav.emailGroups',
        to: '/admin/email-groups',
      },
      {
        icon: <Shield className="h-4 w-4" />,
        label: 'admin.nav.permissionGroups',
        to: '/admin/groups',
      },
    ],
    label: 'admin.nav.groupDirectory',
  },
  {
    items: [
      { icon: <Eye className="h-4 w-4" />, label: 'admin.nav.mailAudit', to: '/admin/mail-audit' },
      {
        icon: <ScrollText className="h-4 w-4" />,
        label: 'admin.nav.auditLog',
        to: '/admin/audit-log',
      },
      { icon: <KeyRound className="h-4 w-4" />, label: 'admin.nav.signIns', to: '/admin/sign-ins' },
      {
        icon: <ShieldAlert className="h-4 w-4" />,
        label: 'admin.nav.screening',
        to: '/admin/screening',
      },
      { icon: <Flag className="h-4 w-4" />, label: 'admin.nav.reports', to: '/admin/reports' },
      {
        icon: <ShieldAlert className="h-4 w-4" />,
        label: 'admin.nav.recallBatches',
        to: '/admin/recall-batches',
      },
      {
        icon: <KeyRound className="h-4 w-4" />,
        label: 'admin.nav.protocolSignIns',
        to: '/admin/protocol-sign-ins',
      },
    ],
    label: 'admin.nav.groupOversight',
  },
  {
    items: [
      {
        icon: <KeyRound className="h-4 w-4" />,
        label: 'admin.passkeys.title',
        to: '/admin/passkeys',
      },
      { icon: <Bot className="h-4 w-4" />, label: 'admin.services.title', to: '/admin/services' },
      {
        icon: <Settings className="h-4 w-4" />,
        label: 'admin.nav.systemConfig',
        to: '/admin/system-config',
      },
    ],
    label: 'admin.nav.groupSettings',
  },
]

/** Every admin page the sidebar offers, for the test that each one has a permission. */
export const ADMIN_PAGES = navGroups.flatMap((g) => g.items.map((i) => i.to))
