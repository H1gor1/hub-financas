<script setup lang="ts">
import { router } from '@inertiajs/vue3';
import { reactive } from 'vue';

import AppLayout from '@/layouts/AppLayout.vue';
import { transactionKinds } from '@/lib/labels';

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

const input = 'rounded border border-line bg-surface px-2 py-1 text-sm';
</script>

<template>
    <AppLayout title="Revisar linhas importadas">
        <p v-if="rows.length === 0" class="text-sm text-muted">Nada para revisar.</p>
        <ul class="divide-y divide-line">
            <li v-for="row in rows" :key="row.id" class="py-4 text-sm">
                <p class="font-medium">
                    {{ row.raw['Movimentação'] }} · {{ row.raw['Produto'] }} · {{ row.raw['Data'] }}
                </p>
                <p class="text-muted">
                    Qtd. {{ row.raw['Quantidade'] }} · Preço {{ row.raw['Preço unitário'] }} · Valor
                    {{ row.raw['Valor da Operação'] }}
                </p>
                <p v-if="row.message" class="mb-2 text-xs text-negative">{{ row.message }}</p>
                <div class="flex flex-wrap gap-2">
                    <select v-model="choices[row.id].kind" :class="input">
                        <option value="" disabled>Tipo do lançamento</option>
                        <option v-for="(label, value) in transactionKinds" :key="value" :value="value">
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
                        class="rounded border border-accent px-3 py-1 text-accent disabled:opacity-40"
                        @click="resolve(row)"
                    >
                        Criar lançamento
                    </button>
                    <button type="button" class="rounded border border-line px-3 py-1" @click="resolve(row, true)">
                        Ignorar
                    </button>
                </div>
            </li>
        </ul>
    </AppLayout>
</template>
