import { expect, test } from '@playwright/test';

// The e2e run builds without `PUBLIC_NETWORK`, i.e. the mainnet frontend. The Testnet badge
// is a build-time switch (`PUBLIC_NETWORK=testnet npm run build`), so on this build it must
// never appear — this guards against the badge leaking into the mainnet bundle. The positive
// (badge present) case is a separate build and is covered by the unit test in
// tests/unit/network.test.ts plus the deployment checklist.
test('mainnet build shows no Testnet badge', async ({ page }) => {
	await page.goto('/');
	// The main brand link (the mobile one is `.brand.small`), to confirm the layout rendered.
	await expect(page.getByRole('link', { name: 'Kadia Ergo Explorer' })).toBeVisible();
	await expect(page.locator('.network-badge')).toHaveCount(0);
});
