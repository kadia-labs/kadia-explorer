// Which Ergo chain this build indexes. The deploy sets it at build time:
// `PUBLIC_NETWORK=testnet npm run build` for the testnet explorer; unset (or any other
// value) means mainnet, so the live mainnet build is untouched by this feature.
//
// The API itself never takes a network parameter — each deployment serves one chain —
// so this only drives labels and the visible badge, never API behaviour.

export const NETWORK: 'mainnet' | 'testnet' =
	import.meta.env.PUBLIC_NETWORK === 'testnet' ? 'testnet' : 'mainnet';

export const IS_TESTNET = NETWORK === 'testnet';
