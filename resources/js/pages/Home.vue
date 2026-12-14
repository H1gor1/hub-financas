<script setup lang="ts">
// Página temporária do spike da fase 1: prova que o Rust renderiza um componente Vue via Inertia.
defineProps<{
    laravelVersion: string;
}>();
</script>

<template>
    <main class="mx-auto max-w-3xl px-6 py-12">
        <h1 class="text-xl font-semibold">Patrimônio</h1>
        <p class="mt-2 text-sm text-neutral-600">Laravel for Rust {{ laravelVersion }} com Inertia + Vue.</p>
    </main>
</template>
