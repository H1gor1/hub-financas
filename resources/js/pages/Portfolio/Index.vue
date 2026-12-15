<script setup lang="ts">
import { computed } from 'vue';
import HeroSummary from '@/components/HeroSummary.vue';
import HoldingsList from '@/components/HoldingsList.vue';
import AppLayout from '@/layouts/AppLayout.vue';
import type { Holding, Prices } from '@/lib/dashboard';
import { formatBRL, formatPct, formatSigned } from '@/lib/format';
import { assetClasses } from '@/lib/labels';
import { money, valuesHidden } from '@/lib/privacy';
interface Summary {
    total_cost: string;
    market_value: string;
    result: string;
    result_pct: string | null;
    unpriced_cost: string;
}
const props = defineProps<{ holdings: Holding[]; summary: Summary; prices: Prices }>();
const result = computed(() => Number(props.summary.result));
const allocation = computed(() => {
    const total = Number(props.summary.market_value);
    if (!total) return [];
    const weights = new Map<string, number>();
    for (const item of props.holdings) {
        if (item.market_value == null) continue;
        weights.set(item.class, (weights.get(item.class) ?? 0) + Number(item.market_value) / total);
    }
    return [...weights].sort((a, b) => b[1] - a[1]);
});
</script>
<template>
    <AppLayout title="Investimentos">
        <template #summary>
            <HeroSummary label="Total investido" :value="summary.market_value">
                <span :class="result > 0 ? 'text-hero-gain' : result < 0 ? 'text-hero-loss' : 'text-hero-label'">
                    {{ money(formatSigned(summary.result, 'money')) }}
                    <template v-if="summary.result_pct">
                        ({{ formatSigned(summary.result_pct, 'percent', 2) }})</template
                    >
                </span> <small>sobre {{ money(formatBRL(summary.total_cost)) }} de custo</small>
                <small v-if="Number(summary.unpriced_cost)" class="mt-1 block"
                    >Sem preço · {{ money(formatBRL(summary.unpriced_cost)) }} fora do total</small
                >
                <template #actions>
                    <a
                        href="/portfolio/export.csv"
                        class="primary-action"
                        aria-label="Exportar carteira em CSV"
                        download
                        >Exportar CSV</a
                    >
                    <a
                        href="/portfolio/export.xlsx"
                        class="btn h-[49px] bg-hero-control"
                        aria-label="Exportar carteira em XLSX"
                        download
                        >XLSX</a
                    >
                </template>
                <template #visual>
                    <section class="min-[801px]:pl-12">
                        <h2 class="mb-5 text-xl tracking-tight">Alocação por classe</h2>
                        <p v-if="valuesHidden" class="text-sm text-hero-muted">Alocação oculta no modo privado</p>
                        <p v-else-if="!allocation.length" class="text-sm text-hero-muted">
                            Importe preços da B3 para ver a composição.
                        </p>
                        <div v-else class="space-y-4">
                            <div v-for="[name, weight] in allocation" :key="name">
                                <div class="mb-2 flex justify-between text-sm">
                                    <span>{{ assetClasses[name] }}</span><span>{{ formatPct(String(weight)) }}</span>
                                </div>
                                <div class="h-2 rounded-full bg-hero-control">
                                    <div class="h-full rounded-full bg-brand" :style="{ width: weight * 100 + '%' }" />
                                </div>
                            </div>
                        </div>
                    </section>
                </template>
            </HeroSummary>
        </template>
        <section class="single-list">
            <h2 class="section-title">Minha carteira</h2>
            <HoldingsList :holdings="holdings" :prices="prices" />
            <p class="mt-5 text-sm text-secondary">
                Preços da Posição B3. A variação compara os dois últimos preços disponíveis. Selecione um ativo para ver
                os detalhes.
            </p>
        </section>
    </AppLayout>
</template>
