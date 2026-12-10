import { defineConfig, devices } from '@playwright/test';

// The testnet build (PUBLIC_NETWORK=testnet) is served from the subpath /testnet/ —
// explorer.kadia.io/testnet, no separate hostname — so it needs its own build and
// preview server. This is a separate config (and a separate gate in scripts/check.sh,
// and its own CI step) because two `npm run build`s inside one Playwright run would
// race on frontend/build and .svelte-kit/. Run it with: npm run test:e2e:testnet
/** Port the mock API listens on; `vite preview` proxies `/testnet/v1` here (base stripped). */
const MOCK_PORT = 18097;
/** Port `vite preview` serves the testnet build on, under the /testnet base path. */
const APP_PORT = 4176;

export default defineConfig({
	testDir: 'tests/e2e',
	testMatch: 'testnet/**/*.spec.ts',
	fullyParallel: true,
	forbidOnly: !!process.env.CI,
	retries: process.env.CI ? 1 : 0,
	workers: process.env.CI ? 1 : undefined,
	reporter: process.env.CI ? [['github'], ['list']] : 'list',
	use: {
		// No /testnet in the baseURL: Playwright resolves `page.goto('/')` against the
		// origin root, and the tests navigate to the explicit /testnet/... paths — that
		// is exactly what the browser must do with the base path baked into the build.
		baseURL: `http://127.0.0.1:${APP_PORT}`,
		trace: 'on-first-retry'
	},
	projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
	webServer: [
		{
			command: `node tests/e2e/mock/server.ts`,
			env: { MOCK_PORT: String(MOCK_PORT) },
			url: `http://127.0.0.1:${MOCK_PORT}/v1/status`,
			reuseExistingServer: false,
			stdout: 'ignore',
			stderr: 'pipe'
		},
		{
			// PUBLIC_NETWORK must be set for BOTH the build and the preview: the build
			// bakes kit.paths.base '/testnet' into the HTML and asset URLs, and preview
			// serves files under that same base. Missing it on either side makes every
			// asset 404 (the HTML would ask for /testnet/... while the server answers
			// only at the root, or vice versa).
			command: `PUBLIC_NETWORK=testnet npm run build && PUBLIC_NETWORK=testnet npm run preview -- --host 127.0.0.1 --port ${APP_PORT} --strictPort`,
			env: { VITE_API_PROXY: `http://127.0.0.1:${MOCK_PORT}` },
			url: `http://127.0.0.1:${APP_PORT}/testnet/`,
			reuseExistingServer: false,
			timeout: 180_000,
			stdout: 'ignore',
			stderr: 'pipe'
		}
	]
});
