import './notifications.css'

import { ToastProvider } from '@goliapkg/gds'

export function Notifications() {
  return <ToastProvider className="mailrs-notifications" position="top-right" />
}
