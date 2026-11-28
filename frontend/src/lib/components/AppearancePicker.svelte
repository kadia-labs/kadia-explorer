<script lang="ts">
	import { density, type Density } from '$lib/theme/theme.svelte';
	import Icon from './Icon.svelte';

	// The explorer has one style, Kadia's; what a reader still chooses here is the density.
	let dialog: HTMLDialogElement;
	const densities: { id: Density; name: string; description: string }[] = [
		{ id: 'standard', name: 'Standard', description: 'Balanced spacing for everyday use.' },
		{ id: 'compact', name: 'Compact', description: 'More records and less space between sections.' }
	];
	let opener: HTMLButtonElement;
	let isOpen = $state(false);
	let announcement = $state('');
	const currentName = $derived(densities.find((choice) => choice.id === density.current)!.name);

	function show() {
		dialog.showModal();
		isOpen = true;
		dialog.querySelector<HTMLInputElement>('input:checked')?.focus();
	}
	function closed() {
		isOpen = false;
		opener?.focus();
	}
	function keys(event: KeyboardEvent) {
		// Keep the mobile navigation's Escape handler from taking focus out of the modal.
		if (event.key === 'Escape') event.stopPropagation();
		if (event.key !== 'Tab') return;
		// A native radio group has one Tab stop: its selected option. Arrow keys move within it.
		const controls = Array.from(
			dialog.querySelectorAll<HTMLElement>('button:not([disabled]), input[type="radio"]:checked')
		);
		const first = controls[0];
		const last = controls.at(-1);
		if (event.shiftKey && document.activeElement === first) {
			event.preventDefault();
			last?.focus();
		} else if (!event.shiftKey && document.activeElement === last) {
			event.preventDefault();
			first?.focus();
		}
	}
</script>

<button
	type="button"
	class="appearance-trigger"
	aria-label="Display density"
	aria-describedby="current-appearance"
	aria-haspopup="dialog"
	aria-expanded={isOpen}
	aria-controls="appearance-dialog"
	bind:this={opener}
	onclick={show}
>
	<Icon name="layers" size={17} /><span class="trigger-label">Density</span>
</button>
<span id="current-appearance" class="visually-hidden">{currentName} density selected</span>

<dialog
	id="appearance-dialog"
	class="appearance-dialog"
	bind:this={dialog}
	aria-labelledby="appearance-heading"
	aria-describedby="appearance-description"
	onclose={closed}
	onkeydown={keys}
>
	<header class="appearance-heading">
		<div>
			<h2 id="appearance-heading">Display density</h2>
			<p id="appearance-description">
				How much fits on a screen. Text stays readable and touch controls stay large, in light and
				dark mode.
			</p>
		</div>
		<button type="button" class="close-appearance" onclick={() => dialog.close()}>Close</button>
	</header>
	<fieldset class="density-options">
		<legend>Information density</legend>
		<div class="density-choices">
			{#each densities as choice (choice.id)}
				<label class="density-choice" class:selected={density.current === choice.id}>
					<input
						type="radio"
						name="explorer-density"
						value={choice.id}
						aria-label={choice.name}
						aria-describedby={`density-${choice.id}-description`}
						checked={density.current === choice.id}
						onchange={() => {
							density.set(choice.id);
							announcement = `${choice.name} density selected.`;
						}}
					/>
					<span
						><strong>{choice.name}</strong><span id={`density-${choice.id}-description`}
							>{choice.description}</span
						></span
					>
				</label>
			{/each}
		</div>
	</fieldset>
	<p class="appearance-feedback" role="status" aria-live="polite">
		{announcement || `${currentName} density is selected.`}
	</p>
</dialog>

<style>
	.density-options {
		border: 0;
		border-top: var(--rule);
		margin: 0 24px 20px;
		padding: 12px 0 0;
		min-width: 0;
	}
	.density-options legend {
		padding-right: 12px;
		font-size: 14px;
		font-weight: 700;
	}
	.density-choices {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 12px;
	}
	.density-choice {
		display: flex;
		gap: 10px;
		align-items: start;
		padding: 12px;
		border: var(--rule);
		border-radius: 8px;
		cursor: pointer;
	}
	.density-choice.selected {
		border-color: var(--accent-ink);
		box-shadow: 0 0 0 1px var(--accent-ink);
	}
	.density-choice input {
		accent-color: var(--accent-ink);
		flex: none;
		margin: 4px 0 0;
	}
	.density-choice strong {
		display: block;
		font-size: 14px;
	}
	.density-choice span span {
		display: block;
		color: var(--fg-muted);
		font-size: 12px;
		margin-top: 4px;
	}
	@media (max-width: 540px) {
		.density-options {
			margin-inline: 16px;
		}
		.density-choices {
			grid-template-columns: 1fr;
		}
	}
	.appearance-trigger {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: 7px;
		flex: none;
		min-height: 34px;
		padding: 7px 11px;
		border: var(--rule);
		border-radius: var(--radius-control);
		background: var(--surface-solid);
		color: var(--fg);
		font: inherit;
		font-size: 12px;
		cursor: pointer;
	}
	.appearance-trigger:hover {
		border-color: var(--fg-muted);
	}
	.appearance-dialog {
		width: min(680px, calc(100vw - 32px));
		max-height: calc(100dvh - 40px);
		margin: auto;
		padding: 0;
		border: var(--rule);
		border-radius: 18px;
		background: var(--surface-solid);
		color: var(--fg);
		box-shadow: 0 24px 100px #0006;
	}
	.appearance-dialog::backdrop {
		background: #03100db3;
		backdrop-filter: blur(5px);
	}
	.appearance-heading {
		position: sticky;
		top: 0;
		z-index: 1;
		display: flex;
		justify-content: space-between;
		align-items: flex-start;
		gap: 20px;
		padding: 24px;
		border-bottom: var(--rule);
		background: var(--surface-solid);
	}
	.appearance-heading h2 {
		font-size: 23px;
		line-height: 1.2;
		font-weight: 700;
		letter-spacing: -0.04em;
	}
	.appearance-heading p {
		max-width: 45ch;
		margin-top: 9px;
		color: var(--fg-muted);
		font-size: 13px;
	}
	.close-appearance {
		flex: none;
		padding: 9px 12px;
		border: var(--rule);
		border-radius: var(--radius-control);
		background: var(--bg);
		color: var(--fg);
		font: inherit;
		font-size: 12px;
		cursor: pointer;
	}
	.appearance-feedback {
		min-height: 18px;
		padding: 0 24px 20px;
		color: var(--fg-muted);
		font-size: 12px;
	}
	@media (max-width: 540px) {
		.appearance-trigger {
			width: 34px;
			padding: 7px;
		}
		.trigger-label {
			display: none;
		}
		.appearance-heading {
			padding: 18px 16px;
			gap: 14px;
		}
		.appearance-heading h2 {
			font-size: 20px;
		}
		.appearance-heading p {
			font-size: 12px;
		}
		.appearance-feedback {
			padding-inline: 16px;
		}
	}
	@media (pointer: coarse) {
		.appearance-trigger,
		.close-appearance {
			min-height: 44px;
		}
		.appearance-trigger {
			min-width: 44px;
		}
	}
</style>
