import assert from 'node:assert/strict'
import { once } from 'node:events'
import { readFileSync } from 'node:fs'
import { createConnection } from 'node:net'
import { createInterface } from 'node:readline'
import { chromium } from 'playwright'

const { host, port, pin, smtp, address, password, adminSession } = JSON.parse(readFileSync(0, 'utf8'))
const browser = await chromium.launch({
  args: [
    `--host-resolver-rules=MAP ${host} 127.0.0.1:${port}`,
    `--ignore-certificate-errors-spki-list=${pin}`,
    '--no-proxy-server',
  ],
})
let socket
try {
  const page = await browser.newPage({ viewport: { width: 390, height: 844 }, hasTouch: true, locale: 'en-US' })
  page.setDefaultTimeout(15000)
  const frames = []
  page.on('websocket', ws => {
    if (new URL(ws.url()).pathname === '/api/events/smtp') {
      ws.on('framereceived', ({ payload }) => frames.push(JSON.parse(payload)))
    }
  })
  await page.goto(`https://${host}/login`)
  await page.locator('#login-email').fill(address)
  await page.locator('#login-password').fill(password)
  await page.locator('button[type="submit"]').click()
  await page.waitForURL(url => url.pathname !== '/login')
  if (adminSession) await page.context().addCookies([adminSession])
  await page.goto(`https://${host}/protocol`)
  await page.locator('main').getByText('connected', { exact: true }).waitFor()

  socket = createConnection({ host: '127.0.0.1', port: smtp })
  socket.setTimeout(15000, () => socket.destroy(new Error('SMTP timed out')))
  const replies = createInterface({ input: socket, crlfDelay: Infinity })[Symbol.asyncIterator]()
  await once(socket, 'connect')
  assert.match((await replies.next()).value, /^220 /)
  const commands = Array.from({ length: 16 }, (_, n) => `EHLO monitor-${n}.example.test`)
  for (const command of commands) {
    socket.write(command + '\r\n')
    for (;;) {
      const { value } = await replies.next()
      assert.match(value, /^250[- ]/)
      if (value.startsWith('250 ')) break
    }
  }

  const sessions = page.getByRole('region', { name: 'Active SMTP sessions' })
  await sessions.getByRole('button').first().tap()
  const conversation = page.getByRole('region', { name: 'Session conversation' })
  await conversation.getByText(commands.at(-1), { exact: true }).waitFor()
  socket.end('QUIT\r\n')
  await page.getByRole('button', { name: 'Sessions', exact: true }).tap()
  await sessions.getByText('no active connections', { exact: true }).waitFor()

  const first = frames.find(frame => frame.command === commands[0])
  assert.ok(first, 'missing first EHLO in the monitor')
  const session = frames.filter(frame => frame.id === first.id)
  assert.equal(session[0].type, 'ConnectionOpened')
  assert.equal(session.at(-1).type, 'ConnectionClosed')
  const start = session.indexOf(first)
  for (const [n, command] of commands.entries()) {
    assert.equal(session[start + 2 * n].command, command)
    assert.equal(session[start + 2 * n + 1].type, 'ResponseSent')
    assert.match(session[start + 2 * n + 1].response, /^250[- ]/)
  }
  console.log('Mobile SMTP monitor displayed the live session and received all 16 command/reply pairs in order.')
} finally {
  socket?.destroy()
  await browser.close()
}
