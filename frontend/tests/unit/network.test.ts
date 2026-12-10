import { afterEach, describe, expect, it, vi } from 'vitest';

// `$lib/network` reads `import.meta.env.PUBLIC_NETWORK` at module load, so each case
// stubs the env and re-imports the module fresh.
async function loadNetwork(): Promise<{
	NETWORK: string;
	IS_TESTNET: boolean;
	NETWORK_WORD: string;
	NETWORK_LABEL: string;
	OTHER_NETWORK_LABEL: string;
	OTHER_NETWORK_HREF: string;
}> {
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

	it('names its own chain and links to the other on mainnet', async () => {
		const { NETWORK_WORD, NETWORK_LABEL, OTHER_NETWORK_LABEL, OTHER_NETWORK_HREF } =
			await loadNetwork();
		expect(NETWORK_WORD).toBe('mainnet');
		expect(NETWORK_LABEL).toBe('Ergo mainnet');
		expect(OTHER_NETWORK_LABEL).toBe('Ergo testnet');
		// The switcher leaves this build's base for the testnet subpath on the same origin.
		expect(OTHER_NETWORK_HREF).toBe('/testnet/');
	});

	it('names its own chain and links to the other on testnet', async () => {
		vi.stubEnv('PUBLIC_NETWORK', 'testnet');
		const { NETWORK_WORD, NETWORK_LABEL, OTHER_NETWORK_LABEL, OTHER_NETWORK_HREF } =
			await loadNetwork();
		expect(NETWORK_WORD).toBe('testnet');
		expect(NETWORK_LABEL).toBe('Ergo testnet');
		expect(OTHER_NETWORK_LABEL).toBe('Ergo mainnet');
		// The switcher leaves the /testnet base for the domain root, not for another
		// app route under this base.
		expect(OTHER_NETWORK_HREF).toBe('/');
	});
});
