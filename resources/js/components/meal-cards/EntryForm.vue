<script setup lang="ts">
import { useForm } from '@inertiajs/vue3';
import { computed } from 'vue';

import LoadingSpinner from '@/components/LoadingSpinner.vue';
import MoneyInput from '@/components/MoneyInput.vue';
import { formatBRL } from '@/lib/format';
import { money, valuesHidden } from '@/lib/privacy';
import { notify } from '@/lib/toast';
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

const toastByOperation: Record<Entry['kind'], string> = {
    expense: 'Gasto registrado',
    recharge: 'Recarga registrada',
    refund: 'Estorno registrado',
    adjustment: 'Saldo ajustado',
};

function submit() {
    form.transform((data) => ({
        ...data,
        operation: props.operation,
        amount: data.amount === '' ? null : data.amount,
        reverses_id: props.original?.id ?? null,
        notes: data.notes.trim() || null,
    })).post(`/meal-cards/${props.cardId}/entries`, {
        preserveScroll: true,
        onSuccess: () => {
            notify(toastByOperation[props.operation]);
            emit('saved');
        },
    });
}
</script>

<template>
    <form class="grid max-w-xl gap-4" @submit.prevent="submit">
        <p v-if="operation === 'refund' && original" class="text-sm">
            Estornar todo o gasto em {{ original.merchant }} de {{ money(formatBRL(original.delta.slice(1))) }}.
        </p>
        <label v-if="operation !== 'refund'" class="grid gap-1.5 text-sm">
            {{ amountLabel }}
            <MoneyInput
                v-model="form.amount"
                :masked="valuesHidden"
                class="min-h-11 w-full"
                required
                :aria-invalid="!!form.errors.amount"
            />
            <span v-if="form.errors.amount" role="alert" class="text-sm text-negative">{{ form.errors.amount }}</span>
        </label>
        <template v-if="operation === 'expense'">
            <label class="grid gap-1.5 text-sm">
                Estabelecimento
                <input
                    v-model="form.merchant"
                    class="field min-h-11"
                    maxlength="120"
                    required
                    :aria-invalid="!!form.errors.merchant"
                />
                <span v-if="form.errors.merchant" role="alert" class="text-sm text-negative">{{
                    form.errors.merchant
                }}</span>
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
                :aria-invalid="!!form.errors.on_date"
            />
            <span v-if="form.errors.on_date" role="alert" class="text-sm text-negative">{{ form.errors.on_date }}</span>
        </label>
        <label class="grid gap-1.5 text-sm">
            Nota (opcional)
            <textarea v-model="form.notes" class="field min-h-11" maxlength="2000" rows="2" />
        </label>
        <ul v-if="form.hasErrors" role="alert" class="grid gap-1 text-sm text-negative">
            <li
                v-for="(message, field) in form.errors"
                :key="field"
                :class="{ hidden: ['amount', 'merchant', 'on_date'].includes(field) }"
            >
                {{ message }}
            </li>
        </ul>
        <div class="flex flex-wrap gap-2">
            <button
                type="submit"
                :disabled="form.processing"
                :aria-busy="form.processing || undefined"
                class="btn btn-action min-h-11"
            >
                <LoadingSpinner v-if="form.processing" />
                {{ form.processing ? 'Salvando…' : `Salvar ${entryKinds[operation].toLowerCase()}` }}
            </button>
            <button type="button" class="btn btn-control min-h-11" @click="emit('cancel')">Cancelar</button>
        </div>
    </form>
</template>
