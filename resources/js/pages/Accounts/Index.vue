<script setup lang="ts">
import { Form } from '@inertiajs/vue3';
import { computed } from 'vue';

import BalanceForm from '@/components/accounts/BalanceForm.vue';
import DataGrid from '@/components/grid/DataGrid.vue';
import type { GridColumn } from '@/components/grid/columns';
import AppLayout from '@/layouts/AppLayout.vue';
import { accountKinds, institutionKinds } from '@/lib/labels';
import { saveCell } from '@/lib/save-cell';

interface Institution {
    id: number;
    name: string;
    kind: string;
    country: string;
    notes: string | null;
}

interface Account {
    id: number;
    institution_id: number;
    name: string;
    currency: string;
    kind: string;
    notes: string | null;
}

const props = defineProps<{
    institutions: Institution[];
    accounts: Account[];
    /** Saldo em dinheiro por conta (soma dos lançamentos sem ativo). */
    balances: Record<string, string>;
}>();

const accountRows = computed(() =>
    props.accounts.map((account) => ({ ...account, balance: props.balances[String(account.id)] ?? null })),
);

const institutionNames = Object.fromEntries(props.institutions.map((i) => [String(i.id), i.name]));

const institutionColumns: GridColumn[] = [
    { field: 'name', header: 'Nome', pinned: true },
    { field: 'kind', header: 'Tipo', type: 'choice', options: institutionKinds },
    { field: 'country', header: 'País' },
    { field: 'notes', header: 'Notas' },
];

const accountColumns: GridColumn[] = [
    { field: 'name', header: 'Conta', pinned: true },
    { field: 'institution_id', header: 'Instituição', type: 'choice', options: institutionNames, editable: false },
    { field: 'kind', header: 'Tipo', type: 'choice', options: accountKinds },
    { field: 'balance', header: 'Saldo', type: 'money', editable: false },
    { field: 'currency', header: 'Moeda' },
    { field: 'notes', header: 'Notas' },
];

const input = 'rounded border border-line bg-surface px-2 py-1 text-sm';
</script>

<template>
    <AppLayout title="Contas e instituições">
        <section class="mb-10">
            <h2 class="mb-3 text-sm font-semibold text-muted">Instituições</h2>
            <DataGrid
                :rows="institutions"
                :columns="institutionColumns"
                editable
                @cell-change="(change) => saveCell('institutions', change)"
            />
            <Form
                action="/institutions"
                method="post"
                class="mt-3 flex flex-wrap gap-2"
                #default="{ errors }"
                reset-on-success
            >
                <input name="name" placeholder="Nome" :class="input" />
                <select name="kind" :class="input">
                    <option v-for="(label, value) in institutionKinds" :key="value" :value="value">{{ label }}</option>
                </select>
                <input name="country" value="BR" maxlength="2" class="w-16" :class="input" />
                <button type="submit" class="rounded border border-accent px-3 py-1 text-sm text-accent">
                    Adicionar
                </button>
                <p v-if="errors.name" class="w-full text-xs text-negative">{{ errors.name }}</p>
            </Form>
        </section>

        <section>
            <h2 class="mb-3 text-sm font-semibold text-muted">Contas</h2>
            <DataGrid
                :rows="accountRows"
                :columns="accountColumns"
                editable
                @cell-change="(change) => saveCell('accounts', change)"
            />
            <Form
                action="/accounts"
                method="post"
                class="mt-3 flex flex-wrap gap-2"
                #default="{ errors }"
                reset-on-success
            >
                <select name="institution_id" :class="input">
                    <option v-for="i in institutions" :key="i.id" :value="i.id">{{ i.name }}</option>
                </select>
                <input name="name" placeholder="Nome da conta" :class="input" />
                <select name="kind" :class="input">
                    <option v-for="(label, value) in accountKinds" :key="value" :value="value">{{ label }}</option>
                </select>
                <input name="currency" value="BRL" maxlength="3" class="w-20" :class="input" />
                <button type="submit" class="rounded border border-accent px-3 py-1 text-sm text-accent">
                    Adicionar
                </button>
                <p v-for="(message, field) in errors" :key="field" class="w-full text-xs text-negative">
                    {{ message }}
                </p>
            </Form>
        </section>

        <section v-if="accounts.length" class="mt-10">
            <h2 class="mb-3 text-sm font-semibold text-muted">Movimentar saldo</h2>
            <BalanceForm :accounts="accounts" />
        </section>
    </AppLayout>
</template>
