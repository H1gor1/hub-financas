<script setup lang="ts">
import { computed } from 'vue';

import { computeInitials, initialsColor } from '@/lib/initials';

const props = defineProps<{ name: string }>();
const color = computed(() => initialsColor(props.name));
const letters = computed(() => computeInitials(props.name));
</script>
<template>
    <span class="initials" aria-hidden="true" :style="{ background: color[0], color: color[1] }">{{ letters }}</span>
</template>
