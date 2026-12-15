<script setup lang="ts">
import { Link, useForm } from '@inertiajs/vue3';
import { computed } from 'vue';
import { parseDecimalBR } from '@/components/grid/columns';
import type { Entry, Options } from '@/lib/dashboard';
import { investmentKinds, transactionKinds } from '@/lib/labels';
import { valuesHidden } from '@/lib/privacy';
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
    gross_amount: entry?.gross_amount ?? '',
    quantity: entry?.quantity ?? '',
    unit_price: entry?.unit_price ?? '',
    fees: entry?.fees ?? '0',
    ratio: entry?.ratio ?? '',
});
const cashOnly = computed(() => ['contribution', 'withdrawal', 'balance_adjustment'].includes(form.kind));
const trade = computed(() => ['buy', 'sell'].includes(form.kind));
const split = computed(() => ['split', 'reverse_split'].includes(form.kind));
const position = computed(
    () =>
        trade.value ||
        ['bonus', 'position_adjustment'].includes(form.kind) ||
        (form.kind === 'initial_balance' && form.asset_id !== ''),
);
const requiredAsset = computed(
    () => trade.value || split.value || ['bonus', 'position_adjustment'].includes(form.kind),
);
const monetary = computed(() => !position.value && !split.value);
const initial = { ...form.data() };
function save() {
    const fields: Record<string, string | null> = { trade_date: form.trade_date, notes: form.notes.trim() || null };
    if (monetary.value) fields.gross_amount = parseDecimalBR(form.gross_amount);
    if (position.value) {
        fields.quantity = parseDecimalBR(form.quantity);
        fields.unit_price = parseDecimalBR(form.unit_price);
    }
    if (trade.value) fields.fees = parseDecimalBR(form.fees) ?? '0';
    if (split.value) fields.ratio = parseDecimalBR(form.ratio);
    const options = { preserveScroll: true, onSuccess: () => emit('close') };
    if (entry) {
        const changed = Object.fromEntries(
            Object.entries(fields).filter(
                ([key]) => form.data()[key as keyof typeof initial] !== initial[key as keyof typeof initial],
            ),
        );
        form.transform(() => changed).patch(`/transactions/${entry.id}`, options);
    } else {
        form.transform(() => ({
            ...fields,
            account_id: form.account_id,
            kind: form.kind,
            asset_id: cashOnly.value ? null : form.asset_id || null,
        })).post('/transactions', options);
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
            <label v-if="monetary"
                >Valor em reais<input
                    v-model="form.gross_amount"
                    inputmode="decimal"
                    required
                    class="field"
                    placeholder="0,00"
            /></label>
            <template v-if="position">
                <label>Quantidade<input v-model="form.quantity" inputmode="decimal" required class="field" /></label>
                <label
                    >Preço unitário em reais<input
                        v-model="form.unit_price"
                        inputmode="decimal"
                        :required="form.kind !== 'bonus'"
                        class="field"
                /></label>
            </template>
            <label v-if="trade">Custos em reais<input v-model="form.fees" inputmode="decimal" class="field" /></label>
            <label v-if="split">Fator<input v-model="form.ratio" inputmode="decimal" class="field" required /></label>
            <label
                >Descrição opcional<input
                    v-model="form.notes"
                    maxlength="2000"
                    class="field"
                    placeholder="Como identificar esta transação?"
            /></label>
            <p v-for="(error, key) in form.errors" :key="key" class="text-sm text-negative" role="alert">{{ error }}</p>
            <button type="submit" :disabled="form.processing" class="btn btn-action">Salvar transação</button>
        </form>
    </PanelDialog>
</template>
