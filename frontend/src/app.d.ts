// See https://svelte.dev/docs/kit/types#app.d.ts
// for information about these interfaces
declare global {
	namespace App {
		// interface Error {}
		// interface Locals {}
		// interface PageData {}
		// interface PageState {}
		// interface Platform {}
	}

	interface ImportMetaEnv {
		/**
		 * `testnet` when this build is for the Ergo testnet explorer; unset or any other
		 * value means mainnet. Set at build time: `PUBLIC_NETWORK=testnet npm run build`.
		 */
		readonly PUBLIC_NETWORK?: string;
	}
}

export {};
