import { expect, test } from '@playwright/test';

// The testnet build is served from the subpath /testnet/ (explorer.kadia.io/testnet,
// chosen over a new hostname). The browser resolves root-relative URLs against the
// domain root by itself, so links, client-side navigation and API fetches must carry
// the base path — $lib/base-path's appPath()/apiUrl() do that at build time. These
// tests drive the built app under /testnet/ and assert exactly that. The companion
// network-badge.spec.ts guards the opposite: the mainnet build shows no badge.
// Run with: npm run test:e2e:testnet (separate build/preview; see playwright.testnet.config.ts).

test('testnet build shows the Testnet badge under /testnet/', async ({ page }) => {
	await page.goto('/testnet/');
	await expect(page.getByRole('link', { name: 'Kadia Ergo Explorer' })).toBeVisible();
	await expect(page.locator('.network-badge')).toHaveText('Testnet');
});

test('every same-origin link on the home page carries the /testnet prefix', async ({ page }) => {
	await page.goto('/testnet/');
	// The anchors only exist once SvelteKit has hydrated the shell; wait for one so the
	// evaluation below cannot race the render.
	await expect(page.locator('a[href]').first()).toBeVisible();
	// The switcher is the one same-origin link that must leave this build's base
	// (it points at the mainnet explorer on the domain root), so it is excluded
	// here; its href is asserted in the switcher test below.
	const hrefs = await page.$$eval('a[href]:not(a.net-switch)', (anchors) =>
		anchors.map((a) => a.getAttribute('href')).filter((h): h is string => !!h && h.startsWith('/'))
	);
	// The home page is full of links; an empty set would make the loop below vacuous.
	expect(hrefs.length).toBeGreaterThan(0);
	for (const href of hrefs) {
		expect(href.startsWith('/testnet')).toBe(true);
	}
});

test('client-side navigation stays under /testnet', async ({ page }) => {
	await page.goto('/testnet/');
	await page.locator('a[href="/testnet/blocks"]').first().click();
	await expect(page).toHaveURL(/\/testnet\/blocks$/);
	// The block list rendered: at least one link into a block detail page.
	await expect(page.locator('a[href^="/testnet/blocks/"]').first()).toBeVisible();
});

test('API calls go to /testnet/v1 and their data renders', async ({ page }) => {
	const apiPaths: string[] = [];
	page.on('request', (request) => {
		if (request.url().includes('/v1/')) apiPaths.push(new URL(request.url()).pathname);
	});
	await page.goto('/testnet/status');
	// The status page reads /testnet/v1/status; the mock's indexed height must appear.
	await expect(page.locator('text=1866002').first()).toBeVisible();
	expect(apiPaths).toContain('/testnet/v1/status');
	// Nothing may hit the un-prefixed path: on the shared origin that is the mainnet API.
	expect(apiPaths).not.toContain('/v1/status');
});

test('testnet build offers the switch back to mainnet', async ({ page }) => {
	await page.goto('/testnet/');
	// The switcher leaves this build's base for the domain root — an href that went
	// through appPath() would point back inside /testnet and never reach mainnet.
	const switches = page.locator('a.net-switch');
	await expect(switches.first()).toBeVisible();
	const hrefs = await switches.evaluateAll((els) => els.map((el) => el.getAttribute('href')));
	expect(hrefs.length).toBeGreaterThan(0);
	for (const href of hrefs) {
		expect(href).toBe('/');
	}
	await expect(switches.first()).toHaveText('Ergo mainnet');
});
