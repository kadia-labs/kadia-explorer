<script lang="ts">
	import { onMount } from 'svelte';
	import { apiUrl, appPath } from '$lib/base-path';

	interface ConstantRow {
		index: number;
		type_name: string;
		value: string;
	}
	interface OpcodeHit {
		opcode: number;
		name: string;
		count: number;
	}
	interface Inference {
		kind: string;
		detail: string;
		evidence: string;
	}
	interface ScriptShape {
		parsed: boolean;
		constants: ConstantRow[];
		opcodes: OpcodeHit[];
		registers: number[];
		context_reads: number[];
		inferences: Inference[];
	}
	interface TreeShape {
		tree_hash: string;
		template_hash: string | null;
		address: string | null;
		kind: string;
		shape: ScriptShape;
	}

	let { id }: { id: string } = $props();
	let trees = $state<TreeShape[]>([]);

	onMount(async () => {
		try {
			const res = await fetch(apiUrl(`/txs/${encodeURIComponent(id)}/script-shape`));
			if (!res.ok) return;
			const body = (await res.json()) as { trees: TreeShape[] };
			trees = body.trees ?? [];
		} catch {
			// A failed reading must never take the page down: the rest of the
			// transaction stands on its own evidence, and an absent panel is
			// honest where a wrong one would not be.
		}
	});

	// The badge word per inference kind is the kind itself; the tier word ("inferred")
	// is what separates a guess from a fact on the page.
	const TIER: Record<string, string> = {
		signature: 'inferred',
		multisig: 'inferred',
		'height-gate': 'inferred',
		'register-data': 'inferred',
		'context-params': 'inferred',
		'token-reference': 'inferred'
	};
</script>

{#if trees.length}
	<section class="shape" aria-label="Script shape of this transaction's contracts">
		<h2>Script shape</h2>
		<p class="disclaimer">
			Read from the script's structure, never executed. Named patterns are heuristic readings, not
			guarantees; decoded values are what the bytes contain.
		</p>
		{#each trees as tree (tree.tree_hash)}
			<article class="tree">
				<header>
					{#if tree.address}
						<a class="mono addr" href={appPath(`/address/${tree.address}`)}>{tree.address}</a>
					{:else}
						<span class="mono addr">no address</span>
					{/if}
					<span class="tier known" title="exact tree hash of the script"
						>tree {tree.tree_hash.slice(0, 12)}…</span
					>
				</header>
				{#if !tree.shape.parsed}
					<p class="unparsed">
						This tree's body is beyond the script versions this build parses; no reading is claimed
						for it.
					</p>
				{/if}
				{#if tree.shape.inferences.length}
					<ul class="inferences">
						{#each tree.shape.inferences as inf (inf.kind + inf.evidence)}
							<li>
								<span class="tier {TIER[inf.kind] ?? 'inferred'}" title={inf.evidence}>
									{TIER[inf.kind] ?? 'inferred'}
								</span>
								<span class="detail">{inf.detail}</span>
							</li>
						{/each}
					</ul>
				{/if}
				{#if tree.shape.opcodes.length}
					<p class="census">
						{#each tree.shape.opcodes as hit (hit.opcode)}
							<span class="chip" title={`opcode ${hit.opcode}, appears ${hit.count} time(s)`}>
								{hit.name} ×{hit.count}
							</span>
						{/each}
					</p>
				{/if}
				{#if tree.shape.constants.length}
					<details>
						<summary>Constants ({tree.shape.constants.length}) — decoded from bytes</summary>
						<table class="table">
							<tbody>
								{#each tree.shape.constants as c (c.index)}
									<tr>
										<td class="idx">#{c.index}</td>
										<td class="type">{c.type_name}</td>
										<td class="mono val">{c.value}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					</details>
				{/if}
			</article>
		{/each}
	</section>
{/if}

<style>
	.shape {
		margin-top: var(--space-6);
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.shape h2 {
		font-size: var(--fs-h2, 18px);
	}
	.disclaimer {
		font-size: var(--fs-data);
		color: var(--fg-muted);
	}
	.tree {
		border: var(--rule);
		border-radius: var(--radius-card, 10px);
		padding: var(--space-4);
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.tree header {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.addr {
		font-size: var(--fs-data);
	}
	.tier {
		font-size: 11px;
		font-weight: 600;
		border: 1px solid var(--rule);
		border-radius: 999px;
		padding: 1px 8px;
		color: var(--fg-muted);
		white-space: nowrap;
	}
	.tier.known {
		border-color: var(--ok, #2e7d32);
		color: var(--ok-ink, #2e7d32);
	}
	.inferences {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.inferences li {
		display: flex;
		align-items: baseline;
		gap: var(--space-2);
	}
	.census {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: 0;
	}
	.chip {
		font-size: 11px;
		border: 1px solid var(--rule);
		border-radius: 999px;
		padding: 1px 8px;
		color: var(--fg-muted);
	}
	.unparsed {
		font-size: var(--fs-data);
		color: var(--fg-muted);
	}
	.idx {
		color: var(--fg-muted);
		white-space: nowrap;
	}
	.type {
		white-space: nowrap;
	}
	.val {
		word-break: break-all;
	}
	details summary {
		cursor: pointer;
		font-size: var(--fs-data);
	}
</style>
