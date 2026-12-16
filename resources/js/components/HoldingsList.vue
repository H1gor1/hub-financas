<script setup lang="ts">
import RollingValue from '@/components/RollingValue.vue';
import { Link } from '@inertiajs/vue3';
import { computed, ref } from 'vue';
import { change, type Holding, type Prices } from '@/lib/dashboard';
import { formatBRL, formatDate, formatQuantity, formatSigned } from '@/lib/format';
import { assetClasses } from '@/lib/labels';
import { MASKED_QUANTITY, money, valuesHidden } from '@/lib/privacy';
import AssetAvatar from './AssetAvatar.vue';
import PanelDialog from './PanelDialog.vue';
import NewsList from './news/NewsList.vue';
import type { NewsCard } from '@/lib/news';

const props = defineProps<{ holdings: Holding[]; prices: Prices; news?: Record<number, NewsCard[]> }>();
const largestMove = computed(() => {
    if (valuesHidden.value || props.holdings.length < 2) return;
    let highest = 0;
    let id: number | undefined;
    for (const holding of props.holdings) {
        const movement = Math.abs(Number(change(props.prices[holding.asset_id] ?? [])));
        if (movement > highest) {
            highest = movement;
            id = holding.asset_id;
        }
    }
    return id;
});
const selected = ref<Holding>();
function spark(prices: string[]) {
    const values = prices.map(Number);
    const low = Math.min(...values);
    const range = Math.max(...values) - low;
    return values
        .map((v, i) => `${(i * 110) / (values.length - 1)},${range ? 33 - ((v - low) * 30) / range : 18}`)
        .join(' ');
}
function variation(prices: string[]) {
    const pct = change(prices);
    return pct === null ? 'Sem histórico' : formatSigned(pct, 'percent', 2);
}
</script>
<template>
    <div v-if="!holdings.length" class="empty">
        Nenhum investimento registrado. <Link class="underline" href="/imports">Importar da B3</Link>
    </div>
    <div v-else>
        <button v-for="item in holdings" :key="item.asset_id" type="button" class="row record" @click="selected = item">
            <AssetAvatar
                :name="item.symbol"
                :logo-url="item.logo_url"
                :asset-class="item.class"
                :alt="item.name ? `Logo de ${item.symbol} (${item.name})` : undefined"
            />
            <span class="record-name"><strong>{{ item.symbol }}</strong><small>{{ item.name }}</small></span>
            <svg
                v-if="!valuesHidden && prices[item.asset_id]?.length >= 2"
                viewBox="0 0 110 36"
                class="spark"
                aria-hidden="true"
            >
                <polyline
                    :points="spark(prices[item.asset_id])"
                    fill="none"
                    :stroke="Number(change(prices[item.asset_id])) >= 0 ? 'var(--spark-up)' : 'var(--spark-down)'"
                    stroke-width="1.8"
                    stroke-linejoin="round"
                    vector-effect="non-scaling-stroke"
                />
            </svg>
            <span class="record-value">
                <strong
                    ><RollingValue
                        :text="item.market_value === null ? 'Sem preço' : money(formatBRL(item.market_value))"
                /></strong>
                <small
                    v-if="prices[item.asset_id]?.length >= 2"
                    :class="Number(change(prices[item.asset_id])) < 0 ? 'text-negative' : 'text-positive'"
                    ><span
                        :class="{ 'rounded-full bg-control px-2 py-0.5 font-semibold': largestMove === item.asset_id }"
                        ><span v-if="largestMove === item.asset_id" class="sr-only"
                            >Maior variação absoluta da lista · </span
                        >{{ variation(prices[item.asset_id]) }}</span
                    ></small
                >
                <small v-else>{{ item.price_on ? formatDate(item.price_on) : assetClasses[item.class] }}</small>
            </span>
        </button>
    </div>
    <PanelDialog v-if="selected" :title="selected.symbol" @close="selected = undefined">
        <p class="mb-5 text-secondary">{{ selected.name }} · {{ assetClasses[selected.class] }}</p>
        <dl class="details">
            <dt>Contas</dt>
            <dd>{{ selected.accounts }}</dd>
            <dt>Quantidade</dt>
            <dd>{{ valuesHidden ? MASKED_QUANTITY : formatQuantity(selected.quantity) }}</dd>
            <dt>Preço médio</dt>
            <dd>{{ money(formatBRL(selected.avg_price)) }}</dd>
            <dt>Custo total</dt>
            <dd>{{ money(formatBRL(selected.total_cost)) }}</dd>
            <dt>Último preço</dt>
            <dd>{{ selected.last_price ? money(formatBRL(selected.last_price)) : 'Sem preço' }}</dd>
            <dt>Data do preço</dt>
            <dd>{{ formatDate(selected.price_on) || '—' }}</dd>
            <dt>Posição</dt>
            <dd>{{ selected.market_value ? money(formatBRL(selected.market_value)) : 'Sem preço' }}</dd>
            <dt>Última variação</dt>
            <dd>{{ variation(prices[selected.asset_id] ?? []) }}</dd>
            <dt>Resultado</dt>
            <dd>
                {{ selected.result ? money(formatSigned(selected.result, 'money')) : '—' }}
                {{ selected.result_pct ? '(' + formatSigned(selected.result_pct, 'percent', 2) + ')' : '' }}
            </dd>
        </dl>
        <section v-if="news" class="mt-6">
            <div class="mb-3 flex items-baseline justify-between gap-3">
                <h3 class="font-semibold">Notícias</h3>
                <Link :href="`/news?asset=${selected.asset_id}`" class="text-sm underline">Ver todas</Link>
            </div>
            <NewsList v-if="news[selected.asset_id]?.length" :items="news[selected.asset_id]" compact />
            <p v-else class="text-sm text-secondary">Nenhuma notícia coletada para este ativo ainda.</p>
        </section>
    </PanelDialog>
</template>
