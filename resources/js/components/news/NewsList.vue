<script setup lang="ts">
import AssetAvatar from '@/components/AssetAvatar.vue';
import { newsDate, type NewsCard } from '@/lib/news';

export interface NewsAsset {
    id: number;
    symbol: string;
    name: string;
    class: string;
    logo_url: string | null;
}

defineProps<{ items: NewsCard[]; assets?: Record<number, NewsAsset>; compact?: boolean }>();
</script>
<template>
    <ul class="grid gap-3">
        <li v-for="item in items" :key="item.id">
            <a
                :href="item.url"
                target="_blank"
                rel="noopener noreferrer nofollow"
                class="news-card group block rounded-2xl border border-divider p-4 transition hover:bg-control active:scale-[.99]"
            >
                <span class="mb-2 flex items-center gap-2 text-xs text-secondary">
                    <AssetAvatar
                        v-if="assets && item.asset_id && assets[item.asset_id]"
                        class="size-6!"
                        :name="assets[item.asset_id].symbol"
                        :logo-url="assets[item.asset_id].logo_url"
                        :asset-class="assets[item.asset_id].class"
                    />
                    <strong v-if="assets && item.asset_id && assets[item.asset_id]" class="text-ink">{{
                        assets[item.asset_id].symbol
                    }}</strong>
                    <span class="min-w-0 truncate">{{ item.host }}</span>
                    <span v-if="item.kind === 'source'" class="ml-auto shrink-0 rounded-full bg-control px-2 py-0.5"
                        >RI</span
                    >
                </span>
                <strong class="block leading-snug group-hover:underline">{{ item.title }}</strong>
                <small class="mt-1 block text-xs text-secondary">{{ newsDate(item) }}</small>
                <p v-if="item.summary && !compact" class="mt-2 text-sm leading-relaxed text-secondary">
                    {{ item.summary }}
                </p>
                <span class="sr-only">(abre o site em nova aba)</span>
            </a>
        </li>
    </ul>
</template>
