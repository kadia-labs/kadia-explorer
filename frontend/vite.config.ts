import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vitest/config';

// Note: as of @sveltejs/kit >=2.62, passing config directly to the
// `sveltekit()` Vite plugin causes svelte.config.js to be ignored entirely,
// so kit options (adapter, prerender) live here instead of a separate file.
/** Where `/v1` requests are forwarded; the e2e run points this at the mock API. */
const API_PROXY = process.env.VITE_API_PROXY ?? 'http://127.0.0.1:18090';

// The testnet explorer is served from the subpath /testnet/ on explorer.kadia.io (no
// separate hostname), so its build sets kit.paths.base — the client router then strips
// the base from the pathname and resolves routes under it. Derived from the same
// PUBLIC_NETWORK env var as $lib/base-path.ts and the Testnet badge; unset means mainnet
// and the base stays '', so the mainnet build is unchanged. The browser does NOT prepend
// the base to root-relative links or fetches itself — app code uses appPath()/apiUrl()
// from $lib/base-path for those. See SvelteKit's note on `paths.base`.
const NETWORK = process.env.PUBLIC_NETWORK === 'testnet' ? 'testnet' : 'mainnet';
const BASE_PATH = NETWORK === 'testnet' ? '/testnet' : undefined;

/** Strip the /testnet prefix so the API sees the plain /v1 path it expects. */
function stripBase(path: string): string {
	return path.replace(/^\/testnet(?=\/|$)/, '');
}

export default defineConfig({
	// Vite-level base: `vite preview` (and the dev server) serve the app under this
	// prefix, matching kit.paths.base below — without it, preview serves files at the
	// root while the built HTML references /testnet/..., and every asset 404s. Vite's
	// base only affects where the server exposes the build and the URLs of bundled
	// assets; this app bundles no imported assets (fonts are public files), so the
	// mainnet value (undefined → '/') leaves it exactly as before.
	base: BASE_PATH,
	// Vite only exposes variables whose prefix is listed here on `import.meta.env`. The
	// default is `['VITE_']`, so `PUBLIC_NETWORK` (set at build time for the testnet
	// frontend: `PUBLIC_NETWORK=testnet npm run build`) would be `undefined` and the
	// Testnet badge would never render. Adding `PUBLIC_` makes it visible; with no
	// `PUBLIC_*` variable set (the mainnet build) nothing extra is defined, so that
	// bundle is unchanged. See SvelteKit's note that `envPrefix` "must be set separately".
	envPrefix: ['VITE_', 'PUBLIC_'],
	plugins: [
		sveltekit({
			compilerOptions: {
				// Force runes mode for the project, except for libraries. Can be removed in svelte 6.
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},

			adapter: adapter({ fallback: 'index.html', strict: false }),
			paths: { base: BASE_PATH },
			prerender: { entries: [] }
		})
	],
	server: {
		proxy: {
			'/v1': API_PROXY,
			// The testnet build calls `/testnet/v1/...`; strip the base so the API
			// sees the plain `/v1/...` path. Never matches on a mainnet build.
			'/testnet/v1': { target: API_PROXY, rewrite: stripBase }
		}
	},
	// `vite preview` does not inherit `server.proxy`, and the Playwright e2e run drives the
	// built app through it — so the same `/v1` proxy is declared for preview too.
	preview: {
		proxy: {
			'/v1': API_PROXY,
			'/testnet/v1': { target: API_PROXY, rewrite: stripBase }
		}
	},
	test: {
		include: ['tests/unit/**/*.test.ts'],
		environment: 'node'
	}
});
