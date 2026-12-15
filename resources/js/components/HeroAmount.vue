<script setup lang="ts">
// Valor principal do topo (docs/design.md §2): reais em branco e centavos em cinza, no mesmo tamanho.
import RollingValue from './RollingValue.vue';

import { formatBRL } from '@/lib/format';
import { money } from '@/lib/privacy';

defineProps<{ value: string }>();
</script>

<template>
    <p
        class="my-4 text-[clamp(40px,4.84vw,69px)] leading-[1.1] font-[520] tracking-[-0.06em] whitespace-nowrap max-[800px]:text-[clamp(32px,10vw,55px)]"
    >
        <RollingValue :text="money(formatBRL(value))" split-cents />
    </p>
</template>
