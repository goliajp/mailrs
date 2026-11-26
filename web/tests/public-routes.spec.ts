import { expect, test } from '@playwright/test'

test('the component gallery is absent from the public web client', async ({ page }) => {
  await page.goto('/playground')
  await expect(page.locator('#login-email')).toBeVisible()
  await expect(page).toHaveURL(/\/login(?:\?|$)/)
})
