import { expect, test } from '@playwright/test';

// The panel is exercised against a transaction the mock API actually serves,
// so the mock's script-shape route and the panel's fetch are both live in this
// test: the id is taken from the mock's own transaction list rather than
// intercepted, because intercepting would test the panel but not the route.
test('the transaction page shows a script reading with its guesses labelled', async ({ page }) => {
	const list = await page.request.get('/v1/txs?limit=1');
	expect(list.ok()).toBeTruthy();
	const body = (await list.json()) as { items: { id: string }[] };
	const id = body.items[0]?.id;
	expect(id).toBeTruthy();

	await page.goto(`/tx/${id}`);
	const panel = page.locator('section[aria-label^="Script shape"]');
	await expect(panel).toBeVisible();
	// The standing disclaimer: the reading is structural, never executed, and
	// named patterns are guesses. It must be present whenever a reading is.
	await expect(panel).toContainText('never executed');
	await expect(panel.locator('.tier', { hasText: 'inferred' }).first()).toBeVisible();
	// Decoded constants sit behind their own disclosure, labelled as coming from
	// bytes rather than as guesses.
	await expect(panel).toContainText('decoded from bytes');
	// The opcode census renders with the node's own names.
	await expect(panel).toContainText('Height');
	// Both token rows render inside the first tree: the mock serves two
	// inferences sharing one detail string, the exact collision that once
	// threw the panel away. Scoped to one tree's article because the mock
	// repeats its fixed reading on every distinct tree of the transaction.
	await expect(
		panel
			.locator('article')
			.first()
			.locator('.detail')
			.filter({ hasText: 'references token 0x00000000' })
	).toHaveCount(2);
	// The receipt turns the value-carrying reading into a plain sentence:
	// concrete values, labelled as structure, never executed.
	await expect(
		page.getByText('Read from its structure, it allows spending with 2 of these 3 signatures')
	).toBeVisible();
});
