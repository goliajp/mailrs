import { expect, test } from '@playwright/test'

test('the component gallery is absent from the public web client', async ({ page }) => {
  await page.goto('/playground')
  await expect(page.locator('#login-email')).toBeVisible()
  await expect(page).toHaveURL(/\/login(?:\?|$)/)
})

test('a recovery request can be retried after a lost connection', async ({ page }) => {
  await page.goto('/login')
  await page.getByRole('button', { name: 'Forgot password?' }).click()
  await page.locator('#forgot-email').fill('reader@example.test')
  await page.locator('#forgot-recovery').fill('recovery@example.test')
  const endpoint = '**/api/auth/forgot-password'
  await page.route(endpoint, (route) => route.abort('internetdisconnected'))
  const submit = page.locator('button[type="submit"]')
  await submit.click()
  await expect(page.getByRole('alert')).toHaveText('Could not request a reset link. Try again.')
  await page.unroute(endpoint)
  await page.route(endpoint, (route) => route.fulfill({ status: 204 }))
  await submit.click()
  await expect(page.getByRole('status')).toContainText('If the account and recovery email match')
  await expect(page.getByRole('alert')).toHaveCount(0)
})
