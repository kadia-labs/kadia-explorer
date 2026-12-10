<script lang="ts">
	import '$lib/styles/tokens.css';
	import { appPath, BASE_PATH } from '$lib/base-path';
	import '$lib/styles/base.css';
	import '$lib/styles/appearances.css';
	import '$lib/styles/kadia.css';
	import '$lib/styles/density.css';
	import { page } from '$app/state';
	import { appearance, density, theme } from '$lib/theme/theme.svelte';
	import { status } from '$lib/status/status.svelte';
	import { savedAddresses, SAVED_ADDRESSES_KEY } from '$lib/addresses/saved.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import SearchBox from '$lib/components/SearchBox.svelte';
	import AppearancePicker from '$lib/components/AppearancePicker.svelte';
	import Icon, { type IconName } from '$lib/components/Icon.svelte';
	import { onMount } from 'svelte';
	import { IS_TESTNET, NETWORK_LABEL, OTHER_NETWORK_LABEL, OTHER_NETWORK_HREF } from '$lib/network';

	let { children } = $props();

	// The lag/stalled banner lives here rather than on the home page so every route surfaces a
	// degraded index — the status store is the single source, polled every 5 s by `status.start()`.
	const stalledInfo = $derived(status.current?.stalled ?? null);
	const showLagBanner = $derived.by(() => {
		const s = status.current;
		return s !== null && (s.lag_blocks > 100 || s.halted !== null);
	});

	const h = $derived(status.health);
	const pageKind = $derived(
		page.error
			? 'error'
			: page.route.id === '/'
				? 'home'
				: page.route.id === '/blocks/[id]'
					? 'block'
					: (page.route.id?.split('/')[1] ?? 'error')
	);

	/** The header floats over the page's first section and the lag banner floats under it, so
	 * both have to be reserved as space: `--banner-h` on the main column is what every page
	 * (and the home hero, which bleeds back up through it) offsets itself by. */
	const hasBanner = $derived(stalledInfo !== null || (showLagBanner && status.current !== null));

	interface NavLink {
		href: string;
		label: string;
		compactLabel?: string;
		icon: IconName;
		/** Whether the item earns a slot in the phone's bottom bar (five fit; six do not). */
		primary?: boolean;
		/** Whether the Kadia style shows it as a tab; the rest go under its More tab. */
		tab?: boolean;
	}

	const navLinks: NavLink[] = [
		{ href: appPath('/'), label: 'Home', icon: 'home', primary: true, tab: true },
		{ href: appPath('/blocks'), label: 'Blocks', icon: 'blocks', primary: true, tab: true },
		{ href: appPath('/txs'), label: 'Transactions', icon: 'txs', primary: true, tab: true },
		{ href: appPath('/mempool'), label: 'Mempool', icon: 'clock', tab: true },
		{ href: appPath('/mining'), label: 'Mining', icon: 'blocks' },
		{ href: appPath('/richlist'), label: 'Rich list', icon: 'richlist', tab: true },
		{ href: appPath('/tokens'), label: 'Tokens', icon: 'token', tab: true },
		{
			href: appPath('/rent'),
			label: 'Storage rent',
			compactLabel: 'Rent',
			icon: 'rent-coin',
			primary: true,
			tab: true
		},
		{ href: appPath('/saved'), label: 'Saved addresses', compactLabel: 'Saved', icon: 'addresses' },
		{ href: appPath('/applications'), label: 'Applications', icon: 'layers' },
		{ href: appPath('/investigate'), label: 'Investigate', icon: 'trace' },
		{
			href: appPath('/network'),
			label: 'Network history',
			compactLabel: 'Network',
			icon: 'status'
		},
		{
			href: appPath('/developers'),
			label: 'API playground',
			compactLabel: 'API',
			icon: 'contract'
		},
		{ href: appPath('/status'), label: 'Status', icon: 'status' }
	];
	// The tabs use the short labels ("Rent", "API"); the More menu and the phone bar the full ones.
	const compactNav = true;

	/** Every Kadia product, in the order the other Kadia apps show them (kadia-web
	 * packages/config/src/products.ts). Shown by the Kadia style only. */
	const kadiaProducts: { label: string; href: string }[] = [
		{ label: 'DEX', href: 'https://app.kadia.io/dex/?network=testnet' },
		{ label: 'Governance', href: 'https://app.kadia.io/governance/' },
		{ label: 'Lending', href: 'https://app.kadia.io/lending/' },
		{ label: 'Portfolio', href: 'https://app.kadia.io/portfolio/' },
		{ label: 'Oracle', href: 'https://app.kadia.io/oracle/' },
		{ label: 'Faucet', href: 'https://app.kadia.io/faucet/' },
		{ label: 'Docs', href: 'https://app.kadia.io/docs/' }
	];

	function isActive(href: string): boolean {
		const path = page.url.pathname;
		if (href === '/') return path === '/';
		return path === href || path.startsWith(`${href}/`);
	}

	// A transaction detail page belongs to the Transactions section, a token detail page to
	// Tokens. Boxes and addresses have no section of their own, so they light nothing rather
	// than claiming somebody else's row.
	const SECTION_OF: Record<string, string> = { '/tx': '/txs', '/token': '/tokens' };

	function isCurrent(href: string): boolean {
		if (isActive(href)) return true;
		// page.url.pathname includes the base path ('/testnet/blocks/42'), so strip it
		// before taking the first segment: the section map keys are plain app routes.
		const first = `/${page.url.pathname.slice(BASE_PATH.length).split('/')[1] ?? ''}`;
		return SECTION_OF[first] === href;
	}

	let moreOpen = $state(false);
	let tabsMoreOpen = $state(false);
	let moreButton: HTMLButtonElement;
	let navList: HTMLUListElement;
	let navOverflows = $state(false);

	$effect(() => {
		void page.url.pathname;
		moreOpen = false;
		tabsMoreOpen = false;
	});

	function dismissMore(event: KeyboardEvent) {
		if (event.key === 'Escape' && moreOpen) {
			moreOpen = false;
			moreButton?.focus();
		}
		if (event.key === 'Escape' && tabsMoreOpen) {
			tabsMoreOpen = false;
			tabsMoreButton?.focus();
		}
	}

	let tabsMoreButton: HTMLButtonElement;
	function closeTabsMore(event: MouseEvent) {
		if (tabsMoreOpen && !(event.target as Element | null)?.closest?.('.tabs-more')) {
			tabsMoreOpen = false;
		}
	}

	const year = new Date().getFullYear();

	onMount(() => {
		theme.init();
		appearance.init();
		density.init();
		savedAddresses.load();
		const syncSaved = (event: StorageEvent) => {
			if (event.key === SAVED_ADDRESSES_KEY || event.key === null) savedAddresses.load();
		};
		window.addEventListener('storage', syncSaved);
		const navSize = new ResizeObserver(() => {
			navOverflows = navList.scrollHeight > navList.clientHeight + 2;
		});
		navSize.observe(navList);
		status.start();
		return () => {
			navSize.disconnect();
			status.stop();
			window.removeEventListener('storage', syncSaved);
		};
	});
</script>

<svelte:window onkeydown={dismissMore} onclick={closeTabsMore} />

<div class="shell">
	<nav class="productbar" aria-label="Kadia products">
		<div class="productbar-in">
			<a class="pb-home" href="https://kadia.io/">Kadia</a>
			{#each kadiaProducts as product (product.label)}
				<a href={product.href}>{product.label}</a>
			{/each}
			<a href={appPath('/')} aria-current="true">Explorer</a>
		</div>
	</nav>
	<aside class="rail">
		<div class="rail-in">
			<a class="brand" href={appPath('/')} aria-label="Kadia Ergo Explorer">
				<span class="mark" aria-hidden="true">Σ</span>
				<span class="wordmark">
					<span class="name">Kadia</span>
					<span class="sub">Ergo Explorer</span>
				</span>
				{#if IS_TESTNET}
					<span class="network-badge" title="This explorer indexes the Ergo testnet">Testnet</span>
				{/if}
			</a>

			<nav class="nav" aria-label="Primary">
				<ul bind:this={navList}>
					{#each navLinks as link (link.href)}
						<li class:untabbed={!link.tab}>
							<a
								href={link.href}
								aria-label={link.label}
								class:current={isCurrent(link.href)}
								aria-current={isActive(link.href) ? 'page' : undefined}
							>
								<Icon name={link.icon} size={19} />
								<span class="nav-label"
									>{compactNav ? (link.compactLabel ?? link.label) : link.label}</span
								>
							</a>
						</li>
					{/each}
					<li class="tabs-more">
						<button
							type="button"
							class="tabs-more-toggle"
							class:current={navLinks.some((l) => !l.tab && isCurrent(l.href))}
							aria-expanded={tabsMoreOpen}
							aria-controls="tabs-more-links"
							onclick={() => (tabsMoreOpen = !tabsMoreOpen)}
							bind:this={tabsMoreButton}>More</button
						>
						<div class="tabs-more-links" id="tabs-more-links" hidden={!tabsMoreOpen}>
							{#each navLinks.filter((l) => !l.tab) as link (link.href)}
								<a
									href={link.href}
									class:current={isCurrent(link.href)}
									aria-current={isActive(link.href) ? 'page' : undefined}
									onclick={() => (tabsMoreOpen = false)}>{link.label}</a
								>
							{/each}
						</div>
					</li>
				</ul>
				<span class="nav-scroll-hint" hidden={!navOverflows} aria-hidden="true">Scroll ↕</span>
			</nav>

			<div class="rail-foot">
				<!-- The chain's state, restated where the eye rests between navigations. Every figure
			     comes from /v1/status; nothing here is estimated. -->
				<a class="chain" href={appPath('/status')} title={h.detail}>
					<span class="chain-head">
						<span class="dot tone-{h.tone}" aria-hidden="true"></span>
						{NETWORK_LABEL}
					</span>
					<span class="chain-row">
						<span>Indexed height</span>
						<b>{status.current?.indexed?.toLocaleString('en-US') ?? '—'}</b>
					</span>
					<span class="chain-row">
						<span>Behind the node</span>
						<b>{status.current ? `${status.current.lag_blocks.toLocaleString('en-US')}` : '—'}</b>
					</span>
					<span class="chain-row">
						<span>Indexer</span>
						<b>{status.current ? `${h.label.toLowerCase()}, ${status.current.mode}` : '—'}</b>
					</span>
				</a>

				<!-- The switch to the other chain. Both explorers live on one hostname
				     (mainnet at the root, testnet under /testnet/), so switching is a
				     plain link to the other base — the same origin serves both. -->
				<a
					class="pill net-switch"
					href={OTHER_NETWORK_HREF}
					title={`Open the ${OTHER_NETWORK_LABEL} explorer`}>{OTHER_NETWORK_LABEL}</a
				>

				<p class="note">
					Every figure here is read from the chain or computed from it. Hover one to see how.
				</p>
			</div>
		</div>
	</aside>

	<div class="main" style:--banner-h={hasBanner ? '30px' : '0px'}>
		<header class="topbar">
			<div class="search-slot" data-testid="search-slot">
				<SearchBox />
			</div>
			<div class="status-slot" data-testid="status-slot">
				<StatusBadge />
			</div>
			<AppearancePicker />
			<button
				type="button"
				class="theme-toggle"
				aria-label="Toggle theme"
				onclick={() => theme.toggle()}
			>
				<Icon name={theme.current === 'dark' ? 'sun' : 'moon'} size={18} />
			</button>
		</header>

		{#if stalledInfo}
			<div class="banner danger" role="alert">
				<span class="dot" aria-hidden="true"></span>
				<span
					>Indexer is waiting on block {stalledInfo.height} from the node for {stalledInfo.since_secs}
					s.</span
				>
			</div>
		{:else if showLagBanner && status.current}
			<div class="banner warn" role="status">
				<span class="dot" aria-hidden="true"></span>
				<span>Index is {status.current.lag_blocks} blocks behind the node.</span>
			</div>
		{/if}

		<main class="content" data-page={pageKind}>
			{@render children()}
		</main>

		<footer class="foot">
			<div class="foot-in">
				<a class="brand small" href={appPath('/')}>
					<span class="mark" aria-hidden="true">Σ</span>
					<span class="wordmark"><span class="name">Kadia</span></span>
				</a>
				<p class="foot-line">Open source, built for a fairer and more open future.</p>
				<nav class="foot-links" aria-label="Footer">
					<a href={appPath('/developers')}>API</a>
					<a href={appPath('/status')}>Status</a>
					<a href="https://github.com/arkadianet" rel="noreferrer">GitHub</a>
				</nav>
				<span class="pill mainnet"><span class="dot tone-{h.tone}"></span>{NETWORK_LABEL}</span>
				<a
					class="pill net-switch"
					href={OTHER_NETWORK_HREF}
					title={`Open the ${OTHER_NETWORK_LABEL} explorer`}>{OTHER_NETWORK_LABEL}</a
				>
			</div>
			<p class="copy">© {year} Kadia</p>
		</footer>
	</div>
</div>

<nav class="tabbar" aria-label="Primary">
	{#each navLinks.filter((l) => l.primary) as link (link.href)}
		<a
			href={link.href}
			class:current={isCurrent(link.href)}
			aria-current={isActive(link.href) ? 'page' : undefined}
		>
			<Icon name={link.icon} size={20} />
			<span
				>{link.label === 'Transactions'
					? 'Txs'
					: link.label === 'Storage rent'
						? 'Rent'
						: link.label}</span
			>
		</a>
	{/each}
	<div class="nav-more">
		<button
			type="button"
			class="more-toggle"
			aria-expanded={moreOpen}
			aria-controls="more-navigation"
			onclick={() => (moreOpen = !moreOpen)}
			bind:this={moreButton}
			class:current={navLinks.some((l) => !l.primary && isCurrent(l.href))}
		>
			<Icon name="menu" size={20} />
			<span>More</span>
		</button>
		<div class="more-links" id="more-navigation" hidden={!moreOpen}>
			{#each navLinks.filter((l) => !l.primary) as link (link.href)}
				<a
					href={link.href}
					class:current={isCurrent(link.href)}
					aria-current={isActive(link.href) ? 'page' : undefined}
					onclick={() => (moreOpen = false)}
				>
					<Icon name={link.icon} size={20} />{link.label}
				</a>
			{/each}
		</div>
	</div>
</nav>

<style>
	/* Only the Kadia style shows the product bar and the More tab (kadia.css). */
	.productbar,
	.tabs-more {
		display: none;
	}

	.shell {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		min-height: 100vh;
		--topbar-h: 60px;
	}

	/* ------------------------------------------------------------------------- the rail */
	/* The dark column paints the whole grid row; only its contents stick, so the panel never
	   stops halfway down a long page. */
	.rail {
		background: var(--ink-panel);
		color: var(--ink-fg);
	}

	.rail-in {
		display: flex;
		flex-direction: column;
		gap: var(--space-6);
		padding: var(--space-5) var(--space-4);
	}

	.brand {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		padding: 0 var(--space-2);
	}

	.brand:hover,
	.brand:focus-visible {
		color: inherit;
	}

	.mark {
		display: grid;
		place-items: center;
		width: 34px;
		height: 34px;
		flex: none;
		border-radius: 11px;
		background: var(--accent);
		color: var(--ink-panel);
		font-size: 19px;
		font-weight: 700;
		line-height: 1;
	}

	.wordmark {
		display: flex;
		flex-direction: column;
		line-height: 1.15;
		min-width: 0;
	}

	.name {
		font-size: 25px;
		font-weight: 700;
		letter-spacing: -0.02em;
	}

	.sub {
		font-size: 11px;
		font-weight: 500;
		color: var(--ink-fg-muted);
	}

	.network-badge {
		flex: none;
		margin-left: auto;
		padding: 1px 8px;
		border: 1px solid var(--warn);
		border-radius: 999px;
		color: var(--warn-ink);
		font-size: 11px;
		font-weight: 600;
		line-height: 1.5;
	}

	.nav ul {
		display: flex;
		flex-direction: column;
		gap: 2px;
	}

	.nav-scroll-hint {
		flex: none;
		text-align: center;
		font-size: 11px;
		line-height: 1.4;
		color: inherit;
	}

	.nav a {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		height: 42px;
		padding: 0 var(--space-3);
		border-radius: var(--radius-control);
		font-size: var(--fs-body);
		font-weight: 500;
		color: var(--ink-fg-muted);
	}

	.nav a:hover,
	.nav a:focus-visible {
		color: var(--ink-fg);
		background: rgba(233, 238, 234, 0.06);
	}

	/* The active item is a filled pill, the only light shape in a dark column. */
	.nav a.current {
		color: var(--ink-panel);
		background: var(--accent);
		font-weight: 600;
	}

	.rail-foot {
		margin-top: auto;
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}

	.chain {
		display: flex;
		flex-direction: column;
		gap: 7px;
		padding: var(--space-4);
		border-radius: var(--radius-card);
		background: rgba(233, 238, 234, 0.05);
		border: 1px solid var(--ink-hairline);
		font-size: var(--fs-micro);
		color: var(--ink-fg-muted);
	}

	.chain:hover,
	.chain:focus-visible {
		color: var(--ink-fg-muted);
		border-color: rgba(233, 238, 234, 0.24);
	}

	.chain-head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		color: var(--ink-fg);
		font-size: var(--fs-label);
		font-weight: 600;
		margin-bottom: 2px;
	}

	.chain-row {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-3);
	}

	.chain-row b {
		color: var(--ink-fg);
		font-weight: 600;
	}

	.tone-ok {
		color: var(--accent);
	}
	.tone-warn {
		color: var(--warn);
	}
	.tone-danger {
		color: var(--danger);
	}
	.tone-neutral {
		color: var(--ink-fg-muted);
	}

	.note {
		padding: 0 var(--space-2);
		font-size: 11.5px;
		line-height: 1.5;
		color: var(--ink-fg-muted);
	}

	/* ------------------------------------------------------------------------ the main column */
	.main {
		display: flex;
		flex-direction: column;
		min-width: 0;
		position: relative;
	}

	/* The header floats over whatever the page opens with — on the home page that is the
	   landscape, so the search pill sits on the sky rather than on a bar of its own. */
	.topbar {
		position: absolute;
		top: 0;
		left: 0;
		right: 0;
		z-index: 30;
		display: flex;
		align-items: center;
		gap: var(--space-3);
		height: var(--topbar-h);
		padding: 0 var(--gutter);
		background: var(--bg);
		border-bottom: var(--rule);
	}

	.search-slot {
		flex: 1;
		min-width: 0;
		max-width: 560px;
	}

	.status-slot {
		margin-left: auto;
		flex: none;
	}

	.theme-toggle {
		display: grid;
		place-items: center;
		width: 34px;
		height: 34px;
		flex: none;
		background: var(--surface-solid);
		border: var(--rule);
		border-radius: 50%;
		color: var(--fg-muted);
		box-shadow: var(--shadow-hair);
		cursor: pointer;
	}

	.theme-toggle:hover {
		color: var(--fg);
		border-color: var(--fg-muted);
	}

	/* A caveat, not an alarm: one line of tone-coloured text with a dot, sitting on the hero's
	   top edge. A boxed amber panel here reads as an error dialogue dropped onto the page and
	   breaks the opening composition, so this carries no background, border or shadow. */
	.banner {
		position: absolute;
		top: calc(var(--topbar-h) - var(--space-2));
		left: var(--gutter);
		right: var(--gutter);
		z-index: 25;
		max-width: 1240px;
		display: flex;
		align-items: center;
		gap: var(--space-2);
		height: 26px;
		font-size: var(--fs-data);
		font-weight: 600;
		/* Text on the hero's sky and, deeper in the page, on a card; a shadow the width of a
		   hairline keeps it legible over the lightest part of the landscape without drawing a
		   box around it. */
		text-shadow: 0 1px 0 rgba(255, 255, 255, 0.5);
	}

	.banner.warn {
		color: var(--warn-ink);
	}

	.banner.danger {
		color: var(--danger-ink);
	}

	.banner .dot {
		width: 6px;
		height: 6px;
	}

	:global(:root[data-theme='dark']) .banner {
		text-shadow: 0 1px 2px rgba(0, 0, 0, 0.6);
	}

	.content {
		flex: 1;
		min-width: 0;
		width: 100%;
		max-width: 1480px;
		padding: calc(var(--topbar-h) + var(--banner-h, 0px) + var(--space-2)) var(--gutter)
			var(--space-16);
		display: flex;
		flex-direction: column;
		gap: var(--space-8);
	}

	.content > :global(*) {
		min-width: 0;
	}

	/* ---------------------------------------------------------------------------- the foot */
	.foot {
		border-top: var(--rule);
		padding: var(--space-6) var(--gutter);
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		max-width: 1240px;
		width: 100%;
	}

	.foot-in {
		display: flex;
		align-items: center;
		gap: var(--space-5);
		flex-wrap: wrap;
	}

	.brand.small .mark {
		width: 26px;
		height: 26px;
		border-radius: 9px;
		font-size: 15px;
		background: var(--fg);
		color: var(--bg);
	}

	.brand.small {
		padding: 0;
	}

	.brand.small .name {
		font-size: var(--fs-body);
	}

	.foot-line {
		font-size: var(--fs-data);
		color: var(--fg-muted);
	}

	.foot-links {
		display: flex;
		gap: var(--space-5);
		margin-left: auto;
		font-size: var(--fs-data);
		font-weight: 500;
		color: var(--fg-muted);
	}

	.mainnet {
		border: var(--rule);
		color: var(--fg-muted);
	}

	/* The switch to the other chain: an outlined pill, quieter than the state pill
	   beside it, that becomes a link on hover/focus. */
	.net-switch {
		border: var(--rule);
		color: var(--fg-muted);
		text-decoration: none;
	}

	.net-switch:hover,
	.net-switch:focus-visible {
		color: var(--fg);
		border-color: var(--fg-muted);
	}

	.copy {
		font-size: var(--fs-micro);
		color: var(--fg-muted);
	}

	/* -------------------------------------------------------------------- phone navigation */
	.tabbar {
		position: fixed;
		bottom: 0;
		left: 0;
		right: 0;
		z-index: 40;
		display: flex;
		background: var(--ink-panel);
		color: var(--ink-fg-muted);
		padding: 6px 4px calc(6px + env(safe-area-inset-bottom));
	}

	.tabbar > a,
	.nav-more .more-toggle {
		flex: 1;
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 3px;
		padding: 6px 2px;
		border-radius: var(--radius-control);
		font-size: 10.5px;
		font-weight: 600;
		color: inherit;
	}

	.tabbar a.current,
	.nav-more .more-toggle.current {
		color: var(--accent);
	}

	.nav-more {
		flex: 1;
		min-width: 0;
	}

	.nav-more .more-toggle {
		cursor: pointer;
		border: 0;
		background: none;
		width: 100%;
	}

	.more-links {
		position: absolute;
		bottom: calc(100% + 8px);
		right: 8px;
		width: min(240px, calc(100vw - 16px));
		max-height: calc(100dvh - 96px - env(safe-area-inset-bottom));
		overflow-y: auto;
		overscroll-behavior: contain;
		scrollbar-color: var(--ink-fg-muted) var(--ink-panel);
		scrollbar-gutter: stable;
		scroll-padding-block: 8px;
		padding: 8px;
		border: 1px solid var(--ink-fg-muted);
		border-radius: var(--radius-control);
		background: var(--ink-panel);
		box-shadow: var(--shadow-lift);
	}

	.more-links a {
		display: flex;
		align-items: center;
		gap: 12px;
		min-height: 44px;
		padding: 8px 12px;
		border-radius: var(--radius-control);
		font-size: var(--fs-body);
		color: var(--ink-fg);
	}

	.more-links a:hover {
		background: var(--ink-hairline);
	}
	.nav :focus-visible,
	.tabbar :focus-visible {
		outline-color: var(--accent);
	}

	@media (min-width: 900px) {
		.shell {
			grid-template-columns: var(--sidebar-w) minmax(0, 1fr);
		}

		.tabbar {
			display: none;
		}

		.rail-in {
			position: sticky;
			top: 0;
			height: 100vh;
			height: 100dvh;
			min-height: 0;
		}

		.rail-in > .brand,
		.rail-foot {
			flex: none;
		}

		.nav {
			display: flex;
			flex-direction: column;
			gap: 6px;
			flex: 1;
			min-width: 0;
			min-height: 0;
		}

		.nav ul {
			min-height: 0;
			overflow-y: auto;
			overscroll-behavior: contain;
			scrollbar-width: thin;
			scrollbar-color: var(--ink-fg-muted) transparent;
			scrollbar-gutter: stable;
			scroll-padding-block: 4px;
			padding: 4px;
			margin: -4px;
		}

		.nav li {
			flex: none;
		}
	}

	@media (min-width: 900px) and (max-height: 650px) {
		.rail-in {
			gap: 12px;
			padding-block: 12px;
		}

		.rail-foot .note {
			display: none;
		}
	}

	/* Under 900 px the dark column becomes a dark strip: brand and chain height only, with
	   navigation moved to the thumb at the bottom of the screen. */
	@media (max-width: 899px) {
		.shell {
			--topbar-h: 56px;
		}
		:global(:root[data-density][data-appearance]) .rail-in {
			min-height: 44px;
			padding-block: 0;
		}
		:global(:root[data-density][data-appearance]) .rail .brand {
			min-height: 44px;
			padding-inline: 0;
			gap: 8px;
		}
		:global(:root[data-density][data-appearance]) .rail .mark {
			width: 26px;
			height: 26px;
			font-size: 16px;
		}
		:global(:root[data-density][data-appearance]) .rail .name {
			font-size: 20px;
		}
		:global(:root[data-density][data-appearance]) .rail .sub {
			display: none;
		}
		:global(:root[data-density][data-appearance]) .rail .chain {
			min-height: 44px;
			padding: 0;
		}
		:global(:root[data-density][data-appearance]) .topbar {
			height: var(--topbar-h);
			gap: 6px;
		}
		.theme-toggle,
		.topbar :global(.appearance-trigger) {
			min-width: 44px;
			min-height: 44px;
		}
		.rail-in {
			flex-direction: row;
			align-items: center;
			justify-content: space-between;
			gap: var(--space-3);
			padding: var(--space-3) var(--gutter);
		}

		.nav,
		.note {
			display: none;
		}

		.rail-foot {
			/* Mobile puts the rail in the top row: the switch link must sit beside
			   the chain pill, not stack under it (a stacked pill would grow the
			   header and push page content down on short viewports). */
			display: flex;
			flex-direction: row;
			align-items: center;
			gap: var(--space-2);
			margin: 0;
		}

		.chain {
			flex-direction: row;
			align-items: center;
			gap: var(--space-3);
			padding: 6px var(--space-3);
			background: none;
			border: 0;
		}

		.chain-row,
		.chain-head {
			margin: 0;
		}

		.chain-row:not(:first-of-type) {
			display: none;
		}

		.chain-row {
			gap: 6px;
		}

		.chain-row span {
			display: none;
		}

		.status-slot {
			display: none;
		}

		.content {
			padding-bottom: 96px;
		}

		.foot {
			padding-bottom: 96px;
		}

		.foot-links {
			margin-left: 0;
		}
	}
</style>
