<script setup lang="ts">
import { Link } from '@inertiajs/vue3';

import { navigation } from '@/lib/navigation';

defineProps<{ active: string | null; collapsed?: boolean }>();
const emit = defineEmits<{ navigate: [href: string] }>();
</script>

<template>
    <nav aria-label="Navegação principal" class="side-nav" :class="{ collapsed }">
        <section v-for="group in navigation" :key="group.title" class="side-group">
            <h2 class="side-title">{{ group.title }}</h2>
            <ul>
                <li v-for="item in group.items" :key="item.href">
                    <Link
                        prefetch
                        :cache-for="3000"
                        :href="item.href"
                        class="side-link"
                        :aria-current="active === item.href ? 'page' : undefined"
                        :title="collapsed ? item.label : undefined"
                        @click="emit('navigate', item.href)"
                    >
                        <svg
                            viewBox="0 0 24 24"
                            class="size-[21px] shrink-0"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1.8"
                            stroke-linecap="round"
                            stroke-linejoin="round"
                            aria-hidden="true"
                        >
                            <path :d="item.icon" />
                        </svg>
                        <span class="side-label">{{ item.label }}</span>
                    </Link>
                </li>
            </ul>
        </section>
    </nav>
</template>
