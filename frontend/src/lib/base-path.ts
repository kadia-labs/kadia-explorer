// The path prefix this build is served under.
//
// The testnet explorer shares explorer.kadia.io with mainnet: it is served from the
// subpath /testnet/ (no separate hostname), with its API at /testnet/v1. The testnet
// build sets SvelteKit's `kit.paths.base` to '/testnet' — derived from the same
// PUBLIC_NETWORK env var that drives $lib/network (see vite.config.ts), so one build
// flag selects both. Mainnet (variable unset) keeps the empty base, byte-for-byte
// what it was before this feature existed.
//
// SvelteKit's client router strips the base from the pathname itself, but the browser
// resolves root-relative URLs (`<a href="/...">`, `goto('/...')`, `fetch('/v1/...')`)
// against the domain root — they are NOT auto-prefixed. Every such URL in app code must
// go through appPath()/apiUrl() below, or it would point at the mainnet app.
//
// The derivation is duplicated in vite.config.ts on purpose: kit's config runs at build
// time in Node (no import.meta.env), and keeping both sides to the same one-line rule
// (`PUBLIC_NETWORK === 'testnet'` → '/testnet') is cheaper than a shared module that
// Node and the browser bundle would each have to resolve differently.

/** The base path this build is served under: '' on mainnet, '/testnet' on testnet. */
// The `?.` matters: this module is also imported by tools that run under plain Node (the
// e2e mock), where `import.meta.env` does not exist — only Vite injects it. Undefined
// means mainnet, which is also the safe default.
export const BASE_PATH: string = import.meta.env?.PUBLIC_NETWORK === 'testnet' ? '/testnet' : '';

/**
 * Prefix an app route for use in `<a href>`, `goto()` or `redirect()`.
 * `appPath('/blocks/42')` → '/blocks/42' on mainnet, '/testnet/blocks/42' on testnet.
 * The route must start with '/' and must not be '' (use appPath('/') for the home page).
 */
export function appPath(path: string): string {
	return `${BASE_PATH}${path}`;
}

/**
 * Prefix an API path with the base and the '/v1' mount point every xp-api route lives
 * under. `apiUrl('/status')` → '/v1/status' on mainnet, '/testnet/v1/status' on testnet.
 */
export function apiUrl(path: string): string {
	return `${BASE_PATH}/v1${path}`;
}
