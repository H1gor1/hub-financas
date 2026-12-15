import '../css/app.css';
import { createInertiaApp, router } from '@inertiajs/vue3';

import { followSystemTheme } from './lib/theme';

// O plugin `@inertiajs/vite` injeta o resolver de páginas: `inertia::render("Portfolio/Index", ...)`
// no Rust abre `resources/js/pages/Portfolio/Index.vue` (como o `Inertia::render` do Laravel PHP).
void createInertiaApp({
    progress: {
        delay: 100,
        color: '#696BFF',
        includeCSS: true,
        showSpinner: false,
    },
});

if (typeof window !== 'undefined') followSystemTheme();

if (import.meta.env.DEV && typeof document !== 'undefined') {
    document.addEventListener('laravel:restarted', (event) => {
        event.preventDefault();
        router.reload();
    });
}
