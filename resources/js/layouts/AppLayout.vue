<script setup lang="ts">
// Moldura de todas as páginas (docs/design.md §3–§5): menu lateral preto (gaveta no celular),
// topo preto nos dois temas e conteúdo em `min(87%, 1220px)` sobre o fundo do tema.
import { Link, router, usePage } from '@inertiajs/vue3';
import { nextTick, computed, onBeforeUnmount, onMounted, ref } from 'vue';

import { reducedMotion, shake, staggerDelay } from '@/lib/motion';
import { useRecordFeedback } from '@/lib/record-feedback';
import PageSkeleton from '@/components/PageSkeleton.vue';
import BrandMark from '@/components/BrandMark.vue';
import PrivacyToggle from '@/components/PrivacyToggle.vue';
import ProfileMenu from '@/components/ProfileMenu.vue';
import SideNav from '@/components/SideNav.vue';
import ToastHost from '@/components/ToastHost.vue';
import { activeHref, type Profile } from '@/lib/navigation';
import { sidebarCollapsed, toggleSidebar } from '@/lib/sidebar';
import { theme, toggleTheme } from '@/lib/theme';

defineProps<{ title: string }>();

const page = usePage<{ user: Profile | null; auth_portal: string | null }>();
const dark = computed(() => theme.value === 'dark');

const drawer = ref<HTMLDialogElement>();
function openDrawer() {
    drawer.value?.showModal();
}
function closeDrawer() {
    drawer.value?.close();
}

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
const active = computed(() => activeHref(pending.value || page.url));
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
    closeDrawer();
    clearTimeout(timer);
    stopError?.();
    stopStart?.();
    stopFinish?.();
});
</script>

<template>
    <div class="app-shell" :class="{ 'sidebar-collapsed': sidebarCollapsed }">
        <aside class="sidebar" aria-label="Menu">
            <div class="flex h-[72px] shrink-0 items-center gap-2 px-5">
                <Link
                    prefetch
                    :cache-for="3000"
                    href="/"
                    class="flex min-w-0 items-center gap-2"
                    aria-label="Patrimônio — início"
                >
                    <BrandMark class="h-[27px] w-[28px] shrink-0" />
                    <span class="side-label text-[23px] font-[680] tracking-[-1.2px]">Patrimônio</span>
                </Link>
            </div>
            <SideNav :active="active" :collapsed="sidebarCollapsed" class="flex-1 overflow-y-auto" />
            <button
                type="button"
                class="side-link mx-3 mb-4"
                :aria-pressed="sidebarCollapsed"
                :aria-label="sidebarCollapsed ? 'Expandir menu' : 'Recolher menu'"
                :title="sidebarCollapsed ? 'Expandir menu' : 'Recolher menu'"
                @click="toggleSidebar"
            >
                <svg
                    viewBox="0 0 24 24"
                    class="size-[21px] shrink-0 transition-transform duration-[230ms]"
                    :class="{ 'rotate-180': sidebarCollapsed }"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.8"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                    aria-hidden="true"
                >
                    <path d="M4.5 4.5v15M15 7.5 10.5 12l4.5 4.5" />
                </svg>
                <span class="side-label">Recolher menu</span>
            </button>
        </aside>

        <dialog ref="drawer" class="drawer" aria-label="Menu" @click.self="closeDrawer">
            <div class="flex h-16 shrink-0 items-center justify-between gap-2 pr-3 pl-5">
                <span class="flex items-center gap-2">
                    <BrandMark class="h-[25px] w-[26px]" />
                    <span class="text-[23px] font-[680] tracking-[-1.2px]">Patrimônio</span>
                </span>
                <button
                    type="button"
                    class="grid size-11 place-items-center rounded-full bg-hero-control"
                    aria-label="Fechar menu"
                    @click="closeDrawer"
                >
                    <svg
                        width="18"
                        height="18"
                        viewBox="0 0 20 20"
                        stroke="currentColor"
                        stroke-width="1.8"
                        aria-hidden="true"
                    >
                        <path d="m4 4 12 12M16 4 4 16" />
                    </svg>
                </button>
            </div>
            <SideNav :active="active" class="flex-1 overflow-y-auto" @navigate="closeDrawer" />
        </dialog>

        <div
            class="flex min-h-screen min-w-0 flex-col"
            @click.capture="focusTrigger"
            @invalid.capture="shake($event.target)"
        >
            <header class="bg-hero text-hero-text">
                <div
                    class="container-page flex h-[72px] items-center gap-3 border-b border-hero-divider max-[1023px]:h-16"
                >
                    <button
                        type="button"
                        class="-ml-2 grid size-11 place-items-center rounded-full transition-[opacity,transform] duration-[160ms] hover:bg-hero-control active:scale-[0.95] min-[1024px]:hidden"
                        aria-label="Abrir menu"
                        aria-haspopup="dialog"
                        @click="openDrawer"
                    >
                        <svg
                            viewBox="0 0 24 24"
                            class="size-6"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1.8"
                            stroke-linecap="round"
                            aria-hidden="true"
                        >
                            <path d="M4 7h16M4 12h16M4 17h10" />
                        </svg>
                    </button>
                    <Link
                        prefetch
                        :cache-for="3000"
                        href="/"
                        class="flex w-fit items-center gap-2 min-[1024px]:hidden"
                        aria-label="Patrimônio — início"
                    >
                        <BrandMark class="h-[25px] w-[26px]" />
                        <span class="text-[23px] font-[680] tracking-[-1.2px] max-[360px]:sr-only">Patrimônio</span>
                    </Link>

                    <div class="ml-auto flex items-center gap-2.5">
                        <button
                            type="button"
                            class="grid size-11 place-items-center rounded-full bg-hero-control text-hero-text transition-[opacity,transform] duration-[160ms] hover:opacity-80 active:scale-[0.95]"
                            :aria-label="dark ? 'Usar tema claro' : 'Usar tema escuro'"
                            :aria-pressed="dark"
                            :title="dark ? 'Usar tema claro' : 'Usar tema escuro'"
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
                        <ProfileMenu :user="page.props.user ?? null" :portal="page.props.auth_portal ?? null" />
                    </div>
                </div>

                <div v-if="$slots.summary" class="container-page">
                    <h1 class="sr-only">{{ title }}</h1>
                    <slot name="summary" />
                </div>
                <div v-else class="container-page flex items-center justify-between gap-4 py-9">
                    <h1 class="text-[clamp(30px,4vw,48px)] leading-[1.1] font-[520] tracking-[-0.04em]">{{ title }}</h1>
                    <PrivacyToggle class="bg-hero-control" />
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
        </div>

        <ToastHost />
    </div>
</template>
