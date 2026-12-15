import { readonly, ref } from 'vue';

export type ToastTone = 'success' | 'info' | 'error';

export interface ToastItem {
    id: number;
    message: string;
    tone: ToastTone;
}

const DEFAULT_DURATION_MS = 3500;

let nextId = 1;
const items = ref<ToastItem[]>([]);
const timers = new Map<number, ReturnType<typeof setTimeout>>();

export const toasts = readonly(items);

export function dismissToast(id: number): void {
    const timer = timers.get(id);
    if (timer) {
        clearTimeout(timer);
        timers.delete(id);
    }
    items.value = items.value.filter((item) => item.id !== id);
}

export function notify(message: string, tone: ToastTone = 'success', durationMs = DEFAULT_DURATION_MS): number {
    const text = message.trim();
    if (!text) return 0;

    // Evita empilhar avisos idênticos consecutivos.
    const existing = items.value.find((item) => item.message === text && item.tone === tone);
    if (existing) {
        dismissToast(existing.id);
    }

    const id = nextId++;
    items.value = [...items.value.slice(-2), { id, message: text, tone }];

    if (durationMs > 0) {
        timers.set(
            id,
            setTimeout(() => dismissToast(id), durationMs),
        );
    }
    return id;
}

export function clearToasts(): void {
    for (const timer of timers.values()) clearTimeout(timer);
    timers.clear();
    items.value = [];
}
