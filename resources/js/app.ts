import '../css/app.css';
import { createInertiaApp, router } from '@inertiajs/vue3';

// O plugin `@inertiajs/vite` injeta o resolver de páginas: `inertia::render("Home", ...)`
// no Rust abre `resources/js/pages/Home.vue` (como o `Inertia::render` do Laravel PHP).
void createInertiaApp({
    progress: {
        color: '#0f766e',
    },
});

if (import.meta.env.DEV && typeof document !== 'undefined') {
    document.addEventListener('laravel:restarted', (event) => {
        event.preventDefault();
        router.reload();
    });
}
