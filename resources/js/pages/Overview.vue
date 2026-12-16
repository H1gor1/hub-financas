<script setup lang="ts">
import RollingValue from '@/components/RollingValue.vue';
import { Link } from '@inertiajs/vue3';
import { computed, ref } from 'vue';
import HeroSummary from '@/components/HeroSummary.vue';
import HistoryChart from '@/components/HistoryChart.vue';
import HoldingsList from '@/components/HoldingsList.vue';
import NewTransaction from '@/components/NewTransaction.vue';
import TransactionsList from '@/components/TransactionsList.vue';
import AppLayout from '@/layouts/AppLayout.vue';
import { periods, windowed, type Point, type Period } from '@/lib/chart';
import type { Holding, Prices, Options, Entry } from '@/lib/dashboard';
import { formatBRL, formatPct, formatSigned } from '@/lib/format';
import { money } from '@/lib/privacy';

const props = defineProps<
    Options & {
        total: string;
        invested: string;
        cash: string;
        card_debt: string;
        /** Contas fora do patrimônio (ex.: dinheiro de outra pessoa), mostradas à parte. */
        set_aside: string;
        holdings: Holding[];
        transactions: Entry[];
        history: Point[];
        prices: Prices;
        unpriced_cost: string;
    }
>();
const period = ref<Period>('6M');
const points = computed(() => windowed(props.history, period.value, props.today));
const start = computed(() => Number(points.value[0]?.value));
const delta = computed(() => Number(points.value.at(-1)?.value) - start.value);
const estimated = computed(() => points.value.some((p) => p.estimated));
</script>
<template>
    <AppLayout title="Visão geral">
        <template #summary>
            <HeroSummary label="Patrimônio total" :value="total">
                <template v-if="points.length >= 2">
                    <span :class="delta > 0 ? 'text-hero-gain' : delta < 0 ? 'text-hero-loss' : 'text-hero-label'">
                        {{ delta > 0 ? '↗' : delta < 0 ? '↘' : '' }}
                        <RollingValue :text="money(formatSigned(String(delta), 'money').replace(/^([+−])/, '$1 '))" />
                        <template v-if="start > 0"> ({{ formatPct(String(Math.abs(delta / start)), 2) }})</template>
                    </span> <small>{{ periods[period] }}</small>
                </template>
                <small v-else>Investimentos com preço, contas e cofrinhos, menos cartões</small>
                <dl class="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-sm text-hero-label">
                    <div class="flex gap-1">
                        <dt>Investimentos</dt>
                        <dd class="text-hero-muted">{{ money(formatBRL(invested)) }}</dd>
                    </div>
                    <div class="flex gap-1">
                        <dt>Contas</dt>
                        <dd class="text-hero-muted">{{ money(formatBRL(cash)) }}</dd>
                    </div>
                    <div v-if="Number(card_debt)" class="flex gap-1">
                        <dt>Cartões</dt>
                        <dd class="text-hero-muted">{{ money(formatBRL(card_debt)) }}</dd>
                    </div>
                </dl>
                <small v-if="Number(set_aside)" class="mt-1 block"
                    >Guardado para terceiros {{ money(formatBRL(set_aside)) }} (fora do total)</small
                >
                <small v-if="Number(unpriced_cost)" class="mt-1 block"
                    >{{ money(formatBRL(unpriced_cost)) }} sem preço fora do total</small
                >
                <template #actions><NewTransaction :accounts="accounts" :assets="assets" :today="today" /></template>
                <template #visual>
                    <div class="min-w-0">
                        <HistoryChart :points="points" v-model="period" />
                        <p v-if="estimated" class="mt-2 text-right text-xs text-hero-muted">
                            Evolução estimada · caixa e investimentos pelo custo quando falta preço
                        </p>
                    </div>
                </template>
            </HeroSummary>
        </template>
        <div class="overview-lists">
            <section>
                <div class="list-title">
                    <h2 class="section-title">Minha carteira</h2>
                    <Link class="btn btn-control" href="/portfolio">Ver carteira</Link>
                </div>
                <HoldingsList :holdings="holdings" :prices="prices" />
            </section>
            <section>
                <div class="list-title">
                    <h2 class="section-title">Últimas transações</h2>
                    <Link class="btn btn-control" href="/transactions">Ver todas</Link>
                </div>
                <TransactionsList :transactions="transactions" :accounts="accounts" :assets="assets" :today="today" />
            </section>
        </div>
    </AppLayout>
</template>
