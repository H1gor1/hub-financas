<script setup lang="ts">
// Moldura de todas as páginas (docs/design.md §3–§5): topo preto de borda a borda nos dois temas,
// conteúdo em `min(87%, 1220px)` sobre o fundo do tema.
import { Link, router, usePage } from '@inertiajs/vue3';
import { nextTick, computed, onBeforeUnmount, onMounted, ref } from 'vue';

import { reducedMotion, shake, staggerDelay } from '@/lib/motion';
import { useRecordFeedback } from '@/lib/record-feedback';
import PageSkeleton from '@/components/PageSkeleton.vue';
import BrandMark from '@/components/BrandMark.vue';
import MoreMenu from '@/components/MoreMenu.vue';
import PrivacyToggle from '@/components/PrivacyToggle.vue';
import ToastHost from '@/components/ToastHost.vue';
import { theme, toggleTheme } from '@/lib/theme';

defineProps<{ title: string }>();

const links = [
    { href: '/', label: 'Visão geral' },
    { href: '/portfolio', label: 'Investimentos' },
    { href: '/transactions', label: 'Transações' },
    { href: '/statements', label: 'Extratos' },
    { href: '/meal-cards', label: 'Cartão alimentação', short: 'Cartão' },
];

const page = usePage();
const isActive = (href: string) =>
    page.url === href || page.url.startsWith(`${href}/`) || page.url.startsWith(`${href}?`);
const dark = computed(() => theme.value === 'dark');

useRecordFeedback();
// No Safari, tocar no botão pode deixar o foco no campo anterior.
function focusTrigger(event: MouseEvent) {
    if (!(event.target instanceof Element)) return;
    const button = event.target.closest<HTMLButtonElement>(
        'button.record,button[aria-haspopup=dialog],button.primary-action',
    );
    if (button && button !== document.activeElement) button.focus({ preventScroll: true });
}
const main = ref<HTMLElement>();
const pending = ref('');
const skeleton = ref(false);
let timer: ReturnType<typeof setTimeout>;
const navigating = ref(false);
let stopError: (() => void) | undefined;
let stopStart: (() => void) | undefined;
let stopFinish: (() => void) | undefined;
onMounted(() => {
    if (!reducedMotion()) {
        const rows = main.value?.querySelectorAll<HTMLElement>('.record, [data-stagger]');
        for (const [index, row] of (rows ?? []).entries()) {
            const delay = staggerDelay(index);
            if (delay === null || !row.animate) break;
            row.animate(
                [
                    { opacity: 0, transform: 'translateY(8px)' },
                    { opacity: 1, transform: 'none' },
                ],
                {
                    delay,
                    duration: 180,
                    easing: 'ease-out',
                    fill: 'backwards',
                },
            );
        }
    }
    stopError = router.on('error', () => {
        void nextTick(() => {
            const scope = document.querySelector('dialog[open]') ?? main.value;
            shake(scope?.querySelector('form, [role=alert]') ?? null);
        });
    });
    stopStart = router.on('start', ({ detail: { visit } }) => {
        if (visit.method !== 'get') {
            router.flushAll();
            return;
        }
        if (visit.prefetch || visit.async) return;
        navigating.value = true;
        pending.value = visit.url.pathname;
        clearTimeout(timer);
        timer = setTimeout(() => {
            skeleton.value = true;
        }, 400);
    });
    stopFinish = router.on('finish', ({ detail: { visit } }) => {
        if (visit.prefetch || visit.async || visit.url.pathname !== pending.value) return;
        clearTimeout(timer);
        skeleton.value = false;
        pending.value = '';
        navigating.value = false;
    });
});
onBeforeUnmount(() => {
    clearTimeout(timer);
    stopError?.();
    stopStart?.();
    stopFinish?.();
});
</script>

<template>
    <div class="flex min-h-screen flex-col" @click.capture="focusTrigger" @invalid.capture="shake($event.target)">
        <header class="bg-hero text-hero-text">
            <div
                class="container-page grid grid-cols-[1fr_auto] items-center gap-y-3 border-b border-hero-divider py-4 min-[801px]:h-[88px] min-[801px]:grid-cols-[1fr_auto_1fr] min-[801px]:py-0"
            >
                <Link
                    prefetch
                    :cache-for="3000"
                    href="/"
                    class="col-start-1 row-start-1 flex w-fit items-center gap-2"
                    aria-label="Patrimônio — início"
                >
                    <BrandMark class="h-[33px] w-[34px] max-[800px]:h-[25px] max-[800px]:w-[26px]" />
                    <span class="text-[29px] font-[680] tracking-[-1.5px] max-[800px]:text-[25px]">Patrimônio</span>
                </Link>

                <nav
                    aria-label="Navegação principal"
                    class="snap-strip col-span-2 col-start-1 row-start-2 flex gap-1 max-[800px]:justify-between max-[800px]:gap-0 min-[801px]:col-span-1 min-[801px]:col-start-2 min-[801px]:row-start-1"
                >
                    <Link
                        prefetch
                        :cache-for="3000"
                        v-for="link in links"
                        :key="link.href"
                        :href="link.href"
                        :aria-label="link.label"
                        :aria-current="isActive(link.href) ? 'page' : undefined"
                        class="flex h-[44px] shrink-0 items-center rounded-[99px] px-[19px] text-[15px] font-[510] transition-[opacity,transform,background-color] duration-[160ms] hover:opacity-80 active:scale-[0.97] max-[1000px]:px-3 max-[1000px]:text-[14px] max-[440px]:px-[6px] max-[440px]:text-[13px] max-[360px]:px-[3px] max-[360px]:text-[12px]"
                        :class="
                            (pending ? pending === link.href : isActive(link.href))
                                ? 'bg-hero-control text-hero-text'
                                : 'text-hero-nav'
                        "
                    >
                        <template v-if="link.short"
                            ><span class="max-[1000px]:hidden">{{ link.label }}</span
                            ><span class="min-[1001px]:hidden">{{ link.short }}</span></template
                        >
                        <template v-else>{{ link.label }}</template>
                    </Link>
                </nav>

                <div class="col-start-2 row-start-1 flex items-center justify-end gap-[14px] min-[801px]:col-start-3">
                    <PrivacyToggle v-if="!$slots.summary" class="bg-hero-control" />
                    <button
                        type="button"
                        class="grid size-11 place-items-center rounded-full bg-hero-control text-hero-text transition-[opacity,transform] duration-[160ms] hover:opacity-80 active:scale-[0.95]"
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

            <div v-if="$slots.summary" class="container-page">
                <h1 class="sr-only">{{ title }}</h1>
                <slot name="summary" />
            </div>
            <div v-else class="container-page flex items-center justify-between gap-4 py-9">
                <h1 class="text-[clamp(30px,4vw,48px)] leading-[1.1] font-[520] tracking-[-0.04em]">{{ title }}</h1>
                <MoreMenu />
            </div>
        </header>

        <main
            ref="main"
            class="container-page relative flex-1 py-12 transition-opacity duration-150 max-[800px]:py-8"
            @pointerdown="skeleton = false"
            @focusin="skeleton = false"
            :aria-busy="navigating || undefined"
        >
            <slot />
            <PageSkeleton v-if="skeleton" :chart="pending === '/'" />
        </main>

        <footer class="container-page pb-8 text-[14px] text-footer">
            Patrimônio · uso pessoal. Nada aqui é recomendação de investimento.
        </footer>

        <ToastHost />
    </div>
</template>
