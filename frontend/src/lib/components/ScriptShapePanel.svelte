<script lang="ts">
	import { appPath } from '$lib/base-path';
	import type { TreeShape } from '$lib/tx/script-shape';

	// The readings are fetched by the transaction page (it also assembles the
	// receipt sentence from them); the panel only renders what it is given.
	let { trees }: { trees: TreeShape[] } = $props();

	// The badge word per inference kind is the kind itself; the tier word ("inferred")
	// is what separates a guess from a fact on the page.
	const TIER: Record<string, string> = {
		signature: 'inferred',
		multisig: 'inferred',
		threshold: 'inferred',
		p2pk: 'inferred',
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
