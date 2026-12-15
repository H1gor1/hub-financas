<script setup lang="ts">
import { useForm } from '@inertiajs/vue3';

import LoadingSpinner from '@/components/LoadingSpinner.vue';
import MoneyInput from '@/components/MoneyInput.vue';
import { valuesHidden } from '@/lib/privacy';
import { notify } from '@/lib/toast';
import { cardKinds, type MealCard } from './types';

const props = defineProps<{ card: MealCard | null }>();
const emit = defineEmits<{ saved: []; cancel: [] }>();

const form = useForm({
    name: props.card?.name ?? '',
    issuer: props.card?.issuer ?? '',
    kind: props.card?.kind ?? 'food',
    expected_amount: props.card?.expected_amount ?? '',
    recharge_day: props.card?.recharge_day ?? 1,
    active: props.card?.active ?? true,
});

function submit() {
    form.transform((data) => ({
        ...data,
        expected_amount: data.expected_amount === '' ? null : data.expected_amount,
    }));
    if (props.card) {
        form.patch(`/meal-cards/${props.card.id}`, {
            preserveScroll: true,
            onSuccess: () => {
                notify('Cartão atualizado');
                emit('saved');
            },
        });
    } else {
        form.post('/meal-cards', {
            onSuccess: () => {
                notify('Cartão criado');
                emit('saved');
            },
        });
    }
}
</script>

<template>
    <form class="grid max-w-xl gap-4" @submit.prevent="submit">
        <label class="grid gap-1.5 text-sm">
            Nome
            <input
                v-model="form.name"
                class="field min-h-11"
                required
                maxlength="120"
                placeholder="Ex.: VR Alimentação"
                :aria-invalid="!!form.errors.name"
            />
            <span v-if="form.errors.name" role="alert" class="text-sm text-negative">{{ form.errors.name }}</span>
        </label>
        <label class="grid gap-1.5 text-sm">
            Emissor
            <input
                v-model="form.issuer"
                class="field min-h-11"
                required
                maxlength="120"
                :aria-invalid="!!form.errors.issuer"
            />
            <span v-if="form.errors.issuer" role="alert" class="text-sm text-negative">{{ form.errors.issuer }}</span>
        </label>
        <label class="grid gap-1.5 text-sm">
            Tipo
            <select v-model="form.kind" class="field min-h-11" :aria-invalid="!!form.errors.kind">
                <option v-for="(label, value) in cardKinds" :key="value" :value="value">{{ label }}</option>
            </select>
            <span v-if="form.errors.kind" role="alert" class="text-sm text-negative">{{ form.errors.kind }}</span>
        </label>
        <div class="grid grid-cols-2 gap-3 max-[360px]:grid-cols-1">
            <label class="grid min-w-0 gap-1.5 text-sm">
                Recarga prevista (R$)
                <MoneyInput
                    v-model="form.expected_amount"
                    :masked="valuesHidden"
                    class="min-h-11 w-full"
                    required
                    :aria-invalid="!!form.errors.expected_amount"
                />
                <span v-if="form.errors.expected_amount" role="alert" class="text-sm text-negative">{{
                    form.errors.expected_amount
                }}</span>
            </label>
            <label class="grid min-w-0 gap-1.5 text-sm">
                Dia da recarga
                <input
                    v-model="form.recharge_day"
                    type="number"
                    inputmode="numeric"
                    min="1"
                    max="31"
                    required
                    class="field min-h-11 w-full"
                    :aria-invalid="!!form.errors.recharge_day"
                />
                <span v-if="form.errors.recharge_day" role="alert" class="text-sm text-negative">{{
                    form.errors.recharge_day
                }}</span>
            </label>
        </div>
        <label class="flex min-h-11 items-center gap-2 text-sm">
            <input v-model="form.active" type="checkbox" class="size-5" />
            Cartão ativo
        </label>
        <div class="flex flex-wrap gap-2">
            <button
                type="submit"
                :disabled="form.processing"
                :aria-busy="form.processing || undefined"
                class="btn btn-action min-h-11"
            >
                <LoadingSpinner v-if="form.processing" />
                {{ form.processing ? 'Salvando…' : 'Salvar cartão' }}
            </button>
            <button type="button" class="btn btn-control min-h-11" @click="emit('cancel')">Cancelar</button>
        </div>
    </form>
</template>
