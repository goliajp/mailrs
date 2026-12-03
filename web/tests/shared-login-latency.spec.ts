import { loadavg } from 'node:os'

import { expect, test } from '@playwright/test'

test('measure password authentication across web, core and the shared store', async ({ request }) => {
  const base = new URL(process.env.LATENCY_BASE!)
  expect(['localhost', '127.0.0.1']).toContain(base.hostname)
  const data = { address: process.env.LATENCY_USER, password: process.env.LATENCY_PASS }
  const samples: number[] = []
  let load1Peak = loadavg()[0]
  for (let i = 0; i < 21; i++) {
    const start = performance.now()
    const res = await request.post('/api/auth/login', { data })
    const ms = performance.now() - start
    expect(res.status()).toBe(200)
    expect(typeof (await res.json()).token).toBe('string')
    await res.dispose()
    load1Peak = Math.max(load1Peak, loadavg()[0])
    if (i > 0) samples.push(ms)
  }
  samples.sort((a, b) => a - b)
  console.log(JSON.stringify({
    load1Peak,
    operation: 'mailbox-password-login',
    samples: samples.length,
    p50_ms: samples[9],
    p95_ms: samples[18],
  }))
})
