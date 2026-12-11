import { describe, expect, it } from 'vitest';
import txJson from '../../../tests/fixtures/receipts/storage-rent-tx.json';
import blockJson from '../../../tests/fixtures/receipts/storage-rent-block.json';
import type { BoxDto, TokenDto, TxDto, TxEvidence } from '../../src/lib/api/types.ts';
import { txSummary } from '../../src/lib/tx/summary.ts';

const P2PK = '0008cd03a5b9ae24950ee854694a9832914324a6b69121fcd468bcc7c4023b5874f353cf';
const ALICE = '9fAlice' + 'a'.repeat(44);
const BOB = '9hBobby' + 'b'.repeat(44);
const POOL = 'PoolScript' + 'p'.repeat(60);

function box(over: Partial<BoxDto>): BoxDto {
	return {
		id: 'b',
		tx_id: 't',
		index: 0,
		value: '1000000000',
		creation_height: 1_900_000,
		ergo_tree: P2PK,
		address: ALICE,
		template_hash: null,
		tree_hash: 'tree-alice',
		tokens: [],
		registers: null,
		size: 80,
		spent_by: null,
		spent_height: null,
		rent: {
			maturity_height: 0,
			due_nano: '0',
			claimable_at_tip: false,
			consensus_fee_nano: '100000000',
			collectible: true
		},
		...over
	};
}
const alice = (over: Partial<BoxDto> = {}) => box(over);
const bob = (over: Partial<BoxDto> = {}) => box({ address: BOB, tree_hash: 'tree-bob', ...over });
const feeBox = (value: string) =>
	box({ kind: 'fee', address: 'fee', tree_hash: 'tree-fee', ergo_tree: '1005', value });
const token = (id: string, amount: string, name: string | null, decimals = 0): TokenDto => ({
	id,
	amount,
	name,
	decimals
});

function tx(over: Partial<TxDto>): TxDto {
	return {
		id: 'tx',
		height: 2_000_000,
		index: 0,
		timestamp: 0,
		size: 100,
		fee: '0',
		inputs: [],
		data_inputs: [],
		outputs: [],
		...over
	};
}
const spend = (...boxes: BoxDto[]) => boxes.map((b) => ({ id: b.id, box: b }));

describe('txSummary', () => {
	it('states a transfer by net change, so change returning to the sender is not counted', () => {
		const t = tx({
			fee: '1100000',
			inputs: spend(alice({ value: '10000000000' })),
			outputs: [bob({ value: '3000000000' }), alice({ value: '6998900000' }), feeBox('1100000')]
		});
		expect(txSummary(t)).toEqual(['3 ERG moved from 9fAlic…aaaa to 9hBobb…bbbb (fee 0.0011 ERG).']);
	});

	it('describes boxes combined at one address without inventing a recipient', () => {
		const t = tx({
			fee: '1000000',
			inputs: spend(
				alice({ id: 'a1', value: '2000000000' }),
				alice({ id: 'a2', value: '1000000000' })
			),
			outputs: [alice({ value: '2999000000' }), feeBox('1000000')]
		});
		expect(txSummary(t)).toEqual([
			'Boxes at 9fAlic…aaaa were combined or split (2 in, 1 out); nothing moved to another address (fee 0.001 ERG).'
		]);
	});

	it('states both sides when two addresses each give and receive', () => {
		const sig = token('sig', '30000', 'SigUSD', 2);
		const t = tx({
			fee: '2000000',
			inputs: spend(
				alice({ value: '10002000000' }),
				box({
					address: POOL,
					tree_hash: 'tree-pool',
					ergo_tree: '1999',
					value: '500000000000',
					tokens: [token('sig', '9000000', 'SigUSD', 2)]
				})
			),
			outputs: [
				alice({ value: '0', tokens: [sig] }),
				box({
					address: POOL,
					tree_hash: 'tree-pool',
					ergo_tree: '1999',
					value: '510000000000',
					tokens: [token('sig', '8970000', 'SigUSD', 2)]
				}),
				feeBox('2000000')
			]
		});
		const [sentence] = txSummary(t);
		expect(sentence).toBe(
			'9fAlic…aaaa gave 10 ERG and received 300 SigUSD from PoolSc…pppp (fee 0.002 ERG).'
		);
	});

	it('does not count a fee-only spender as giving: the move is one-way', () => {
		const noodles = token('mg', '2000', 'Mi Goreng');
		const t = tx({
			fee: '1100000',
			inputs: spend(alice({ id: 'a1', tokens: [noodles] }), bob({ id: 'b1' })),
			outputs: [alice(), bob({ value: '998900000', tokens: [noodles] }), feeBox('1100000')]
		});
		expect(txSummary(t)).toEqual([
			'2,000 Mi Goreng moved from 9fAlic…aaaa to 9hBobb…bbbb (fee 0.0011 ERG).'
		]);
	});

	it('reports minting separately instead of saying the new tokens moved', () => {
		const t = tx({
			fee: '1000000',
			inputs: spend(alice({ id: 'mint-id', value: '2000000000' })),
			outputs: [
				alice({ value: '1999000000', tokens: [token('mint-id', '1000', 'Kadia Test', 0)] }),
				feeBox('1000000')
			]
		});
		expect(txSummary(t)).toEqual([
			'Boxes at 9fAlic…aaaa were combined or split (1 in, 1 out); nothing moved to another address (fee 0.001 ERG).',
			'Minted 1,000 Kadia Test.'
		]);
	});

	it('names at most two tokens and counts the rest', () => {
		const tokens = ['t1', 't2', 't3', 't4'].map((id) => token(id, '5', id.toUpperCase()));
		const t = tx({
			inputs: spend(alice({ value: '1000000000', tokens })),
			outputs: [bob({ value: '1000000000', tokens })]
		});
		expect(txSummary(t)[0]).toBe(
			'1 ERG, 5 T1, 5 T2 and 2 other tokens moved from 9fAlic…aaaa to 9hBobb…bbbb.'
		);
	});

	it('refuses to net amounts while an input is unindexed', () => {
		const t = tx({ inputs: [{ id: 'x', box: null }, ...spend(alice())], outputs: [bob()] });
		expect(txSummary(t)).toEqual([
			'1 of 2 inputs are not indexed yet, so the net movement is not established.'
		]);
	});

	it('describes emission and fee collection from the indexed contract identities', () => {
		const emission = box({
			kind: 'emission',
			address: 'emission',
			tree_hash: 'tree-emission',
			value: '100000000000'
		});
		const reward = tx({
			inputs: spend(emission),
			outputs: [
				box({
					kind: 'emission',
					address: 'emission',
					tree_hash: 'tree-emission',
					value: '97000000000'
				}),
				box({ address: 'reward', tree_hash: 'tree-reward', value: '3000000000' })
			]
		});
		expect(txSummary(reward)).toEqual(['Block reward: 3 ERG released from the emission contract.']);
		const collect = tx({
			inputs: spend(feeBox('1000000'), feeBox('2000000')),
			outputs: [box({ address: 'miner', tree_hash: 'tree-miner', value: '3000000' })]
		});
		expect(txSummary(collect)).toEqual(['A miner collected 0.003 ERG of fees from 2 fee boxes.']);
	});

	it('recognizes a real storage rent claim from node evidence', () => {
		const rent = txJson as TxDto;
		const evidence: TxEvidence = {
			tx_id: rent.id,
			block_id: rent.block_id!,
			height: rent.height,
			assurance: 'trusted_node_response',
			inputs: blockJson.blockTransactions.transactions[rent.index].inputs.map((input) => ({
				id: input.boxId,
				proof: input.spendingProof.proofBytes === '' ? 'empty' : 'nonempty',
				extension_127: (input.spendingProof.extension as Record<string, string>)['127'] ?? null
			}))
		};
		const [sentence] = txSummary(rent, evidence);
		expect(sentence).toMatch(
			/^Storage rent was collected from \d+ box(es)? left unspent for at least four years\.$/
		);
	});

	it('points to the structural reading of the contract it spends', () => {
		const script = box({ address: POOL, tree_hash: 'tree-pool', ergo_tree: '1999' });
		const t = tx({ inputs: spend(script), outputs: [bob()] });
		expect(txSummary(t)).toEqual([
			'1 ERG moved from PoolSc…pppp to 9hBobb…bbbb.',
			'It spends a contract the explorer reads below — structure only, never executed.'
		]);
	});

	it('states the concrete reading when the explorer has one', () => {
		const script = box({ address: POOL, tree_hash: 'tree-pool', ergo_tree: '1999' });
		const t = tx({ inputs: spend(script), outputs: [bob()] });
		expect(
			txSummary(
				t,
				null,
				'It spends a contract the explorer reads below. Read from its structure, it allows spending with 2 of these 3 signatures — never executed.'
			)
		).toEqual([
			'1 ERG moved from PoolSc…pppp to 9hBobb…bbbb.',
			'It spends a contract the explorer reads below. Read from its structure, it allows spending with 2 of these 3 signatures — never executed.'
		]);
	});

	it('never claims intent or ownership', () => {
		const t = tx({ inputs: spend(alice()), outputs: [bob()] });
		expect(txSummary(t).join(' ')).not.toMatch(/\b(paid|pays|sent|sends|owner|owns|wallet)\b/i);
	});
});
