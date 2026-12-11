import { apiUrl } from '$lib/base-path';

export interface ConstantRow {
	index: number;
	type_name: string;
	value: string;
}

export interface OpcodeHit {
	opcode: number;
	name: string;
	count: number;
}

export interface Inference {
	kind: string;
	detail: string;
	evidence: string;
	/**
	 * Plain-language fragment for a reading that carries a concrete value (a
	 * signature count, a block number). Absent for category-only readings.
	 * Assembled into one receipt sentence by contractGloss — still a
	 * structural reading, never an evaluation result.
	 */
	gloss?: string | null;
}

export interface ScriptShape {
	parsed: boolean;
	constants: ConstantRow[];
	opcodes: OpcodeHit[];
	registers: number[];
	context_reads: number[];
	inferences: Inference[];
}

export interface TreeShape {
	tree_hash: string;
	template_hash: string | null;
	address: string | null;
	kind: string;
	shape: ScriptShape;
}

/**
 * The structural readings of a transaction's contracts. A failed fetch yields
 * an empty list, never an error: the rest of the transaction stands on its
 * own evidence, and an absent reading is honest where a wrong one would not
 * be.
 */
export async function fetchScriptShapes(id: string): Promise<TreeShape[]> {
	try {
		const res = await fetch(apiUrl(`/txs/${encodeURIComponent(id)}/script-shape`));
		if (!res.ok) return [];
		const body = (await res.json()) as { trees?: TreeShape[] };
		return body.trees ?? [];
	} catch {
		return [];
	}
}

/**
 * The receipt sentence for a transaction that spends a contract, assembled
 * from the concrete values its structural readings carry: "2 of these 3
 * signatures", "from block 691,234 onwards". Returns null when no reading
 * carries a value, so the caller keeps its pointer sentence instead of
 * inventing content.
 */
export function contractGloss(trees: TreeShape[] | null | undefined): string | null {
	if (!trees?.length) return null;
	const fragments: string[] = [];
	for (const tree of trees) {
		for (const inf of tree.shape.inferences) {
			const gloss = inf.gloss;
			if (typeof gloss === 'string' && gloss.length > 0 && !fragments.includes(gloss)) {
				fragments.push(gloss);
			}
		}
	}
	if (!fragments.length) return null;
	// Signature-type fragments ("with …") lead: who signs reads before when,
	// and the order stays deterministic. Array sort is stable, so everything
	// else keeps collection order.
	const ordered = [...fragments].sort(
		(a, b) => Number(b.startsWith('with')) - Number(a.startsWith('with'))
	);
	const joined =
		ordered.length === 1
			? ordered[0]
			: `${ordered.slice(0, -1).join(', ')} and ${ordered[ordered.length - 1]}`;
	return `It spends a contract the explorer reads below. Read from its structure, it allows spending ${joined} — never executed.`;
}
