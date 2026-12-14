<script setup lang="ts">
import { Form } from '@inertiajs/vue3';
import { computed, ref } from 'vue';

import DataGrid from '@/components/grid/DataGrid.vue';
import type { GridColumn } from '@/components/grid/columns';
import AppLayout from '@/layouts/AppLayout.vue';
import { transactionKinds } from '@/lib/labels';
import { saveCell } from '@/lib/save-cell';

interface Named {
    id: number;
    name?: string;
    symbol?: string;
}

interface Transaction {
    id: number;
    account_id: number;
    asset_id: number | null;
    kind: string;
    trade_date: string;
    quantity: string | null;
    unit_price: string | null;
    gross_amount: string | null;
    fees: string;
    notes: string | null;
}

const props = defineProps<{ transactions: Transaction[]; accounts: Named[]; assets: Named[] }>();

const accountNames = Object.fromEntries(props.accounts.map((a) => [String(a.id), a.name ?? '']));
const assetSymbols = Object.fromEntries(props.assets.map((a) => [String(a.id), a.symbol ?? '']));

const columns: GridColumn[] = [
    { field: 'trade_date', header: 'Data', type: 'date', pinned: true },
    { field: 'asset_id', header: 'Ativo', type: 'choice', options: assetSymbols, editable: false },
    { field: 'kind', header: 'Tipo', type: 'choice', options: transactionKinds, editable: false },
    { field: 'quantity', header: 'Quantidade', type: 'quantity' },
    { field: 'unit_price', header: 'Preço', type: 'money' },
    { field: 'fees', header: 'Custos', type: 'money' },
    { field: 'gross_amount', header: 'Valor', type: 'money' },
    { field: 'account_id', header: 'Conta', type: 'choice', options: accountNames, editable: false },
    { field: 'notes', header: 'Notas' },
];

const kind = ref('buy');
const cashOnly = computed(() => ['contribution', 'withdrawal', 'balance_adjustment'].includes(kind.value));
const assetId = ref<number | ''>(props.assets[0]?.id ?? '');
const cash = computed(() => cashOnly.value || (kind.value === 'initial_balance' && assetId.value === ''));
const input = 'field';

function resetTransaction() {
    kind.value = 'buy';
    assetId.value = props.assets[0]?.id ?? '';
}
</script>

<template>
    <AppLayout title="Lançamentos">
        <DataGrid
            :rows="transactions"
            :columns="columns"
            editable
            @cell-change="(change) => saveCell('transactions', change)"
        />

        <Form
            action="/transactions"
            method="post"
            class="mt-3 flex flex-wrap gap-2"
            #default="{ errors }"
            reset-on-success
            @success="resetTransaction"
        >
            <input type="date" name="trade_date" :class="input" />
            <select v-model="kind" name="kind" :class="input">
                <option v-for="(label, value) in transactionKinds" :key="value" :value="value">{{ label }}</option>
            </select>
            <select
                v-if="!cashOnly"
                v-model="assetId"
                name="asset_id"
                :required="kind !== 'initial_balance'"
                :class="input"
            >
                <option v-if="kind === 'initial_balance'" value="">Dinheiro</option>
                <option v-for="a in assets" :key="a.id" :value="a.id">{{ a.symbol }}</option>
            </select>
            <select name="account_id" :class="input">
                <option v-for="a in accounts" :key="a.id" :value="a.id">{{ a.name }}</option>
            </select>
            <input
                v-if="cash"
                name="gross_amount"
                type="number"
                step="any"
                inputmode="decimal"
                placeholder="Valor"
                class="w-28"
                required
                :class="input"
            />
            <template v-else>
                <input name="quantity" inputmode="decimal" placeholder="Quantidade" class="w-28" :class="input" />
                <input name="unit_price" inputmode="decimal" placeholder="Preço" class="w-28" :class="input" />
                <input name="fees" value="0" inputmode="decimal" placeholder="Custos" class="w-24" :class="input" />
            </template>
            <button type="submit" class="btn btn-action">Lançar</button>
            <p v-for="(message, field) in errors" :key="field" class="w-full text-xs text-negative">{{ message }}</p>
        </Form>
    </AppLayout>
</template>
