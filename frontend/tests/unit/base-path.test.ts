import { afterEach, describe, expect, it, vi } from 'vitest';

// `$lib/base-path` reads `import.meta.env.PUBLIC_NETWORK` at module load, so each case
// stubs the env and re-imports the module fresh — the same pattern as network.test.ts.
// The client/playground modules capture the base at import time too, so they are
// re-imported per case as well.
async function loadBasePath(): Promise<{
	BASE_PATH: string;
	appPath: (path: string) => string;
	apiUrl: (path: string) => string;
}> {
	vi.resetModules();
	return import('../../src/lib/base-path.ts');
}

describe('base-path', () => {
	afterEach(() => {
		vi.unstubAllEnvs();
		vi.resetModules();
	});

	it('is empty on mainnet, so every prefixed URL is unchanged', async () => {
		const { BASE_PATH, appPath, apiUrl } = await loadBasePath();
		expect(BASE_PATH).toBe('');
		expect(appPath('/blocks/42')).toBe('/blocks/42');
		expect(appPath('/')).toBe('/');
		expect(apiUrl('/status')).toBe('/v1/status');
	});

	it('prefixes routes and API paths with /testnet when PUBLIC_NETWORK=testnet', async () => {
		vi.stubEnv('PUBLIC_NETWORK', 'testnet');
		const { BASE_PATH, appPath, apiUrl } = await loadBasePath();
		expect(BASE_PATH).toBe('/testnet');
		expect(appPath('/blocks/42')).toBe('/testnet/blocks/42');
		expect(appPath('/')).toBe('/testnet/');
		expect(apiUrl('/status')).toBe('/testnet/v1/status');
		expect(apiUrl('/addresses/abc/rent')).toBe('/testnet/v1/addresses/abc/rent');
	});

	it('stays mainnet for any PUBLIC_NETWORK value other than testnet', async () => {
		vi.stubEnv('PUBLIC_NETWORK', 'stagenet');
		const { BASE_PATH, apiUrl } = await loadBasePath();
		expect(BASE_PATH).toBe('');
		expect(apiUrl('/status')).toBe('/v1/status');
	});

	it('the API client fetches /testnet/v1/... on a testnet build', async () => {
		vi.stubEnv('PUBLIC_NETWORK', 'testnet');
		vi.resetModules();
		const { apiGet } = await import('../../src/lib/api/client.ts');
		const fetchFn = vi.fn().mockResolvedValue(
			new Response(JSON.stringify({ best: 42 }), {
				status: 200,
				statusText: 'OK',
				headers: { 'content-type': 'application/json' }
			})
		);
		await apiGet('/status', undefined, fetchFn);
		const calledUrl = fetchFn.mock.calls[0][0] as string;
		expect(calledUrl).toBe('/testnet/v1/status');
	});

	it('the playground builds and validates base-prefixed request paths on testnet', async () => {
		vi.stubEnv('PUBLIC_NETWORK', 'testnet');
		vi.resetModules();
		const { buildRequest, curlCommand } = await import('../../src/lib/developer/playground.ts');
		expect(buildRequest('mempool', {})).toBe('/testnet/v1/mempool');
		expect(curlCommand('https://explorer.example', '/testnet/v1/status')).toContain(
			'https://explorer.example/testnet/v1/status'
		);
		// A plain /v1 path is no longer accepted on a testnet build: it would point at
		// the mainnet API on the same origin.
		expect(() => curlCommand('https://explorer.example', '/v1/status')).toThrow();
	});
});
