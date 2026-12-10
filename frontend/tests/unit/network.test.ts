import { afterEach, describe, expect, it, vi } from 'vitest';

// `$lib/network` reads `import.meta.env.PUBLIC_NETWORK` at module load, so each case
// stubs the env and re-imports the module fresh.
async function loadNetwork(): Promise<{ NETWORK: string; IS_TESTNET: boolean }> {
	vi.resetModules();
	return import('../../src/lib/network.ts');
}

describe('network', () => {
	afterEach(() => {
		vi.unstubAllEnvs();
		vi.resetModules();
	});

	it('defaults to mainnet when PUBLIC_NETWORK is unset', async () => {
		const { NETWORK, IS_TESTNET } = await loadNetwork();
		expect(NETWORK).toBe('mainnet');
		expect(IS_TESTNET).toBe(false);
	});

	it('is mainnet for any value other than testnet', async () => {
		vi.stubEnv('PUBLIC_NETWORK', 'stagenet');
		const { NETWORK, IS_TESTNET } = await loadNetwork();
		expect(NETWORK).toBe('mainnet');
		expect(IS_TESTNET).toBe(false);
	});

	it('is testnet when PUBLIC_NETWORK=testnet', async () => {
		vi.stubEnv('PUBLIC_NETWORK', 'testnet');
		const { NETWORK, IS_TESTNET } = await loadNetwork();
		expect(NETWORK).toBe('testnet');
		expect(IS_TESTNET).toBe(true);
	});
});
