type Mode = 'dark' | 'light';
/** The explorer has one style, Kadia's house style (kadia.css); the attribute scopes its rules. */
export type Appearance = 'kadia';
export type Density = 'standard' | 'compact';

const KEY = 'xp-theme';

let current = $state<Mode>('light');
let currentDensity = $state<Density>('compact');

function apply(m: Mode) {
	current = m;
	document.documentElement.dataset.theme = m;
}

function systemMode(): Mode {
	try {
		return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
	} catch {
		return 'light';
	}
}

export const theme = {
	get current() {
		return current;
	},
	init() {
		let saved: string | null = null;
		try {
			saved = localStorage.getItem(KEY);
		} catch {
			// localStorage may be unavailable (private mode, disabled storage)
		}
		// The system preference decides unless the toggle has been used. The no-flash script in
		// app.html applies the same rule before first paint; the two must stay in step.
		apply(saved === 'light' || saved === 'dark' ? saved : systemMode());
	},
	toggle() {
		const m: Mode = current === 'dark' ? 'light' : 'dark';
		apply(m);
		try {
			localStorage.setItem(KEY, m);
		} catch {
			// ignore persistence failures
		}
	}
};

export const appearance = {
	get current(): Appearance {
		return 'kadia';
	},
	init() {
		// Visitors who chose one of the earlier styles see Kadia's; their saved choice is unused.
		document.documentElement.dataset.appearance = 'kadia';
	}
};

export const density = {
	get current() {
		return currentDensity;
	},
	init() {
		let saved: string | null = null;
		try {
			saved = localStorage.getItem('xp-density');
		} catch {
			// Compact density remains available without browser storage.
		}
		currentDensity = saved === 'standard' ? 'standard' : 'compact';
		document.documentElement.dataset.density = currentDensity;
	},
	set(value: Density) {
		currentDensity = value === 'standard' ? 'standard' : 'compact';
		document.documentElement.dataset.density = currentDensity;
		try {
			localStorage.setItem('xp-density', currentDensity);
		} catch {
			// The current session can still use the selected density.
		}
	}
};
