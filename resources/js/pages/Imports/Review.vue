<script setup lang="ts">
import { router } from '@inertiajs/vue3';
import { reactive } from 'vue';

import AppLayout from '@/layouts/AppLayout.vue';
import { valuesHidden } from '@/lib/privacy';
import { investmentKinds, transactionKinds } from '@/lib/labels';

interface Row {
    id: number;
    line: number;
    raw: Record<string, string>;
    message: string | null;
}

const props = defineProps<{ rows: Row[]; assets: Array<{ id: number; symbol: string }> }>();

// Escolha de cada linha antes de enviar: tipo e (opcional) ativo.
const choices = reactive(
    Object.fromEntries(props.rows.map((row) => [row.id, { kind: '', asset_id: '' }])) as Record<
        number,
        { kind: string; asset_id: string }
    >,
);

function resolve(row: Row, ignore = false) {
    const choice = choices[row.id];
    router.post(
        `/import-rows/${row.id}/resolve`,
        ignore
            ? { kind: null, asset_id: null }
            : { kind: choice.kind, asset_id: choice.asset_id === '' ? null : Number(choice.asset_id) },
        { preserveScroll: true },
    );
}

const input = 'field';
</script>

<template>
    <AppLayout title="Revisar linhas importadas">
        <p v-if="rows.length === 0" class="text-sm text-secondary">Nada para revisar.</p>
        <ul>
            <li v-for="row in rows" :key="row.id" class="row py-5 text-sm">
                <p class="text-[16px] font-[600] tracking-[-0.4px]">
                    {{ row.raw['Movimentação'] }} · {{ row.raw['Produto'] }} · {{ row.raw['Data'] }}
                </p>
                <p v-if="!valuesHidden" class="text-secondary">
                    Qtd. {{ row.raw['Quantidade'] }} · Preço {{ row.raw['Preço unitário'] }} · Valor
                    {{ row.raw['Valor da Operação'] }}
                </p>
                <p v-if="row.message && !valuesHidden" class="mb-2 text-xs text-negative">{{ row.message }}</p>
                <div class="flex flex-wrap gap-2">
                    <select v-model="choices[row.id].kind" :class="input">
                        <option value="" disabled>Tipo do lançamento</option>
                        <option
                            v-for="(label, value) in choices[row.id].asset_id ? investmentKinds : transactionKinds"
                            :key="value"
                            :value="value"
                        >
                            {{ label }}
                        </option>
                    </select>
                    <select v-model="choices[row.id].asset_id" :class="input">
                        <option value="">Ativo pelo código da planilha</option>
                        <option v-for="a in assets" :key="a.id" :value="a.id">{{ a.symbol }}</option>
                    </select>
                    <button
                        type="button"
                        :disabled="choices[row.id].kind === ''"
                        class="btn btn-action"
                        @click="resolve(row)"
                    >
                        Criar lançamento
                    </button>
                    <button type="button" class="btn btn-control" @click="resolve(row, true)">Ignorar</button>
                </div>
            </li>
        </ul>
    </AppLayout>
</template>
