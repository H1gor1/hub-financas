<script setup lang="ts">
import { useForm } from '@inertiajs/vue3';

import { parseDecimalBR } from '@/components/grid/columns';
import { valuesHidden } from '@/lib/privacy';
import { cardKinds, type MealCard } from './types';

const props = defineProps<{ card: MealCard | null }>();
const emit = defineEmits<{ saved: []; cancel: [] }>();

const form = useForm({
    name: props.card?.name ?? '',
    issuer: props.card?.issuer ?? '',
    kind: props.card?.kind ?? 'food',
    expected_amount: props.card?.expected_amount.replace('.', ',') ?? '',
    recharge_day: props.card?.recharge_day ?? 1,
    active: props.card?.active ?? true,
});

function submit() {
    form.transform((data) => ({
        ...data,
        expected_amount: parseDecimalBR(data.expected_amount),
    }));
    if (props.card) {
        form.patch(`/meal-cards/${props.card.id}`, { preserveScroll: true, onSuccess: () => emit('saved') });
    } else {
        form.post('/meal-cards', { onSuccess: () => emit('saved') });
    }
}
</script>

<template>
    <form class="grid max-w-xl gap-4" @submit.prevent="submit">
        <h2 class="section-title !mb-0">{{ card ? 'Editar cartão' : 'Novo cartão' }}</h2>
        <label class="grid gap-1.5 text-sm">
            Nome
            <input
                v-model="form.name"
                class="field min-h-11"
                required
                maxlength="120"
                placeholder="Ex.: VR Alimentação"
            />
        </label>
        <label class="grid gap-1.5 text-sm">
            Emissor
            <input v-model="form.issuer" class="field min-h-11" required maxlength="120" />
        </label>
        <label class="grid gap-1.5 text-sm">
            Tipo
            <select v-model="form.kind" class="field min-h-11">
                <option v-for="(label, value) in cardKinds" :key="value" :value="value">{{ label }}</option>
            </select>
        </label>
        <div class="grid grid-cols-2 gap-3">
            <label class="grid min-w-0 gap-1.5 text-sm">
                Recarga prevista (R$)
                <input
                    v-model="form.expected_amount"
                    :type="valuesHidden ? 'password' : 'text'"
                    inputmode="decimal"
                    autocomplete="off"
                    class="field min-h-11 w-full"
                    required
                    placeholder="0,00"
                />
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
                />
            </label>
        </div>
        <label class="flex min-h-11 items-center gap-2 text-sm">
            <input v-model="form.active" type="checkbox" />
            Cartão ativo
        </label>
        <ul v-if="form.hasErrors" role="alert" class="grid gap-1 text-sm text-negative">
            <li v-for="(message, field) in form.errors" :key="field">{{ message }}</li>
        </ul>
        <div class="flex flex-wrap gap-2">
            <button type="submit" :disabled="form.processing" class="btn btn-action min-h-11">Salvar cartão</button>
            <button type="button" class="btn btn-control min-h-11" @click="emit('cancel')">Cancelar</button>
        </div>
    </form>
</template>
