<script setup lang="ts">
defineProps<{ chart: boolean }>();
</script>

<template>
    <div role="status" class="pointer-events-none absolute inset-0 z-10 min-h-fit bg-canvas py-8">
        <span class="sr-only">Carregando página…</span>
        <div class="single-list motion-safe:animate-pulse" aria-hidden="true">
            <svg
                v-if="chart"
                viewBox="0 0 340 128"
                class="mb-6 h-36 w-full rounded-3xl bg-control"
                preserveAspectRatio="none"
            >
                <path
                    d="M10 104 49 89 82 95 126 56 157 70 215 40 239 53 279 22 330 26"
                    stroke="var(--secondary)"
                    opacity=".4"
                    fill="none"
                    stroke-width="3"
                />
            </svg>
            <div class="mb-5 h-7 w-44 rounded-full bg-control"></div>
            <div v-for="n in 4" :key="n" class="row record">
                <div class="size-11 rounded-full bg-control"></div>
                <div class="flex-1 space-y-2">
                    <div class="h-4 w-2/3 rounded-full bg-control"></div>
                    <div class="h-3 w-1/3 rounded-full bg-control"></div>
                </div>
                <div class="h-5 w-1/4 rounded-full bg-control"></div>
            </div>
        </div>
    </div>
</template>
