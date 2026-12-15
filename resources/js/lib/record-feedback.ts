import { router } from '@inertiajs/vue3';
import { nextTick, onBeforeUnmount, onMounted } from 'vue';
import { reducedMotion } from './motion';

function records() {
    return [...document.querySelectorAll<HTMLElement>('main [data-record]')];
}

function reveal(row: HTMLElement) {
    if (!row.isConnected) return;
    row.scrollIntoView({ block: 'nearest', behavior: reducedMotion() ? 'instant' : 'smooth' });
    row.classList.add('changed-record');
    setTimeout(() => row.classList.remove('changed-record'), 1100);
}

export function useRecordFeedback() {
    let before: Set<string | undefined> | undefined;
    let path = '';
    let stopStart: (() => void) | undefined;
    let stopSuccess: (() => void) | undefined;
    onMounted(() => {
        stopStart = router.on('start', ({ detail: { visit } }) => {
            if (visit.prefetch || visit.async) return;
            before = undefined;
            if (!['post', 'patch', 'put'].includes(visit.method)) return;
            path = visit.url.pathname;
            before = new Set(records().map((row) => row.dataset.record));
        });
        stopSuccess = router.on('success', () => {
            const previous = before;
            if (!previous) return;
            before = undefined;
            void nextTick(() => {
                const rows = records();
                const changed =
                    rows.find((row) => !previous.has(row.dataset.record)) ??
                    rows.find((row) => row.dataset.record === path || row.dataset.record + '/balance' === path);
                if (!changed) return;
                const panel = document.querySelector('dialog[open]');
                if (panel) panel.addEventListener('close', () => reveal(changed), { once: true });
                else reveal(changed);
            });
        });
    });
    onBeforeUnmount(() => {
        stopStart?.();
        stopSuccess?.();
    });
}
