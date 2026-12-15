<script setup lang="ts">
import { useForm } from '@inertiajs/vue3';
import { computed } from 'vue';

import { parseDecimalBR } from '@/lib/format';
import { balanceOperations, type BalanceOperation } from '@/lib/labels';
import { valuesHidden } from '@/lib/privacy';

const props = defineProps<{
    account: { id: number; name: string; currency: string };
    initialOperation?: BalanceOperation;
    hasBalance?: boolean;
}>();

const emit = defineEmits<{ saved: []; cancel: [] }>();

// Data local no formato AAAA-MM-DD (o locale sueco escreve assim).
const today = new Date().toLocaleDateString('sv-SE');

const form = useForm({
    operation: (props.initialOperation ?? 'deposit') as BalanceOperation,
    amount: '',
    on_date: today,
    notes: '',
});

const currencyLabel = computed(() =>
    props.account.currency.toUpperCase() === 'BRL' ? 'R$' : props.account.currency.toUpperCase(),
);

const amountLabel = computed(() =>
    form.operation === 'set_balance' ? `Saldo real (${currencyLabel.value})` : `Valor (${currencyLabel.value})`,
);

const knownFields = new Set(['operation', 'amount', 'on_date', 'notes']);
const otherErrors = computed(() =>
    Object.entries(form.errors)
        .filter(([field]) => !knownFields.has(field))
        .map(([, message]) => message),
);

function submit() {
    form.transform((data) => ({
        operation: data.operation,
        amount: parseDecimalBR(data.amount),
        on_date: data.on_date,
        notes: data.notes.trim() || null,
    })).post(`/accounts/${props.account.id}/balance`, {
        preserveScroll: true,
        onSuccess: () => {
            form.reset('amount', 'notes');
            emit('saved');
        },
    });
}
</script>

<template>
    <div v-if="valuesHidden" class="space-y-4">
        <p class="text-sm text-secondary">Mostre os valores para movimentar o saldo desta conta.</p>
        <button type="button" class="btn btn-control min-h-11 w-full" @click="emit('cancel')">Voltar</button>
    </div>

    <form v-else class="dialog-form" @submit.prevent="submit">
        <div role="group" aria-label="Tipo de movimentação" class="flex flex-wrap gap-2">
            <button
                v-for="(label, op) in balanceOperations"
                :key="op"
                type="button"
                class="btn !h-11 flex-1 px-3 !text-sm"
                :class="form.operation === op ? 'btn-action' : 'btn-control'"
                :aria-pressed="form.operation === op"
                @click="form.operation = op"
            >
                {{ label }}
            </button>
        </div>

        <label>
            {{ amountLabel }}
            <input
                v-model="form.amount"
                inputmode="decimal"
                autocomplete="off"
                placeholder="0,00"
                class="field"
                required
                :aria-invalid="!!form.errors.amount"
            />
            <span v-if="form.errors.amount" role="alert" class="text-sm text-negative">{{ form.errors.amount }}</span>
        </label>

        <label>
            Data
            <input v-model="form.on_date" type="date" class="field" required :aria-invalid="!!form.errors.on_date" />
            <span v-if="form.errors.on_date" role="alert" class="text-sm text-negative">{{ form.errors.on_date }}</span>
        </label>

        <label>
            Observação (opcional)
            <input
                v-model="form.notes"
                class="field"
                maxlength="2000"
                placeholder="Ex.: Transferência, rendimento, conferência"
                :aria-invalid="!!form.errors.notes"
            />
            <span v-if="form.errors.notes" role="alert" class="text-sm text-negative">{{ form.errors.notes }}</span>
        </label>

        <p class="text-xs leading-relaxed text-secondary">
            <template v-if="form.operation === 'set_balance'">
                {{
                    hasBalance
                        ? 'Lança um ajuste automático pela diferença entre o saldo atual e o saldo real informado.'
                        : 'Cria o lançamento de saldo inicial com o valor informado.'
                }}
            </template>
            <template v-else>
                Cada movimentação cria um lançamento no histórico da conta, sem sobrescrever o saldo.
            </template>
        </p>

        <p v-for="message in otherErrors" :key="message" role="alert" class="text-sm text-negative">{{ message }}</p>

        <div class="flex flex-col gap-2">
            <button type="submit" :disabled="form.processing" class="btn btn-action w-full">
                Registrar {{ balanceOperations[form.operation].toLowerCase() }}
            </button>
            <button type="button" class="btn btn-control w-full" @click="emit('cancel')">Voltar</button>
        </div>
    </form>
</template>
