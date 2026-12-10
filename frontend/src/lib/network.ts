// Which Ergo chain this build indexes. The deploy sets it at build time:
// `PUBLIC_NETWORK=testnet npm run build` for the testnet explorer; unset (or any other
// value) means mainnet, so the live mainnet build is untouched by this feature.
//
// The API itself never takes a network parameter — each deployment serves one chain —
// so this only drives labels and the visible badge, never API behaviour.

// The `?.` matters: like $lib/base-path, this module is imported by tools that run
// under plain Node (the e2e mock chain), where `import.meta.env` does not exist.
export const NETWORK: 'mainnet' | 'testnet' =
	import.meta.env?.PUBLIC_NETWORK === 'testnet' ? 'testnet' : 'mainnet';

export const IS_TESTNET = NETWORK === 'testnet';

/** The chain as a word, for sentences: "Recognized mainnet genesis", "a complete
 *  testnet index". Never hardcode one chain's word in user-facing copy again. */
export const NETWORK_WORD: 'mainnet' | 'testnet' = NETWORK;

/** The chain's name as the UI states it: the rail pill, the footer pill, the home
 *  heading. Both explorer builds render their own name here, so neither ever shows
 *  the other's. */
export const NETWORK_LABEL: string = IS_TESTNET ? 'Ergo testnet' : 'Ergo mainnet';

/** The other chain's name, shown as the link that switches to it. */
export const OTHER_NETWORK_LABEL: string = IS_TESTNET ? 'Ergo mainnet' : 'Ergo testnet';

/** Root-relative href of the other explorer. Both live on explorer.kadia.io: mainnet
 *  at the domain root, testnet under /testnet/. Deliberately NOT through appPath():
 *  the switcher must leave this build's base, not join it. */
export const OTHER_NETWORK_HREF: string = IS_TESTNET ? '/' : '/testnet/';
