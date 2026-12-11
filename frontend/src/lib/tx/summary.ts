import type { TxDto, TxEvidence } from '$lib/api/types';
import { transactionDeposits, type RosenChain } from '$lib/apps/rosen';
import { formatErg, formatTokenAmount } from '$lib/format/amount';
import { truncateMiddle } from '$lib/format/hash';
import { transactionEffects, type AddressEffect, type TokenChange } from './effects';
import { rentInputs, txKind } from './kind';
import { transactionOrders, type SpectrumOrder } from './spectrum';

/** A plain-language account of what a transaction verifiably did, built only from the evidence
 * the receipt uses: net balance changes per address, the conservative kind and the
 * application decoders. It states amounts and addresses. It never states intent ("paid",
 * "sent") or ownership: a change output and a payment look the same on chain.
 *
 * `contractGloss` is the receipt sentence assembled from the concrete values of a
 * transaction's structural script readings (signature counts, block numbers); when absent,
 * the contract-interaction sentence falls back to a pointer to the reading below. */
export function txSummary(
	tx: TxDto,
	evidence?: TxEvidence | null,
	contractGloss?: string | null
): string[] {
	const effects = transactionEffects(tx);
	if (!effects.complete) {
		return [
			`${effects.missingInputs} of ${tx.inputs.length} inputs are not indexed yet, so the net movement is not established.`
		];
	}
	const kind = txKind(tx, evidence);
	const fee = BigInt(tx.fee);
	if (kind.kind === 'rent') {
		const n = rentInputs(tx, evidence).length;
		return [
			`Storage rent was collected from ${count(n, 'box', 'boxes')} left unspent for at least four years.`
		];
	}
	if (kind.kind === 'emission') {
		const emission = effects.addresses.find((a) => a.kind === 'emission');
		const released = emission && emission.erg < 0n ? -emission.erg : 0n;
		return [`Block reward: ${formatErg(released)} ERG released from the emission contract.`];
	}
	if (kind.kind === 'fee') {
		const total = tx.inputs.reduce((sum, i) => sum + BigInt(i.box!.value), 0n);
		return [
			`A miner collected ${formatErg(total)} ERG of fees from ${count(tx.inputs.length, 'fee box', 'fee boxes')}.`
		];
	}

	const minted = new Set(effects.supplyChanges.map(([id]) => id));
	const parties = effects.addresses.filter((a) => a.kind !== 'fee');
	const gives = (a: AddressEffect) => a.erg < 0n || moved(a).some((t) => t.amount < 0n);
	const gets = (a: AddressEffect) => a.erg > 0n || moved(a).some((t) => t.amount > 0n);
	function moved(a: AddressEffect): TokenChange[] {
		return a.tokens.filter((t) => !minted.has(t.id));
	}
	const ergGain = (a: AddressEffect) => (a.erg > 0n ? a.erg : 0n);
	const gains = (a: AddressEffect) => add(empty(), ergGain(a), moved(a));

	const sentences: string[] = [];
	const senders = parties.filter(gives);
	const receivers = parties.filter(gets);
	const both = parties.filter((a) => gives(a) && gets(a));
	const feeNote = fee > 0n ? ` (fee ${formatErg(fee)} ERG)` : '';
	if (!receivers.length && parties.length === 1 && senders.length <= 1) {
		const [only] = parties;
		sentences.push(
			`Boxes at ${who([only])} were combined or split (${only.inputs} in, ${only.outputs} out); nothing moved to another address${feeNote}.`
		);
	} else if (parties.length === 2) {
		// Between two addresses, what moved each way is what each side gained. The fee is
		// stated once: who funded it is not established, so it is never counted as "given".
		// The subject is the side with a P2PK address when only one has one.
		const [a, b] =
			isP2pkAddress(parties[1]) && !isP2pkAddress(parties[0]) ? [parties[1], parties[0]] : parties;
		const toB = gains(b);
		const toA = gains(a);
		if (!isEmpty(toB) && !isEmpty(toA)) {
			sentences.push(
				`${who([a])} gave ${assets(toB)} and received ${assets(toA)} from ${who([b])}${feeNote}.`
			);
		} else if (!isEmpty(toB)) {
			sentences.push(`${assets(toB)} moved from ${who([a])} to ${who([b])}${feeNote}.`);
		} else if (!isEmpty(toA)) {
			sentences.push(`${assets(toA)} moved from ${who([b])} to ${who([a])}${feeNote}.`);
		} else {
			sentences.push(
				`Boxes at ${who([a])} and ${who([b])} were rearranged; nothing moved between them${feeNote}.`
			);
		}
	} else if (!both.length && receivers.length) {
		const received = receivers.reduce((acc, r) => add(acc, ergGain(r), moved(r)), empty());
		sentences.push(
			`${assets(received)} moved from ${who(senders)} to ${who(receivers)}${feeNote}.`
		);
	} else if (parties.length) {
		sentences.push(
			`Assets moved between ${count(parties.length, 'address', 'addresses')}${feeNote}; the balance changes below show each one.`
		);
	}

	for (const [id, change] of effects.supplyChanges) {
		const token = tx.outputs.flatMap((o) => o.tokens).find((t) => t.id === id) ??
			tx.inputs.flatMap((i) => i.box?.tokens ?? []).find((t) => t.id === id) ?? {
				id,
				name: null,
				decimals: null
			};
		const amount = change < 0n ? -change : change;
		const label = `${formatTokenAmount(amount.toString(), token.decimals)} ${tokenName(token)}`;
		sentences.push(change > 0n ? `Minted ${label}.` : `Burned ${label}.`);
	}

	const orders = transactionOrders(tx);
	if (orders.length === 1) sentences.push(orderSentence(orders[0]));
	else if (orders.length > 1) sentences.push(`Places ${orders.length} Spectrum orders.`);
	const deposits = transactionDeposits(tx);
	for (const d of deposits) {
		sentences.push(
			`Starts a Rosen bridge transfer of ${formatErg(d.amount)} ERG to ${CHAINS[d.toChain]}.`
		);
	}
	if (kind.label === 'Contract interaction' && !orders.length && !deposits.length) {
		sentences.push(
			contractGloss ??
				'It spends a contract the explorer reads below — structure only, never executed.'
		);
	}
	return sentences;
}

const CHAINS: Record<RosenChain, string> = {
	cardano: 'Cardano',
	ethereum: 'Ethereum',
	binance: 'BNB Chain'
};

function orderSentence(order: SpectrumOrder): string {
	switch (order.kind) {
		case 'swap_sell':
			return `Places a Spectrum order to swap ${formatErg(order.baseNano)} ERG.`;
		case 'swap_buy': {
			const token = order.box.tokens.find((t) => t.id === order.baseId);
			const label = token
				? `${formatTokenAmount(order.baseAmount.toString(), token.decimals)} ${tokenName(token)}`
				: 'a token';
			return `Places a Spectrum order to swap ${label} for ERG.`;
		}
		case 'deposit':
			return 'Places a Spectrum order to add liquidity to a pool.';
		case 'redeem':
			return 'Places a Spectrum order to withdraw liquidity from a pool.';
	}
}

interface Assets {
	erg: bigint;
	tokens: Map<string, TokenChange>;
}
function empty(): Assets {
	return { erg: 0n, tokens: new Map() };
}
function isEmpty(a: Assets): boolean {
	return a.erg === 0n && a.tokens.size === 0;
}
/** A mainnet P2PK address: header 0x01, 33-byte key, checksum (51 base58 characters). */
function isP2pkAddress(a: AddressEffect): boolean {
	return a.address !== null && a.address.length === 51 && a.address.startsWith('9');
}
/** Adds the positive token amounts and `erg` to `acc`. */
function add(acc: Assets, erg: bigint, tokens: TokenChange[]): Assets {
	acc.erg += erg;
	for (const t of tokens) {
		if (t.amount <= 0n) continue;
		const existing = acc.tokens.get(t.id);
		if (existing) existing.amount += t.amount;
		else acc.tokens.set(t.id, { ...t });
	}
	return acc;
}

const SHOWN_TOKENS = 2;
function assets(a: Assets): string {
	const parts: string[] = [];
	if (a.erg > 0n) parts.push(`${formatErg(a.erg)} ERG`);
	const tokens = [...a.tokens.values()];
	for (const t of tokens.slice(0, SHOWN_TOKENS)) {
		parts.push(`${formatTokenAmount(t.amount.toString(), t.decimals)} ${tokenName(t)}`);
	}
	if (tokens.length > SHOWN_TOKENS) {
		parts.push(count(tokens.length - SHOWN_TOKENS, 'other token', 'other tokens'));
	}
	if (!parts.length) return 'Nothing';
	if (parts.length === 1) return parts[0];
	return `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
}

function tokenName(t: { id: string; name: string | null }): string {
	return t.name?.trim() || `token ${truncateMiddle(t.id, 6, 4)}`;
}

function who(parties: AddressEffect[]): string {
	if (parties.length === 1) {
		const [p] = parties;
		return p.address ? truncateMiddle(p.address, 6, 4) : 'an unindexed script';
	}
	return count(parties.length, 'address', 'addresses');
}

function count(n: number, one: string, many: string): string {
	return `${n} ${n === 1 ? one : many}`;
}
