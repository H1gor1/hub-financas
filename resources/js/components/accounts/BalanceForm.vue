<script setup lang="ts">
import { useForm } from '@inertiajs/vue3';

import { parseDecimalBR } from '@/components/grid/columns';

const props = defineProps<{ accounts: Array<{ id: number; name: string }> }>();

const operations = {
    set_balance: 'Informar saldo real',
    deposit: 'Entrada',
    withdraw: 'Saída',
};

// Data local no formato AAAA-MM-DD (o locale sueco escreve assim).
const today = new Date().toLocaleDateString('sv-SE');

const form = useForm({
    account_id: props.accounts[0]?.id ?? 0,
    operation: 'set_balance',
    amount: '',
    on_date: today,
    notes: '',
});

function submit() {
    form.transform((data) => ({
        operation: data.operation,
        amount: parseDecimalBR(data.amount),
        on_date: data.on_date,
        notes: data.notes === '' ? null : data.notes,
    })).post(`/accounts/${form.account_id}/balance`, {
        preserveScroll: true,
        onSuccess: () => form.reset('amount', 'notes'),
    });
}

const input = 'rounded border border-line bg-surface px-2 py-1 text-sm';
</script>

<template>
    <form class="flex flex-wrap items-start gap-2" @submit.prevent="submit">
        <select v-model="form.account_id" :class="input" aria-label="Conta">
            <option v-for="a in accounts" :key="a.id" :value="a.id">{{ a.name }}</option>
        </select>
        <select v-model="form.operation" :class="input" aria-label="Operação">
            <option v-for="(label, value) in operations" :key="value" :value="value">{{ label }}</option>
        </select>
        <input v-model="form.amount" inputmode="decimal" placeholder="Valor (R$)" class="w-32" :class="input" />
        <input v-model="form.on_date" type="date" :class="input" aria-label="Data" />
        <input v-model="form.notes" placeholder="Observação (opcional)" :class="input" />
        <button
            type="submit"
            :disabled="form.processing"
            class="rounded border border-accent px-3 py-1 text-sm text-accent"
        >
            Lançar
        </button>
        <p v-for="(message, field) in form.errors" :key="field" class="w-full text-xs text-negative">
            {{ message }}
        </p>
        <p class="w-full text-xs text-muted">
            O saldo nunca é sobrescrito: cada envio vira um lançamento. "Informar saldo real" cria o saldo inicial na
            primeira vez e, depois, um ajuste com a diferença.
        </p>
    </form>
</template>
