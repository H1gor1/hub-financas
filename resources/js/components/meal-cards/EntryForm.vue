<script setup lang="ts">
import { useForm } from '@inertiajs/vue3';
import { computed } from 'vue';

import { parseDecimalBR } from '@/components/grid/columns';
import { formatBRL } from '@/lib/format';
import { money, valuesHidden } from '@/lib/privacy';
import { categories, entryKinds, type Entry } from './types';

const props = defineProps<{ cardId: number; today: string; operation: Entry['kind']; original: Entry | null }>();
const emit = defineEmits<{ saved: []; cancel: [] }>();

const form = useForm({
    amount: '',
    on_date: props.today,
    merchant: '',
    category: 'grocery',
    notes: '',
});

const amountLabel = computed(() => (props.operation === 'adjustment' ? 'Saldo real de hoje (R$)' : 'Valor (R$)'));

function submit() {
    form.transform((data) => ({
        ...data,
        operation: props.operation,
        amount: parseDecimalBR(data.amount),
        reverses_id: props.original?.id ?? null,
        notes: data.notes.trim() || null,
    })).post(`/meal-cards/${props.cardId}/entries`, {
        preserveScroll: true,
        onSuccess: () => emit('saved'),
    });
}
</script>

<template>
    <form class="grid max-w-xl gap-4" @submit.prevent="submit">
        <h2 class="section-title !mb-0">{{ entryKinds[operation] }}</h2>
        <p v-if="operation === 'refund' && original" class="text-sm">
            Estornar todo o gasto em {{ original.merchant }} de {{ money(formatBRL(original.delta.slice(1))) }}.
        </p>
        <label v-if="operation !== 'refund'" class="grid gap-1.5 text-sm">
            {{ amountLabel }}
            <input
                v-model="form.amount"
                :type="valuesHidden ? 'password' : 'text'"
                inputmode="decimal"
                autocomplete="off"
                placeholder="0,00"
                class="field min-h-11"
                required
            />
        </label>
        <template v-if="operation === 'expense'">
            <label class="grid gap-1.5 text-sm">
                Estabelecimento
                <input v-model="form.merchant" class="field min-h-11" maxlength="120" required />
            </label>
            <label class="grid gap-1.5 text-sm">
                Categoria
                <select v-model="form.category" class="field min-h-11">
                    <option v-for="(label, value) in categories" :key="value" :value="value">{{ label }}</option>
                </select>
            </label>
        </template>
        <label v-if="operation !== 'adjustment'" class="grid gap-1.5 text-sm">
            Data
            <input
                v-model="form.on_date"
                type="date"
                :min="original?.on_date"
                :max="today"
                class="field min-h-11"
                required
            />
        </label>
        <label class="grid gap-1.5 text-sm">
            Nota (opcional)
            <textarea v-model="form.notes" class="field min-h-11" maxlength="2000" rows="2" />
        </label>
        <ul v-if="form.hasErrors" role="alert" class="grid gap-1 text-sm text-negative">
            <li v-for="(message, field) in form.errors" :key="field">{{ message }}</li>
        </ul>
        <div class="flex flex-wrap gap-2">
            <button type="submit" :disabled="form.processing" class="btn btn-action min-h-11">
                Salvar {{ entryKinds[operation].toLowerCase() }}
            </button>
            <button type="button" class="btn btn-control min-h-11" @click="emit('cancel')">Cancelar</button>
        </div>
    </form>
</template>
