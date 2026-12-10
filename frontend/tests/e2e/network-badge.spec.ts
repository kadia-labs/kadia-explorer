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

test('mainnet build offers the switch to the testnet explorer', async ({ page }) => {
	await page.goto('/');
	// Both explorers live on one hostname, so the switch is a plain link to the other
	// base: on mainnet that is /testnet/. It must be present on every build that is
	// not the testnet one, or there is no way back from /testnet.
	const switches = page.locator('a.net-switch');
	await expect(switches.first()).toBeVisible();
	const hrefs = await switches.evaluateAll((els) => els.map((el) => el.getAttribute('href')));
	expect(hrefs.length).toBeGreaterThan(0);
	for (const href of hrefs) {
		expect(href).toBe('/testnet/');
	}
	await expect(switches.first()).toHaveText('Ergo testnet');
});
