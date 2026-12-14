<script setup lang="ts">
// Valor principal do topo (docs/design.md §2): reais em branco e centavos em cinza, no mesmo tamanho.
import { computed } from 'vue';

import { formatBRL } from '@/lib/format';
import { MASKED_MONEY, valuesHidden } from '@/lib/privacy';

const props = defineProps<{ value: string }>();

const parts = computed(() => {
    if (valuesHidden.value) return { whole: MASKED_MONEY, cents: '' };
    const text = formatBRL(props.value);
    const comma = text.lastIndexOf(',');
    return { whole: text.slice(0, comma), cents: text.slice(comma) };
});
</script>

<template>
    <p
        class="my-4 text-[clamp(40px,4.84vw,69px)] leading-[1.1] font-[520] tracking-[-0.06em] whitespace-nowrap max-[800px]:text-[clamp(32px,10vw,55px)]"
    >
        {{ parts.whole }}<span class="text-hero-cents">{{ parts.cents }}</span>
    </p>
</template>
