<script setup lang="ts">
import { Form } from '@inertiajs/vue3';

import CatalogList from '@/components/CatalogList.vue';
import type { GridColumn } from '@/components/grid/columns';
import AppLayout from '@/layouts/AppLayout.vue';
import { assetClasses, priceSources } from '@/lib/labels';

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
    { field: 'symbol', header: 'Código', pinned: true },
    { field: 'name', header: 'Nome' },
    { field: 'class', header: 'Classe', type: 'choice', options: assetClasses },
    { field: 'currency', header: 'Moeda' },
    { field: 'sector', header: 'Setor' },
    { field: 'is_financial', header: 'Financeira', type: 'boolean' },
    { field: 'price_source', header: 'Cotação', type: 'choice', options: priceSources },
    { field: 'ledger_error', header: 'Erro no cálculo', editable: false },
];

const input = 'field';
</script>

<template>
    <AppLayout title="Ativos">
        <CatalogList :rows="assets" :columns="columns" resource="assets" />

        <Form
            action="/assets"
            method="post"
            class="mt-3 flex flex-wrap gap-2 max-[800px]:grid max-[800px]:grid-cols-1 max-[800px]:[&>*]:w-full"
            #default="{ errors }"
            reset-on-success
        >
            <input
                name="symbol"
                aria-label="Código do ativo"
                placeholder="Código (ex.: ITSA4)"
                class="uppercase"
                :class="input"
            />
            <input name="name" aria-label="Nome" placeholder="Nome" :class="input" />
            <select name="class" aria-label="Classe do ativo" :class="input">
                <option v-for="(label, value) in assetClasses" :key="value" :value="value">{{ label }}</option>
            </select>
            <input name="currency" aria-label="Moeda" value="BRL" maxlength="3" class="w-20" :class="input" />
            <select name="price_source" aria-label="Fonte do preço" :class="input">
                <option v-for="(label, value) in priceSources" :key="value" :value="value">{{ label }}</option>
            </select>
            <input type="hidden" name="is_financial" value="0" />
            <button type="submit" class="btn btn-action">Adicionar</button>
            <p v-for="(message, field) in errors" :key="field" class="w-full text-xs text-negative">{{ message }}</p>
        </Form>
    </AppLayout>
</template>
