<script setup lang="ts">
import { Link, useForm } from '@inertiajs/vue3';
import { computed } from 'vue';

import DecimalInput from '@/components/DecimalInput.vue';
import LoadingSpinner from '@/components/LoadingSpinner.vue';
import MoneyInput from '@/components/MoneyInput.vue';
import type { Entry, Options } from '@/lib/dashboard';
import { investmentKinds, transactionKinds } from '@/lib/labels';
import { valuesHidden } from '@/lib/privacy';
import { notify } from '@/lib/toast';
import { canonicalInput, fieldLabels, numericFields, transactionFields } from '@/lib/transaction-form';
import PanelDialog from './PanelDialog.vue';

const props = defineProps<Options & { entry?: Entry }>();
const emit = defineEmits<{ close: [] }>();
const entry = props.entry;
const kinds = entry?.asset_id == null ? transactionKinds : investmentKinds;
const form = useForm({
    kind: entry?.kind ?? 'contribution',
    account_id: entry?.account_id ?? props.accounts[0]?.id,
    asset_id: entry?.asset_id ?? '',
    trade_date: entry?.trade_date ?? props.today,
    notes: entry?.notes ?? '',
    gross_amount: canonicalInput(entry?.gross_amount),
    quantity: canonicalInput(entry?.quantity),
    unit_price: canonicalInput(entry?.unit_price),
    fees: canonicalInput(entry?.fees ?? '0'),
    ratio: canonicalInput(entry?.ratio),
});
const cashOnly = computed(() => ['contribution', 'withdrawal', 'balance_adjustment'].includes(form.kind));
const requiredAsset = computed(() =>
    ['buy', 'sell', 'split', 'reverse_split', 'bonus', 'position_adjustment'].includes(form.kind),
);
const inputs = computed(() => numericFields(form, entry));
const otherErrors = computed(() =>
    Object.entries(form.errors)
        .filter(([key]) => !inputs.value.includes(key as (typeof inputs.value)[number]))
        .map(([, message]) => message),
);

function isMoneyField(key: (typeof inputs.value)[number]): boolean {
    return key === 'gross_amount' || key === 'unit_price' || key === 'fees';
}

function save() {
    const fields = transactionFields(form, entry, { canonical: true });
    if (entry) {
        if (!Object.keys(fields).length) return emit('close');
        form.transform(() => fields).patch(`/transactions/${entry.id}`, {
            preserveScroll: true,
            onSuccess: () => {
                notify('Transação atualizada');
                emit('close');
            },
        });
    } else {
        form.transform(() => ({
            ...fields,
            account_id: form.account_id,
            kind: form.kind,
            asset_id: cashOnly.value ? null : form.asset_id || null,
        })).post('/transactions', {
            preserveScroll: true,
            onSuccess: () => {
                notify('Transação registrada');
                emit('close');
            },
        });
    }
}
</script>
<template>
    <PanelDialog :title="entry ? 'Editar transação' : 'Nova transação'" @close="emit('close')">
        <p v-if="valuesHidden">Mostre os valores para preencher a transação.</p>
        <p v-else-if="!accounts.length">
            Primeiro, <Link href="/accounts" class="underline">cadastre uma conta</Link> para registrar suas transações.
        </p>
        <form v-else class="dialog-form" @submit.prevent="save">
            <label
                >Tipo<select v-model="form.kind" class="field" :disabled="!!entry">
                    <option v-for="(name, key) in kinds" :key="key" :value="key">{{ name }}</option>
                </select></label
            >
            <label
                >Conta<select v-model="form.account_id" class="field" required :disabled="!!entry">
                    <option v-for="a in accounts" :key="a.id" :value="a.id">{{ a.name }}</option>
                </select></label
            >
            <label v-if="!cashOnly"
                >Ativo<select v-model="form.asset_id" class="field" :disabled="!!entry" :required="requiredAsset">
                    <option value="">{{ requiredAsset ? 'Escolha um ativo' : 'Sem ativo' }}</option>
                    <option v-for="a in assets" :key="a.id" :value="a.id">{{ a.symbol }}</option>
                </select></label
            >
            <Link v-if="requiredAsset && !assets.length" href="/assets" class="underline">Cadastrar ativo</Link>
            <label>Data<input v-model="form.trade_date" type="date" required class="field" /></label>
            <label v-for="key in inputs" :key="key">
                {{ fieldLabels[key] }}
                <MoneyInput
                    v-if="isMoneyField(key)"
                    v-model="form[key]"
                    :allow-negative="key === 'gross_amount' && form.kind === 'balance_adjustment'"
                    :required="key !== 'fees' && !(key === 'unit_price' && form.kind === 'bonus')"
                    :aria-invalid="!!form.errors[key]"
                />
                <DecimalInput
                    v-else
                    v-model="form[key]"
                    :max-decimals="key === 'ratio' ? 6 : 8"
                    :placeholder="key === 'ratio' ? '2' : '0'"
                    required
                    :aria-invalid="!!form.errors[key]"
                />
                <span v-if="form.errors[key]" role="alert" class="text-sm text-negative">{{ form.errors[key] }}</span>
            </label>
            <label
                >Descrição opcional<input
                    v-model="form.notes"
                    maxlength="2000"
                    class="field"
                    placeholder="Como identificar esta transação?"
            /></label>
            <p v-for="error in otherErrors" :key="error" class="text-sm text-negative" role="alert">{{ error }}</p>
            <button
                type="submit"
                :disabled="form.processing"
                :aria-busy="form.processing || undefined"
                class="btn btn-action"
            >
                <LoadingSpinner v-if="form.processing" />
                {{ form.processing ? 'Salvando…' : 'Salvar transação' }}
            </button>
        </form>
    </PanelDialog>
</template>
