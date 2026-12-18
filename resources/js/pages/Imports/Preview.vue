<script setup lang="ts">
import { Link, router } from '@inertiajs/vue3';
import { computed, ref } from 'vue';

import LoadingSpinner from '@/components/LoadingSpinner.vue';
import AppLayout from '@/layouts/AppLayout.vue';
import { formatDate, formatQuantity } from '@/lib/format';
import { importKinds, rowActions } from '@/lib/labels';
import { MASKED_QUANTITY, valuesHidden } from '@/lib/privacy';
import { notify } from '@/lib/toast';

interface Batch {
    id: number;
    kind: string;
    file_name: string;
    status: string;
    summary: {
        counts?: Record<string, number>;
        already_confirmed?: boolean;
        skipped_totals?: number;
        ignored_sheets?: string[];
    };
}

interface Row {
    id: number;
    line: number;
    raw: Record<string, string>;
    action: string;
    message: string | null;
    review_status: string | null;
}

interface Divergence {
    code: string;
    b3_quantity: string;
    computed_quantity: string | null;
    matches: boolean;
    /** Última movimentação importada, quando o calculado é menor e a posição é mais nova. */
    missing_since: string | null;
}

const props = defineProps<{ batch: Batch; rows: Row[]; divergences: Divergence[] }>();

// O banco (jsonb) não guarda a ordem das chaves: mostramos na ordem da planilha da B3.
const sheetOrder = [
    'Entrada/Saída',
    'Data',
    'Movimentação',
    'Produto',
    'Código de Negociação',
    'Código',
    'Instituição',
    'Quantidade',
    'Preço unitário',
    'Preço de Fechamento',
    'Preço Atualizado CURVA',
    'Valor da Operação',
    'Valor Atualizado',
    'Valor Atualizado CURVA',
];
const position = (col: string) => {
    const index = sheetOrder.indexOf(col);
    return index === -1 ? sheetOrder.length : index;
};
const columns = computed(() => {
    const names = new Set(props.rows.flatMap((row) => Object.keys(row.raw)));
    return [...names].sort((a, b) => position(a) - position(b));
});
const isPreview = computed(() => props.batch.status === 'preview');
const tone: Record<string, string> = {
    new: 'text-positive',
    changed: 'text-ink',
    manual_conflict: 'text-ink',
    unrecognized: 'text-negative',
    error: 'text-negative',
    duplicate: 'text-secondary',
};

const confirming = ref(false);

function confirm() {
    confirming.value = true;
    router.post(
        `/imports/${props.batch.id}/confirm`,
        {},
        {
            preserveScroll: true,
            onSuccess: () => notify(`Importação confirmada · ${props.rows.length} linhas conferidas`),
            onFinish: () => {
                confirming.value = false;
            },
        },
    );
}
</script>

<template>
    <AppLayout :title="batch.file_name">
        <p class="mb-4 text-sm text-secondary">
            {{ importKinds[batch.kind] ?? batch.kind }} ·
            {{ isPreview ? 'prévia: nada foi gravado ainda' : 'confirmada' }}
            · <Link href="/imports" class="underline">voltar</Link>
        </p>

        <p v-if="batch.summary.already_confirmed" class="mb-4 text-sm text-negative">
            Este mesmo arquivo já foi confirmado antes. As linhas aparecem como "já importada" e não serão duplicadas.
        </p>

        <section v-if="batch.summary.ignored_sheets?.length" class="mb-4 text-sm">
            <h2 class="font-medium text-negative">Abas ignoradas</h2>
            <ul class="list-inside list-disc">
                <li v-for="sheet in batch.summary.ignored_sheets" :key="sheet">{{ sheet }}</li>
            </ul>
        </section>

        <dl v-if="batch.summary.counts" class="mb-6 flex flex-wrap gap-x-6 gap-y-1 text-sm">
            <div v-for="(count, action) in batch.summary.counts" :key="action">
                <dt class="inline text-secondary">{{ rowActions[action] ?? action }}:</dt>
                <dd class="num inline font-medium">{{ count }}</dd>
            </div>
        </dl>

        <section v-if="divergences.length" class="mb-8">
            <h2 class="section-title">Posição B3 × posição calculada</h2>
            <ul class="text-sm">
                <li
                    v-for="d in divergences"
                    :key="d.code"
                    :class="{ 'border-l-4 border-negative pl-3': !d.matches }"
                    class="row flex flex-wrap min-h-[56px] items-center gap-4 py-2"
                >
                    <span class="w-24 font-medium">{{ d.code }}</span>
                    <span class="num">B3: {{ valuesHidden ? MASKED_QUANTITY : formatQuantity(d.b3_quantity) }}</span>
                    <span class="num">
                        Calculado:
                        {{
                            d.computed_quantity === null
                                ? '—'
                                : valuesHidden
                                  ? MASKED_QUANTITY
                                  : formatQuantity(d.computed_quantity)
                        }}
                    </span>
                    <span :class="d.matches ? 'text-positive' : 'text-negative'">
                        {{ d.matches ? 'bate' : 'diverge' }}
                    </span>
                    <p v-if="d.missing_since" class="w-full text-secondary">
                        Movimentações depois de {{ formatDate(d.missing_since).slice(0, 5) }} ainda não importadas —
                        exporte a movimentação da B3 a partir dessa data e importe.
                    </p>
                </li>
            </ul>
        </section>

        <p v-if="valuesHidden" class="mb-6 text-secondary">Mostre os valores para conferir as linhas importadas.</p>
        <template v-else>
            <div class="mb-6 min-[801px]:hidden">
                <details v-for="row in rows" :key="row.id" class="row py-4">
                    <summary class="cursor-pointer">
                        Linha {{ row.line }} · {{ rowActions[row.action] ?? row.action }} ·
                        {{ row.raw['Código de Negociação'] || row.raw['Código'] || row.raw['Produto'] }}
                    </summary>
                    <p v-if="row.message" class="my-2 text-sm text-secondary">{{ row.message }}</p>
                    <dl class="mt-4 grid grid-cols-2 gap-3 text-sm">
                        <template v-for="(value, col) in row.raw" :key="col"
                            ><dt class="text-secondary">{{ col }}</dt>
                            <dd class="text-right wrap-anywhere">{{ value || '—' }}</dd></template
                        >
                    </dl>
                </details>
            </div>
            <div class="mb-6 overflow-x-auto max-[800px]:hidden">
                <table class="w-full text-left text-sm">
                    <thead class="text-secondary">
                        <tr>
                            <th class="py-2 pr-3 font-[510]">Linha</th>
                            <th class="py-2 pr-3 font-[510]">Situação</th>
                            <th v-for="col in columns" :key="col" class="py-2 pr-3 whitespace-nowrap">{{ col }}</th>
                        </tr>
                    </thead>
                    <tbody class="divide-y divide-divider">
                        <tr v-for="row in rows" :key="row.id">
                            <td class="num py-2 pr-3">{{ row.line }}</td>
                            <td class="py-2 pr-3">
                                <span :class="tone[row.action]">{{ rowActions[row.action] ?? row.action }}</span>
                                <span v-if="row.message" class="block text-xs text-secondary">{{ row.message }}</span>
                            </td>
                            <td v-for="col in columns" :key="col" class="py-2 pr-3 whitespace-nowrap">
                                {{ row.raw[col] }}
                            </td>
                        </tr>
                    </tbody>
                </table>
            </div>
        </template>
        <button
            v-if="isPreview"
            type="button"
            class="btn btn-action min-h-11"
            :disabled="confirming"
            :aria-busy="confirming || undefined"
            @click="confirm"
        >
            <LoadingSpinner v-if="confirming" />
            <span aria-live="polite">{{
                confirming ? `Confirmando ${rows.length} linhas…` : 'Confirmar importação'
            }}</span>
        </button>
    </AppLayout>
</template>
