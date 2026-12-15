<script setup lang="ts">
import { router } from '@inertiajs/vue3';
import { computed, ref } from 'vue';
import { amount, relativeDate, transactionLabels, type Entry, type Options } from '@/lib/dashboard';
import { formatDate, formatSigned, formatQuantity, formatBRL } from '@/lib/format';
import { MASKED_QUANTITY, money, valuesHidden } from '@/lib/privacy';
import AssetAvatar from './AssetAvatar.vue';
import LoadingSpinner from './LoadingSpinner.vue';
import PanelDialog from './PanelDialog.vue';
import TransactionForm from './TransactionForm.vue';
import { notify } from '@/lib/toast';

const props = defineProps<Options & { transactions: Entry[]; filters?: boolean }>();
const filter = ref('Todas');
const search = ref('');
const entries = computed(() => {
    const accounts = new Map(props.accounts.map((a) => [a.id, a.name]));
    const assets = new Map(props.assets.map((a) => [a.id, a]));
    return props.transactions.map((entry) => {
        const asset = entry.asset_id != null ? assets.get(entry.asset_id) : undefined;
        const symbol = asset?.symbol;
        const account = accounts.get(entry.account_id) ?? 'Conta excluída';
        return { entry, account, asset, symbol, ...transactionLabels(entry, account, symbol), value: amount(entry) };
    });
});
type Row = (typeof entries.value)[number];
const selected = ref<Row>();
const editing = ref<Entry>();
const removing = ref(false);
const deleting = ref(false);
const visible = computed(() =>
    entries.value.filter((row) => {
        if (filter.value === 'Entradas' && !(Number(row.value) > 0)) return false;
        if (filter.value === 'Saídas' && !(Number(row.value) < 0)) return false;
        return [row.title, row.category, row.account, row.symbol]
            .join(' ')
            .toLowerCase()
            .includes(search.value.trim().toLowerCase());
    }),
);
function display(row: Row) {
    if (row.value !== null) return money(formatSigned(String(row.value), 'money').replace(/^([+−])/, '$1 '));
    if (row.entry.quantity) return valuesHidden.value ? MASKED_QUANTITY : formatQuantity(row.entry.quantity) + ' un.';
    return '—';
}
function remove(row: Row) {
    deleting.value = true;
    router.delete(`/transactions/${row.entry.id}`, {
        preserveScroll: true,
        onSuccess: () => {
            notify('Transação excluída', 'info');
            selected.value = undefined;
        },
        onFinish: () => {
            deleting.value = false;
        },
    });
}
</script>
<template>
    <div v-if="filters" class="mb-5 flex flex-wrap items-center justify-between gap-4">
        <div class="segments" :style="{ '--index': ['Todas', 'Entradas', 'Saídas'].indexOf(filter) }">
            <span class="selection" aria-hidden="true"><span :key="filter" /></span>
            <button
                v-for="item in ['Todas', 'Entradas', 'Saídas']"
                :key="item"
                class="btn"
                :class="filter === item ? 'btn-action' : 'btn-control'"
                :aria-pressed="filter === item"
                @click="filter = item"
            >
                {{ item }}
            </button>
        </div>
        <input
            v-model="search"
            type="search"
            aria-label="Buscar transações"
            class="field w-full min-[801px]:w-64"
            placeholder="Buscar transações"
        />
    </div>
    <p v-if="!visible.length" class="empty">
        {{ transactions.length ? 'Nenhuma transação com estes filtros.' : 'Suas transações aparecerão aqui.' }}
    </p>
    <TransitionGroup tag="div" class="relative" name="records">
        <button
            :data-record="`/transactions/${row.entry.id}`"
            v-for="row in visible"
            :key="row.entry.id"
            class="row record"
            @click="
                selected = row;
                removing = false;
            "
        >
            <AssetAvatar
                :name="row.symbol || row.title"
                :logo-url="row.asset?.logo_url"
                :asset-class="row.asset?.class"
                :alt="row.symbol ? `Logo de ${row.symbol}` : undefined"
            />
            <span class="record-name"><strong>{{ row.title }}</strong><small>{{ row.subtitle }}</small></span>
            <span class="record-value"
                ><strong :class="Number(row.value) > 0 ? 'text-positive' : ''">{{ display(row) }}</strong
                ><small>{{ relativeDate(row.entry.trade_date, today) }}</small></span
            >
        </button>
    </TransitionGroup>
    <PanelDialog v-if="selected" title="Transação" @close="selected = undefined">
        <dl class="details">
            <dt>Descrição</dt>
            <dd>{{ selected.title }}</dd>
            <dt>Tipo</dt>
            <dd>{{ selected.category }}</dd>
            <dt>Conta</dt>
            <dd>{{ selected.account }}</dd>
            <template v-if="selected.symbol"
                ><dt>Ativo</dt>
                <dd>{{ selected.symbol }}</dd></template
            >
            <dt>Data</dt>
            <dd>{{ formatDate(selected.entry.trade_date) }}</dd>
            <template v-if="selected.entry.quantity"
                ><dt>Quantidade</dt>
                <dd>{{ valuesHidden ? MASKED_QUANTITY : formatQuantity(selected.entry.quantity) }}</dd></template
            >
            <template v-if="selected.entry.unit_price"
                ><dt>Preço unitário</dt>
                <dd>{{ money(formatBRL(selected.entry.unit_price)) }}</dd></template
            >
            <template v-if="Number(selected.entry.fees) > 0">
                <dt>Custos</dt>
                <dd>{{ money(formatBRL(selected.entry.fees)) }}</dd>
            </template>
            <template v-if="selected.entry.ratio != null">
                <dt>Fator</dt>
                <dd>{{ valuesHidden ? MASKED_QUANTITY : formatQuantity(selected.entry.ratio) }}</dd>
            </template>
            <dt>Valor</dt>
            <dd>{{ display(selected) }}</dd>
        </dl>
        <div v-if="!valuesHidden" class="mt-7 flex flex-wrap gap-3">
            <template v-if="removing"
                ><p class="w-full">Excluir esta transação?</p>
                <button
                    class="btn btn-action min-h-11"
                    :disabled="deleting"
                    :aria-busy="deleting || undefined"
                    @click="remove(selected)"
                >
                    <LoadingSpinner v-if="deleting" />
                    {{ deleting ? 'Excluindo…' : 'Confirmar exclusão' }}
                </button>
                <button class="btn btn-control min-h-11" @click="removing = false">Cancelar</button></template
            >
            <template v-else
                ><button
                    class="btn btn-action min-h-11"
                    @click="
                        editing = selected.entry;
                        selected = undefined;
                    "
                >
                    Editar
                </button>
                <button class="btn btn-control min-h-11" @click="removing = true">Excluir</button></template
            >
        </div>
    </PanelDialog>
    <TransactionForm
        v-if="editing"
        :entry="editing"
        :accounts="accounts"
        :assets="assets"
        :today="today"
        @close="editing = undefined"
    />
</template>
