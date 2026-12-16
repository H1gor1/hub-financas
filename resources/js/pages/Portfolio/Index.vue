<script setup lang="ts">
import RollingValue from '@/components/RollingValue.vue';
import { useForm } from '@inertiajs/vue3';
import { computed } from 'vue';
import HeroSummary from '@/components/HeroSummary.vue';
import HoldingsList from '@/components/HoldingsList.vue';
import LoadingSpinner from '@/components/LoadingSpinner.vue';
import AppLayout from '@/layouts/AppLayout.vue';
import type { Holding, Prices } from '@/lib/dashboard';
import { formatBRL, formatPct, formatSigned } from '@/lib/format';
import { assetClasses } from '@/lib/labels';
import { money, valuesHidden } from '@/lib/privacy';
import { usePortfolioSync, type SyncStatus } from '@/lib/portfolio-sync';
import { notify } from '@/lib/toast';
import type { NewsCard } from '@/lib/news';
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
    prices: Prices;
    sync_status: SyncStatus;
    quote_budget: { remaining: number; reserve: number };
    news: Record<number, NewsCard[]>;
}>();
const refresh = useForm({ use_reserve: false });
const okxSync = useForm({});
const { status, running, syncing, queued, okxQueued, message, requested, requestedOkx } = usePortfolioSync(
    props.sync_status,
);
function syncOkx() {
    const previousId = status.value.okx?.id;
    okxSync.post('/integrations/okx/syncs', {
        preserveScroll: true,
        onSuccess: () => requestedOkx(previousId),
        onError: (errors) => notify(Object.values(errors)[0] ?? 'Falha ao solicitar a sincronização da OKX', 'error'),
        onHttpException: () => {
            notify('Falha ao solicitar a sincronização da OKX', 'error');
            return false;
        },
        onNetworkError: () => {
            notify('Falha ao solicitar a sincronização da OKX', 'error');
            return false;
        },
    });
}
function refreshQuotes() {
    const useReserve = props.quote_budget.remaining <= props.quote_budget.reserve;
    if (useReserve && !window.confirm('Usar a reserva de cota da brapi para atualizar agora?')) return;
    refresh.use_reserve = useReserve;
    refresh.post('/quotes/refresh', { preserveScroll: true, onSuccess: requested });
}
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
                    <RollingValue :text="money(formatSigned(summary.result, 'money'))" />
                    <template v-if="summary.result_pct">
                        ({{ formatSigned(summary.result_pct, 'percent', 2) }})</template
                    >
                </span> <small>sobre <RollingValue :text="money(formatBRL(summary.total_cost))" /> de custo</small>
                <small v-if="Number(summary.unpriced_cost)" class="mt-1 block"
                    >Sem preço · <RollingValue :text="money(formatBRL(summary.unpriced_cost))" /> fora do total</small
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
                            A alocação aparece quando houver ativos com preço.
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
            <div class="list-title flex-wrap">
                <h2 class="section-title">Minha carteira</h2>
                <div class="flex flex-wrap gap-2">
                    <button
                        type="button"
                        class="btn btn-control min-h-11"
                        :disabled="refresh.processing || running || quote_budget.remaining === 0"
                        :aria-busy="refresh.processing || running || undefined"
                        aria-live="polite"
                        @click="refreshQuotes"
                    >
                        <span v-if="refresh.processing || running" class="anticipate"><LoadingSpinner /></span>
                        {{
                            refresh.processing
                                ? 'Solicitando atualização…'
                                : queued
                                  ? 'Na fila…'
                                  : running
                                    ? 'Buscando cotações…'
                                    : 'Atualizar cotações B3'
                        }}
                    </button>
                    <button
                        type="button"
                        class="btn btn-control min-h-11"
                        :disabled="okxSync.processing || syncing"
                        :aria-busy="okxSync.processing || syncing || undefined"
                        @click="syncOkx"
                    >
                        <span v-if="okxSync.processing || syncing" class="anticipate"><LoadingSpinner /></span>
                        {{
                            okxSync.processing
                                ? 'Solicitando OKX…'
                                : okxQueued
                                  ? 'OKX na fila…'
                                  : syncing
                                    ? 'Sincronizando OKX…'
                                    : 'Sincronizar OKX'
                        }}
                    </button>
                </div>
            </div>
            <div role="status" class="text-sm mb-3">
                <p v-if="message">{{ message }}</p>
                <p v-if="running && status.quotes?.progress">
                    <RollingValue
                        :text="`${status.quotes.progress.current} de ${status.quotes.progress.total} ativos`"
                    />
                    · {{ status.quotes.progress.asset }}
                </p>
                <p v-if="!syncing && status.okx?.pending" class="font-semibold text-negative">
                    OKX · {{ status.okx.pending }} pendências de conversão para reais (PTAX ou par sem cotação)
                </p>
            </div>
            <HoldingsList :holdings="holdings" :prices="prices" :news="news" />
            <p class="mt-5 text-sm text-secondary">
                Cota mensal estimada da brapi: {{ quote_budget.remaining }}. Selecione um ativo para ver a data e os
                detalhes do último preço.
            </p>

            <p v-if="refresh.errors.use_reserve" class="mt-2 text-sm text-negative" role="alert">
                {{ refresh.errors.use_reserve }}
            </p>
        </section>
    </AppLayout>
</template>
