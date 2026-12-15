<script setup lang="ts">
import { valuesHidden } from '@/lib/privacy';
</script>
<template>
    <button
        type="button"
        class="grid size-11 shrink-0 place-items-center rounded-full text-hero-text transition-[opacity,transform] duration-[160ms] hover:opacity-80 active:scale-[0.95] motion-reduce:transform-none"
        :aria-pressed="valuesHidden"
        :aria-label="valuesHidden ? 'Mostrar valores' : 'Ocultar valores'"
        :title="valuesHidden ? 'Mostrar valores' : 'Ocultar valores'"
        @click="valuesHidden = !valuesHidden"
    >
        <svg
            v-if="valuesHidden"
            viewBox="0 0 24 24"
            class="size-[22px]"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            <path
                d="M3 3l18 18M10.6 5.1A9.8 9.8 0 0 1 12 5c5.5 0 9 5.5 9 7a11 11 0 0 1-2.6 3.4M6.6 6.6C4.4 8 3 10.6 3 12c0 1.5 3.5 7 9 7a9 9 0 0 0 4.2-1M9.9 9.9a3 3 0 0 0 4.2 4.2"
            />
        </svg>
        <svg
            v-else
            viewBox="0 0 24 24"
            class="size-[22px]"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            <path d="M3 12c0-1.5 3.5-7 9-7s9 5.5 9 7-3.5 7-9 7-9-5.5-9-7Z" />
            <circle cx="12" cy="12" r="3" />
        </svg>
    </button>
</template>
