<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { resolveAvatar } from '@/lib/avatar';
import Initials from './Initials.vue';

const props = defineProps<{
    name: string;
    logoUrl?: string | null;
    assetClass?: string | null;
    alt?: string;
}>();

const failed = ref(false);
watch(
    () => props.logoUrl,
    () => {
        failed.value = false;
    },
);

const avatar = computed(() =>
    resolveAvatar({
        name: props.name,
        logoUrl: props.logoUrl,
        assetClass: props.assetClass,
        alt: props.alt,
        failed: failed.value,
    }),
);
</script>
<template>
    <span v-if="avatar.kind === 'logo'" class="asset-avatar">
        <img
            :src="avatar.src"
            :alt="avatar.alt"
            loading="lazy"
            decoding="async"
            class="asset-avatar-img"
            @error="failed = true"
        />
    </span>
    <span
        v-else-if="avatar.kind === 'icon'"
        class="asset-avatar asset-avatar-icon"
        :class="avatar.icon === 'cdi_box' ? 'asset-avatar-cdi' : 'asset-avatar-fixed'"
        aria-hidden="true"
    >
        <svg
            v-if="avatar.icon === 'fixed_income'"
            viewBox="0 0 24 24"
            width="20"
            height="20"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
        >
            <path d="M3 10h18" />
            <path d="M4 10 12 4l8 6" />
            <path d="M6 10v8M10 10v8M14 10v8M18 10v8" />
            <path d="M3 18h18" />
        </svg>
        <svg
            v-else
            viewBox="0 0 24 24"
            width="20"
            height="20"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
        >
            <rect x="4" y="6" width="16" height="12" rx="3" />
            <circle cx="12" cy="12" r="2.5" />
            <path d="M8 6V5a4 4 0 0 1 8 0v1" />
        </svg>
    </span>
    <Initials v-else :name="avatar.name" />
</template>
