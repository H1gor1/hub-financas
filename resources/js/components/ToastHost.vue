<script setup lang="ts">
import { usePage } from '@inertiajs/vue3';
import { watch } from 'vue';

import { dismissToast, notify, toasts } from '@/lib/toast';

const page = usePage();

watch(
    () => [page.flash.quotes_refresh, page.props.status] as const,
    ([quotesMessage, status]) => {
        if (typeof quotesMessage === 'string' && quotesMessage) notify(quotesMessage, 'info');
        if (typeof status === 'string' && status) notify(status, 'success');
    },
    { immediate: true },
);
</script>

<template>
    <div
        aria-live="polite"
        aria-atomic="true"
        class="toast-host pointer-events-none fixed inset-x-0 bottom-5 z-50 flex flex-col items-center gap-2 px-4"
    >
        <TransitionGroup name="toast">
            <div
                v-for="item in toasts"
                :key="item.id"
                role="status"
                class="pointer-events-auto flex max-w-[min(92vw,420px)] items-center gap-3 rounded-full px-5 py-3 text-sm font-medium shadow-lg"
                :class="item.tone === 'error' ? 'bg-negative text-white' : 'bg-action text-action-text'"
            >
                <svg
                    v-if="item.tone === 'success'"
                    width="16"
                    height="16"
                    viewBox="0 0 20 20"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="2.2"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                    class="success-mark shrink-0"
                    aria-hidden="true"
                >
                    <path d="m4.5 10.5 3.5 3.5 7.5-8" />
                </svg>
                <span class="min-w-0 leading-snug">{{ item.message }}</span>
                <button
                    type="button"
                    class="-mr-1.5 grid size-11 shrink-0 place-items-center rounded-full opacity-75 transition-opacity hover:opacity-100"
                    aria-label="Fechar aviso"
                    @click="dismissToast(item.id)"
                >
                    <svg
                        width="14"
                        height="14"
                        viewBox="0 0 20 20"
                        stroke="currentColor"
                        stroke-width="2"
                        aria-hidden="true"
                    >
                        <path d="m5 5 10 10M15 5 5 15" />
                    </svg>
                </button>
            </div>
        </TransitionGroup>
    </div>
</template>
