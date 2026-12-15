<script setup lang="ts">
import { useForm, usePage } from '@inertiajs/vue3';
import { computed } from 'vue';

import HeroAmount from '@/components/HeroAmount.vue';
import DataGrid from '@/components/grid/DataGrid.vue';
import type { GridColumn } from '@/components/grid/columns';
import AppLayout from '@/layouts/AppLayout.vue';
import { formatBRL, formatDate, formatSigned } from '@/lib/format';
import { assetClasses } from '@/lib/labels';
import { money } from '@/lib/privacy';

interface Holding {
    asset_id: number;
    symbol: string;
    name: string;
    class: string;
    accounts: string;
    quantity: string;
    avg_price: string;
    total_cost: string;
    last_price: string | null;
    price_on: string | null;
    market_value: string | null;
    result: string | null;
    result_pct: string | null;
}

interface Summary {
    total_cost: string;
    market_value: string;
    result: string;
    result_pct: string | null;
    unpriced_cost: string;
}

const props = defineProps<{
    holdings: Holding[];
    summary: Summary;
    quote_budget: { remaining: number; reserve: number };
}>();

const refresh = useForm({ use_reserve: false });
const page = usePage();
const refreshMessage = computed(() => {
    const message = page.flash.quotes_refresh;
    return typeof message === 'string' ? message : '';
});

function refreshQuotes() {
    const useReserve = props.quote_budget.remaining <= props.quote_budget.reserve;
    if (useReserve && !window.confirm('Usar a reserva de cota da brapi para atualizar agora?')) return;
    refresh.use_reserve = useReserve;
    refresh.post('/quotes/refresh', { preserveScroll: true });
}

// A grade exige `id`; aqui cada linha é um ativo.
const rows = computed(() => props.holdings.map((holding) => ({ id: holding.asset_id, ...holding })));

const columns: GridColumn[] = [
    { field: 'symbol', header: 'Ativo', pinned: true },
    { field: 'name', header: 'Nome' },
    { field: 'class', header: 'Classe', type: 'choice', options: assetClasses },
    { field: 'accounts', header: 'Contas' },
    { field: 'quantity', header: 'Quantidade', type: 'quantity' },
    { field: 'avg_price', header: 'Preço médio', type: 'money' },
    { field: 'total_cost', header: 'Custo total', type: 'money' },
    { field: 'last_price', header: 'Último preço', type: 'money' },
    { field: 'price_on', header: 'Data do preço', type: 'date' },
    { field: 'market_value', header: 'Valor', type: 'money' },
    { field: 'result', header: 'Resultado', type: 'signedMoney' },
    { field: 'result_pct', header: 'Resultado %', type: 'signedPercent' },
];

const resultColor = computed(() => {
    const result = Number(props.summary.result);
    if (result > 0) return 'text-hero-gain';
    if (result < 0) return 'text-hero-loss';
    return 'text-hero-label';
});
const unpriced = computed(() => Number(props.summary.unpriced_cost) > 0);
const lastPriceOn = computed(() =>
    props.holdings
        .map((holding) => holding.price_on)
        .filter((on): on is string => on !== null)
        .sort()
        .at(-1),
);
</script>

<template>
    <AppLayout title="Carteira">
        <template #summary>
            <div class="mt-[38px] max-[800px]:mt-[28px]">
                <p class="text-[20px] tracking-[-0.5px] text-hero-label max-[800px]:text-[18px]">Valor da carteira</p>
                <HeroAmount :value="summary.market_value" />
                <p class="text-[16px] font-[510] max-[1000px]:text-[14px]" :class="resultColor">
                    {{ money(formatSigned(summary.result, 'money')) }}
                    <span v-if="summary.result_pct">({{ formatSigned(summary.result_pct) }})</span>
                    <span class="text-[14px] font-normal text-hero-muted max-[380px]:text-[12px]">
                        sobre {{ money(formatBRL(summary.total_cost)) }} investidos
                    </span>
                </p>
                <p v-if="unpriced" class="mt-2 text-[14px] text-hero-muted">
                    Fora da conta: {{ money(formatBRL(summary.unpriced_cost)) }} em ativos ainda sem preço.
                </p>
            </div>
        </template>

        <section>
            <div class="mb-[15px] flex flex-wrap items-baseline justify-between gap-3">
                <h2 class="section-title mb-0">Minha carteira</h2>
                <div class="flex flex-wrap gap-2">
                    <button
                        type="button"
                        class="btn btn-control"
                        :disabled="refresh.processing || quote_budget.remaining === 0"
                        @click="refreshQuotes"
                    >
                        Atualizar cotações B3
                    </button>
                    <a
                        href="/portfolio/export.csv"
                        class="btn btn-control"
                        aria-label="Exportar carteira em CSV"
                        download
                        >CSV</a
                    >
                    <a
                        href="/portfolio/export.xlsx"
                        class="btn btn-control"
                        aria-label="Exportar carteira em XLSX"
                        download
                        >XLSX</a
                    >
                </div>
            </div>

            <p v-if="!holdings.length" class="text-secondary">
                Nenhuma posição ainda. Registre lançamentos ou importe a movimentação da B3.
            </p>
            <DataGrid v-else :rows="rows" :columns="columns" />

            <p class="mt-4 text-[14px] text-secondary">
                <template v-if="lastPriceOn">Cotação mais recente em {{ formatDate(lastPriceOn) }} · </template>
                Cota brapi restante: {{ quote_budget.remaining }}
            </p>
            <p v-if="refreshMessage" class="mt-2 text-sm text-secondary" role="status">{{ refreshMessage }}</p>
            <p v-if="refresh.errors.use_reserve" class="mt-2 text-sm text-negative" role="alert">
                {{ refresh.errors.use_reserve }}
            </p>
        </section>
    </AppLayout>
</template>
