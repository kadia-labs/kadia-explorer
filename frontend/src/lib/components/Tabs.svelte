<script lang="ts">
	interface Tab {
		id: string;
		label: string;
		count?: number;
	}

	interface Props {
		tabs: Tab[];
		active: string;
		onchange: (id: string) => void;
		/** Accessible name for the tablist, e.g. "Address sections". */
		label: string;
	}

	let { tabs, active, onchange, label }: Props = $props();

	let refs: Record<string, HTMLButtonElement | undefined> = $state({});

	$effect(() => {
		const selected = refs[active];
		const strip = selected?.parentElement;
		if (!selected || !strip) return;
		// Reveal hash-selected tabs in an overflowing strip without scrolling the page.
		const reveal = () => {
			const tabBounds = selected.getBoundingClientRect();
			const stripBounds = strip.getBoundingClientRect();
			if (tabBounds.left < stripBounds.left) strip.scrollLeft += tabBounds.left - stripBounds.left;
			else if (tabBounds.right > stripBounds.right)
				strip.scrollLeft += tabBounds.right - stripBounds.right;
		};
		reveal();
		// The strip's box does not change when its tabs do, so the selected tab is watched too:
		// a web font arriving after the first reveal widens the tabs and would clip it again.
		const observer = new ResizeObserver(reveal);
		observer.observe(strip);
		observer.observe(selected);
		return () => observer.disconnect();
	});

	function move(delta: number) {
		if (tabs.length === 0) return;
		const at = tabs.findIndex((t) => t.id === active);
		const next = tabs[(((at < 0 ? 0 : at) + delta + tabs.length) % tabs.length)!];
		onchange(next.id);
		refs[next.id]?.focus();
	}

	function onkeydown(e: KeyboardEvent) {
		if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
			e.preventDefault();
			move(1);
		} else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
			e.preventDefault();
			move(-1);
		} else if (e.key === 'Home') {
			e.preventDefault();
			move(-tabs.findIndex((t) => t.id === active));
		} else if (e.key === 'End') {
			e.preventDefault();
			move(tabs.length - 1 - tabs.findIndex((t) => t.id === active));
		}
	}
</script>

<div class="tabs" role="tablist" aria-label={label}>
	{#each tabs as tab (tab.id)}
		<button
			bind:this={refs[tab.id]}
			type="button"
			role="tab"
			id={`tab-${tab.id}`}
			aria-selected={tab.id === active}
			aria-controls={`panel-${tab.id}`}
			tabindex={tab.id === active ? 0 : -1}
			class="tab"
			class:selected={tab.id === active}
			onclick={() => onchange(tab.id)}
			{onkeydown}
		>
			{tab.label}{#if tab.count !== undefined}<span class="count">{tab.count}</span>{/if}
		</button>
	{/each}
</div>

<style>
	.tabs {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-4);
		border-bottom: var(--rule);
	}
	.tab {
		background: none;
		border: 0;
		border-bottom: 2px solid transparent;
		padding: var(--space-2) 0;
		color: var(--fg-muted);
		cursor: pointer;
	}
	.tab:hover {
		color: var(--fg);
	}
	.selected {
		color: var(--fg);
		border-bottom-color: var(--accent-ink);
	}
	.count {
		margin-left: var(--space-1);
		color: var(--fg-muted);
		font-size: 12px;
	}
</style>
