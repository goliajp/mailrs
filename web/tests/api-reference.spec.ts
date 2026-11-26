import { expect, test } from '@playwright/test'

test('API explorer sends a request to the installation serving the reference', async ({
  page,
  baseURL,
}) => {
  const origin = new URL(baseURL!).origin
  const external: string[] = []
  await page.route('**/*', async (route) => {
    const url = new URL(route.request().url())
    if (url.origin !== origin) {
      external.push(url.href)
      return route.abort()
    }
    if (url.pathname === '/api/health') {
      return route.fulfill({ json: { status: 'reference-test-healthy' } })
    }
    return route.continue()
  })

  await page.goto('/docs.html#tag/status/GET/api/health')
  const operation = page.locator('.operation-layout').filter({
    has: page.getByRole('heading', { name: 'Get detailed health check', exact: true }),
  })
  await operation.getByRole('button', { name: 'Test Request' }).click()
  await page.getByRole('button', { name: /send get request/i }).click()
  await expect(page.getByText(/reference-test-healthy/).first()).toBeVisible()
  expect(external).toEqual([])
})
