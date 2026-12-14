<script setup lang="ts">
import { Form } from '@inertiajs/vue3';

import DataGrid from '@/components/grid/DataGrid.vue';
import type { GridColumn } from '@/components/grid/columns';
import AppLayout from '@/layouts/AppLayout.vue';
import { assetClasses, priceSources } from '@/lib/labels';
import { saveCell } from '@/lib/save-cell';

interface Asset {
    id: number;
    symbol: string;
    name: string;
    class: string;
    currency: string;
    sector: string | null;
    is_financial: boolean;
    price_source: string;
    ledger_error: string | null;
}

defineProps<{ assets: Asset[] }>();

const columns: GridColumn[] = [
    { field: 'symbol', header: 'Código', pinned: true, editable: false },
    { field: 'name', header: 'Nome' },
    { field: 'class', header: 'Classe', type: 'choice', options: assetClasses },
    { field: 'currency', header: 'Moeda' },
    { field: 'sector', header: 'Setor' },
    { field: 'is_financial', header: 'Financeira', type: 'boolean' },
    { field: 'price_source', header: 'Cotação', type: 'choice', options: priceSources },
    { field: 'ledger_error', header: 'Erro no cálculo', editable: false },
];

const input = 'rounded border border-line bg-surface px-2 py-1 text-sm';
</script>

<template>
    <AppLayout title="Ativos">
        <DataGrid :rows="assets" :columns="columns" editable @cell-change="(change) => saveCell('assets', change)" />

        <Form action="/assets" method="post" class="mt-3 flex flex-wrap gap-2" #default="{ errors }" reset-on-success>
            <input name="symbol" placeholder="Código (ex.: ITSA4)" class="uppercase" :class="input" />
            <input name="name" placeholder="Nome" :class="input" />
            <select name="class" :class="input">
                <option v-for="(label, value) in assetClasses" :key="value" :value="value">{{ label }}</option>
            </select>
            <input name="currency" value="BRL" maxlength="3" class="w-20" :class="input" />
            <select name="price_source" :class="input">
                <option v-for="(label, value) in priceSources" :key="value" :value="value">{{ label }}</option>
            </select>
            <input type="hidden" name="is_financial" value="0" />
            <button type="submit" class="rounded border border-accent px-3 py-1 text-sm text-accent">Adicionar</button>
            <p v-for="(message, field) in errors" :key="field" class="w-full text-xs text-negative">{{ message }}</p>
        </Form>
    </AppLayout>
</template>
