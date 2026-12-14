<script setup lang="ts">
// Moldura de todas as páginas (docs/design.md §3–§5): topo preto de borda a borda nos dois temas,
// conteúdo em `min(87%, 1220px)` sobre o fundo do tema.
import { Link, usePage } from '@inertiajs/vue3';
import { computed } from 'vue';

import BrandMark from '@/components/BrandMark.vue';
import { valuesHidden } from '@/lib/privacy';
import { theme, toggleTheme } from '@/lib/theme';

defineProps<{ title: string }>();

const links = [
    { href: '/portfolio', label: 'Carteira' },
    { href: '/accounts', label: 'Contas' },
    { href: '/assets', label: 'Ativos' },
    { href: '/transactions', label: 'Lançamentos' },
    { href: '/imports', label: 'Importar' },
];

const page = usePage();
const isActive = (href: string) =>
    page.url === href || page.url.startsWith(`${href}/`) || page.url.startsWith(`${href}?`);
const dark = computed(() => theme.value === 'dark');
</script>

<template>
    <div class="flex min-h-screen flex-col">
        <header class="bg-hero text-hero-text">
            <div
                class="container-page grid grid-cols-[1fr_auto] items-center gap-y-3 border-b border-hero-divider py-4 min-[801px]:h-[88px] min-[801px]:grid-cols-[1fr_auto_1fr] min-[801px]:py-0"
            >
                <Link
                    href="/portfolio"
                    class="col-start-1 row-start-1 flex items-center gap-2"
                    aria-label="Patrimônio — início"
                >
                    <BrandMark class="h-[33px] w-[34px] max-[800px]:h-[25px] max-[800px]:w-[26px]" />
                    <span class="text-[29px] font-[680] tracking-[-1.5px] max-[800px]:text-[25px]">Patrimônio</span>
                </Link>

                <nav
                    aria-label="Navegação principal"
                    class="col-span-2 col-start-1 row-start-2 -mx-1 flex gap-1 overflow-x-auto [scrollbar-width:none] min-[801px]:col-span-1 min-[801px]:col-start-2 min-[801px]:row-start-1"
                >
                    <Link
                        v-for="link in links"
                        :key="link.href"
                        :href="link.href"
                        :aria-current="isActive(link.href) ? 'page' : undefined"
                        class="flex h-[41px] shrink-0 items-center rounded-[99px] px-[19px] text-[15px] font-[510] transition-opacity duration-[180ms] hover:opacity-75 max-[800px]:text-[14px] max-[380px]:px-[6px] max-[380px]:text-[13px]"
                        :class="isActive(link.href) ? 'bg-hero-control text-hero-text' : 'text-hero-nav'"
                    >
                        {{ link.label }}
                    </Link>
                </nav>

                <div class="col-start-2 row-start-1 flex items-center justify-end gap-[14px] min-[801px]:col-start-3">
                    <button
                        type="button"
                        class="grid size-11 place-items-center rounded-full bg-hero-control text-hero-text transition-opacity duration-[180ms] hover:opacity-75 max-[800px]:size-[38px]"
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
                    <button
                        type="button"
                        class="grid size-11 place-items-center rounded-full bg-hero-control text-hero-text transition-opacity duration-[180ms] hover:opacity-75 max-[800px]:size-[38px]"
                        aria-label="Modo escuro"
                        :aria-pressed="dark"
                        title="Modo escuro"
                        @click="toggleTheme"
                    >
                        <!-- Lua no claro, sol no escuro (§1). -->
                        <svg
                            v-if="dark"
                            viewBox="0 0 24 24"
                            class="size-[22px]"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1.8"
                            stroke-linecap="round"
                            aria-hidden="true"
                        >
                            <circle cx="12" cy="12" r="4" />
                            <path
                                d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"
                            />
                        </svg>
                        <svg
                            v-else
                            viewBox="0 0 24 24"
                            class="size-[22px]"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1.8"
                            stroke-linejoin="round"
                            aria-hidden="true"
                        >
                            <path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5Z" />
                        </svg>
                    </button>
                </div>
            </div>

            <div class="container-page pt-[38px] pb-[40px] max-[800px]:pt-[28px] max-[800px]:pb-[32px]">
                <h1 class="text-[clamp(32px,4vw,48px)] leading-[1.1] font-[520] tracking-[-0.04em]">{{ title }}</h1>
                <slot name="summary" />
            </div>
        </header>

        <main class="container-page flex-1 py-12 max-[800px]:py-8">
            <slot />
        </main>

        <footer class="container-page pb-8 text-[14px] text-footer">
            Patrimônio · uso pessoal. Nada aqui é recomendação de investimento.
        </footer>
    </div>
</template>
