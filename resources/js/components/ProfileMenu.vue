<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';

import { computeInitials } from '@/lib/initials';
import { portalLinks, type Profile } from '@/lib/navigation';

const props = defineProps<{ user: Profile | null; portal: string | null }>();

const open = ref(false);
const root = ref<HTMLElement>();
const trigger = ref<HTMLButtonElement>();
const name = computed(() => props.user?.name ?? 'Você');
const initials = computed(() => computeInitials(name.value) || '?');
const links = computed(() => portalLinks(props.portal));

function close(returnFocus = false) {
    open.value = false;
    if (returnFocus) trigger.value?.focus();
}
function onPointer(event: PointerEvent) {
    if (!root.value?.contains(event.target as Node)) close();
}
// Painel de divulgação, não `role=menu`: sem setas, o Tab percorre os links e, ao sair, fecha.
function onFocusOut(event: FocusEvent) {
    if (open.value && !root.value?.contains(event.relatedTarget as Node | null)) close();
}
function onKey(event: KeyboardEvent) {
    if (event.key === 'Escape') close(true);
}
watch(open, (value) => {
    if (value) {
        document.addEventListener('pointerdown', onPointer);
        document.addEventListener('keydown', onKey);
    } else {
        document.removeEventListener('pointerdown', onPointer);
        document.removeEventListener('keydown', onKey);
    }
});
onBeforeUnmount(() => close());
</script>

<template>
    <div ref="root" class="relative" @focusout="onFocusOut">
        <button
            ref="trigger"
            type="button"
            class="grid size-11 place-items-center rounded-full bg-hero-control transition-[opacity,transform] duration-[160ms] hover:opacity-80 active:scale-[0.95]"
            aria-controls="profile-menu"
            :aria-expanded="open"
            :aria-label="`Perfil de ${name}`"
            @click="open = !open"
        >
            <span
                class="grid size-[34px] place-items-center rounded-full bg-avatar text-[13px] font-[650] tracking-[-0.3px] text-avatar-text"
                aria-hidden="true"
                >{{ initials }}</span
            >
        </button>

        <Transition name="pop">
            <div v-if="open" id="profile-menu" class="profile-menu">
                <div class="px-4 pt-4 pb-3">
                    <p class="truncate text-[15px] font-[600]">{{ name }}</p>
                    <p v-if="user?.email" class="truncate text-[13px] text-secondary">{{ user.email }}</p>
                    <p v-else-if="user && user.login !== name" class="truncate text-[13px] text-secondary">
                        {{ user.login }}
                    </p>
                </div>
                <div class="border-t border-divider p-1.5">
                    <template v-if="links">
                        <a :href="links.security" class="profile-item">
                            <svg
                                viewBox="0 0 24 24"
                                class="size-5"
                                fill="none"
                                stroke="currentColor"
                                stroke-width="1.8"
                                stroke-linecap="round"
                                stroke-linejoin="round"
                                aria-hidden="true"
                            >
                                <path d="M12 3.5 19 6v5.5c0 4.3-3 7.7-7 9-4-1.3-7-4.7-7-9V6Z" />
                                <path d="m9 12 2 2 4-4" />
                            </svg>
                            Segurança e 2FA
                        </a>
                        <a :href="links.logout" class="profile-item text-negative">
                            <svg
                                viewBox="0 0 24 24"
                                class="size-5"
                                fill="none"
                                stroke="currentColor"
                                stroke-width="1.8"
                                stroke-linecap="round"
                                stroke-linejoin="round"
                                aria-hidden="true"
                            >
                                <path
                                    d="M14 4.5H6.5a1 1 0 0 0-1 1v13a1 1 0 0 0 1 1H14M10.5 12h10M17 8.5l3.5 3.5-3.5 3.5"
                                />
                            </svg>
                            Sair
                        </a>
                    </template>
                    <p v-else class="px-3 py-2.5 text-[13px] text-secondary">
                        O login é feito pelo Authelia. Defina AUTH_PORTAL_URL para ver os links de sair e segurança.
                    </p>
                </div>
            </div>
        </Transition>
    </div>
</template>
