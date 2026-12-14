<script setup lang="ts">
import { Link } from '@inertiajs/vue3';

defineProps<{ title: string }>();

const links = [
    { href: '/accounts', label: 'Contas' },
    { href: '/assets', label: 'Ativos' },
    { href: '/transactions', label: 'Lançamentos' },
    { href: '/imports', label: 'Importar' },
];
</script>

<template>
    <div class="min-h-screen md:grid md:grid-cols-[13rem_1fr]">
        <nav class="hidden border-r border-line px-4 py-6 md:block">
            <p class="mb-6 text-sm font-semibold">Patrimônio</p>
            <ul class="space-y-1 text-sm">
                <li v-for="link in links" :key="link.href">
                    <Link
                        :href="link.href"
                        class="block rounded px-2 py-1 text-muted hover:bg-surface-muted hover:text-text"
                    >
                        {{ link.label }}
                    </Link>
                </li>
            </ul>
        </nav>

        <main class="px-4 pt-6 pb-20 md:px-8 md:pb-8">
            <h1 class="mb-6 text-lg font-semibold">{{ title }}</h1>
            <slot />
        </main>

        <!-- No celular a navegação fica embaixo, ao alcance do polegar -->
        <nav class="fixed inset-x-0 bottom-0 flex border-t border-line bg-surface md:hidden">
            <Link
                v-for="link in links"
                :key="link.href"
                :href="link.href"
                class="flex-1 py-3 text-center text-xs text-muted"
            >
                {{ link.label }}
            </Link>
        </nav>
    </div>
</template>
