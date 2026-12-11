import { describe, expect, it } from 'vitest';
import { contractGloss, type TreeShape } from '../../src/lib/tx/script-shape.ts';

function tree(glosses: (string | null | undefined)[]): TreeShape {
	return {
		tree_hash: 't'.repeat(64),
		template_hash: null,
		address: null,
		kind: 'box',
		shape: {
			parsed: true,
			constants: [],
			opcodes: [],
			registers: [],
			context_reads: [],
			inferences: glosses.map((gloss, i) => ({
				kind: 'threshold',
				detail: `mock detail ${i}`,
				evidence: `mock evidence ${i}`,
				gloss
			}))
		}
	};
}

describe('contractGloss', () => {
	it('is silent when there are no readings', () => {
		expect(contractGloss(null)).toBeNull();
		expect(contractGloss(undefined)).toBeNull();
		expect(contractGloss([])).toBeNull();
	});

	it('is silent when no reading carries a value', () => {
		expect(contractGloss([tree([null, undefined]), tree([null])])).toBeNull();
		expect(contractGloss([tree([''])])).toBeNull();
	});

	it('assembles one concrete fragment into a plain sentence', () => {
		expect(contractGloss([tree(['with 2 of these 3 signatures'])])).toBe(
			'It spends a contract the explorer reads below. Read from its structure, it allows spending with 2 of these 3 signatures — never executed.'
		);
	});

	it('joins several concrete values with and', () => {
		expect(
			contractGloss([tree(['with 2 of these 3 signatures', 'from block 691,234 onwards'])])
		).toBe(
			'It spends a contract the explorer reads below. Read from its structure, it allows spending with 2 of these 3 signatures and from block 691,234 onwards — never executed.'
		);
	});

	it('lists three or more values with commas before the and, signature-type first', () => {
		expect(
			contractGloss([
				tree(['with one signature alone', 'until block 700,000', 'with 2 of these 3 keys'])
			])
		).toContain('with one signature alone, with 2 of these 3 keys and until block 700,000');
	});

	it('counts one fragment once, however many trees carry it', () => {
		expect(
			contractGloss([
				tree(['with 2 of these 3 signatures']),
				tree(['with 2 of these 3 signatures'])
			])
		).toBe(
			'It spends a contract the explorer reads below. Read from its structure, it allows spending with 2 of these 3 signatures — never executed.'
		);
	});

	it('merges fragments across trees', () => {
		expect(
			contractGloss([tree(['from block 691,234 onwards']), tree(['with 2 of these 3 signatures'])])
		).toContain('with 2 of these 3 signatures and from block 691,234 onwards');
	});

	it('never claims intent, safety or evaluation', () => {
		const sentence = contractGloss([tree(['with 2 of these 3 signatures'])]) ?? '';
		expect(sentence).not.toMatch(/\b(paid|pays|sent|sends|owner|safe|verified|trusted)\b/);
		expect(sentence).toContain('never executed');
	});
});
