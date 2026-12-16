<script setup lang="ts">
import { Link, router } from '@inertiajs/vue3';
import { computed, ref } from 'vue';

import LoadingSpinner from '@/components/LoadingSpinner.vue';
import AppLayout from '@/layouts/AppLayout.vue';
import { formatBRL, formatDate, formatSigned } from '@/lib/format';
import { movementCategories, movementKinds, rowActions } from '@/lib/labels';
import { money, valuesHidden } from '@/lib/privacy';
import { notify } from '@/lib/toast';

interface BalanceCheckPreview {
    as_of_date: string;
    opening_balance: string | null;
    reported_balance: string;
    file_net_sum: string;
    computed_balance: string;
    difference: string;
}

interface BatchSummary {
    upload_group_id: string;
    format_label: string;
    suggested_account: {
        institution_name: string;
        account_name: string;
        account_kind: string;
    };
    period_start: string | null;
    period_end: string | null;
    counts: Record<string, number>;
    internal_transfers: number;
    already_confirmed: boolean;
    warnings: string[];
    balance_check: BalanceCheckPreview | null;
}

interface Batch {
    id: number;
    account_id: number | null;
    file_name: string;
    status: string;
    summary: BatchSummary;
}

interface ParsedCandidate {
    posted_on: string;
    amount: string;
    kind: string;
    description_normalized: string;
    category: string | null;
    installment_number: number | null;
    installment_total: number | null;
    is_internal_transfer: boolean;
    counterparty: string | null;
}

interface Row {
    id: number;
    line: number;
    action: string;
    message: string | null;
    parsed: ParsedCandidate | null;
}

interface BatchWithRows {
    batch: Batch;
    rows: Row[];
}

const props = defineProps<{
    primary_batch: Batch;
    items: BatchWithRows[];
    group_id: string | null;
}>();

const activeFilter = ref<'all' | 'new' | 'transfer' | 'duplicate' | 'error'>('all');
const confirming = ref(false);

const hasPending = computed(() => props.items.some((item) => item.batch.status === 'preview'));

const totals = computed(() => {
    let newCount = 0;
    let dupCount = 0;
    let changedCount = 0;
    let transferCount = 0;
    let errorCount = 0;
    for (const item of props.items) {
        const c = item.batch.summary.counts ?? {};
        newCount += c.new ?? 0;
        dupCount += c.duplicate ?? 0;
        changedCount += c.changed ?? 0;
        errorCount += c.error ?? 0;
        transferCount += item.batch.summary.internal_transfers ?? 0;
    }
    return { newCount, dupCount, changedCount, transferCount, errorCount };
});

function filteredRows(rows: Row[]): Row[] {
    if (activeFilter.value === 'all') return rows;
    if (activeFilter.value === 'transfer') {
        return rows.filter((r) => r.parsed?.is_internal_transfer);
    }
    return rows.filter((r) => r.action === activeFilter.value);
}

function confirmImport() {
    confirming.value = true;
    router.post(
        `/statements/imports/${props.primary_batch.id}/confirm`,
        {},
        {
            preserveScroll: true,
            onSuccess: () => notify('Importação confirmada e transferências pareadas'),
            onFinish: () => {
                confirming.value = false;
            },
        },
    );
}

function isZero(v: string | null | undefined): boolean {
    if (!v) return true;
    return Number(v) === 0;
}
</script>

<template>
    <AppLayout :title="items.length > 1 ? `Prévia (${items.length} arquivos)` : primary_batch.file_name">
        <p class="mb-6 text-sm text-secondary">
            {{ hasPending ? 'Prévia: nenhuma movimentação foi gravada ainda.' : 'Importação confirmada.' }} ·
            <Link href="/statements/imports" class="underline underline-offset-4">Importar mais</Link> ·
            <Link href="/statements" class="underline underline-offset-4">Ir para extratos</Link>
        </p>

        <!-- Cartões resumo -->
        <div class="mb-6 grid grid-cols-2 gap-3 sm:grid-cols-4">
            <div class="rounded-[18px] border border-divider p-4">
                <p class="text-xs text-secondary">Novos</p>
                <p class="num mt-1 text-2xl font-semibold text-positive">{{ totals.newCount }}</p>
            </div>
            <div class="rounded-[18px] border border-divider p-4">
                <p class="text-xs text-secondary">Transferências internas</p>
                <p class="num mt-1 text-2xl font-semibold">{{ totals.transferCount }}</p>
            </div>
            <div class="rounded-[18px] border border-divider p-4">
                <p class="text-xs text-secondary">Duplicados (descartados)</p>
                <p class="num mt-1 text-2xl font-semibold text-secondary">{{ totals.dupCount }}</p>
            </div>
            <div class="rounded-[18px] border border-divider p-4">
                <p class="text-xs text-secondary">Alterados / Erros</p>
                <p class="num mt-1 text-2xl font-semibold" :class="totals.errorCount ? 'text-negative' : ''">
                    {{ totals.changedCount + totals.errorCount }}
                </p>
            </div>
        </div>

        <!-- Barra de confirmação e filtros -->
        <div class="mb-8 flex flex-wrap items-center justify-between gap-3">
            <div class="flex flex-wrap gap-2">
                <button
                    v-for="tab in [
                        { key: 'all', label: 'Todos' },
                        { key: 'new', label: 'Novos' },
                        { key: 'transfer', label: 'Transferências' },
                        { key: 'duplicate', label: 'Duplicados' },
                        { key: 'error', label: 'Erros' },
                    ] as const"
                    :key="tab.key"
                    type="button"
                    class="btn min-h-10 !px-4 !text-xs"
                    :class="activeFilter === tab.key ? 'btn-action' : 'btn-control'"
                    @click="activeFilter = tab.key"
                >
                    {{ tab.label }}
                </button>
            </div>

            <button
                v-if="hasPending"
                type="button"
                class="btn btn-action min-h-11"
                :disabled="confirming"
                :aria-busy="confirming || undefined"
                @click="confirmImport"
            >
                <LoadingSpinner v-if="confirming" />
                <span aria-live="polite">
                    {{
                        confirming
                            ? 'Confirmando importação…'
                            : items.length > 1
                              ? `Confirmar ${items.length} arquivos`
                              : 'Confirmar importação'
                    }}
                </span>
            </button>
        </div>

        <!-- Lista por arquivo -->
        <div class="space-y-6">
            <article
                v-for="{ batch, rows } in items"
                :key="batch.id"
                class="overflow-hidden rounded-[20px] border border-divider"
            >
                <header class="border-b border-divider px-5 py-4">
                    <div class="flex flex-wrap items-start justify-between gap-2">
                        <div>
                            <h2 class="text-base font-semibold">{{ batch.file_name }}</h2>
                            <p class="mt-0.5 text-xs text-secondary">
                                {{ batch.summary.format_label }} · {{ batch.summary.suggested_account.account_name }}
                                <span v-if="!batch.account_id"> (conta será criada ao confirmar)</span>
                                <template v-if="batch.summary.period_start && batch.summary.period_end">
                                    · {{ formatDate(batch.summary.period_start) }} a
                                    {{ formatDate(batch.summary.period_end) }}
                                </template>
                            </p>
                        </div>
                        <span
                            class="rounded-full bg-control px-3 py-1 text-xs font-medium"
                            :class="batch.status === 'confirmed' ? 'text-positive' : 'text-secondary'"
                        >
                            {{ batch.status === 'confirmed' ? 'Confirmado' : 'Prévia' }}
                        </span>
                    </div>

                    <p v-if="batch.summary.already_confirmed" class="mt-2 text-xs text-negative">
                        Este mesmo arquivo já foi confirmado antes. Lançamentos repetidos serão ignorados.
                    </p>

                    <div
                        v-if="batch.summary.balance_check"
                        class="mt-3 flex flex-wrap items-center gap-x-5 gap-y-1 rounded-xl bg-control px-3.5 py-2.5 text-xs"
                    >
                        <span>
                            Saldo arquivo ({{ formatDate(batch.summary.balance_check.as_of_date) }}):
                            <strong class="num">{{
                                money(formatBRL(batch.summary.balance_check.reported_balance))
                            }}</strong>
                        </span>
                        <span>
                            Calculado:
                            <strong class="num">{{
                                money(formatBRL(batch.summary.balance_check.computed_balance))
                            }}</strong>
                        </span>
                        <span
                            :class="isZero(batch.summary.balance_check.difference) ? 'text-positive' : 'text-negative'"
                        >
                            Diferença:
                            <strong class="num">{{
                                money(formatSigned(batch.summary.balance_check.difference, 'money'))
                            }}</strong>
                        </span>
                    </div>

                    <ul v-if="batch.summary.warnings?.length" class="mt-2 list-inside list-disc text-xs text-negative">
                        <li v-for="(warning, idx) in batch.summary.warnings" :key="idx">{{ warning }}</li>
                    </ul>
                </header>

                <p v-if="valuesHidden" class="px-5 py-4 text-sm text-secondary">
                    Mostre os valores para conferir os lançamentos desta prévia.
                </p>
                <p v-else-if="!filteredRows(rows).length" class="px-5 py-4 text-sm text-secondary">
                    Nenhum lançamento neste filtro.
                </p>
                <ul v-else class="divide-y divide-divider">
                    <li
                        v-for="row in filteredRows(rows)"
                        :key="row.id"
                        class="flex flex-wrap items-center justify-between gap-3 px-5 py-3 text-sm"
                    >
                        <div class="min-w-0 flex-1">
                            <p class="flex flex-wrap items-center gap-1.5 font-medium">
                                <span class="truncate">{{
                                    row.parsed?.description_normalized ?? `Linha ${row.line}`
                                }}</span>
                                <span
                                    class="rounded-full bg-control px-2 py-0.5 text-[11px] font-medium"
                                    :class="
                                        row.action === 'new'
                                            ? 'text-positive'
                                            : row.action === 'error'
                                              ? 'text-negative'
                                              : 'text-secondary'
                                    "
                                >
                                    {{ rowActions[row.action] ?? row.action }}
                                </span>
                                <span
                                    v-if="row.parsed?.is_internal_transfer"
                                    class="rounded-full bg-control px-2 py-0.5 text-[11px] font-medium text-secondary"
                                >
                                    Transf. interna
                                </span>
                                <span
                                    v-if="row.parsed?.installment_number && row.parsed?.installment_total"
                                    class="rounded-full bg-control px-2 py-0.5 text-[11px] font-medium text-secondary"
                                >
                                    {{ row.parsed.installment_number }}/{{ row.parsed.installment_total }}
                                </span>
                            </p>
                            <p class="mt-0.5 text-xs text-secondary">
                                <template v-if="row.parsed">
                                    {{ formatDate(row.parsed.posted_on) }} ·
                                    {{
                                        row.parsed.category
                                            ? (movementCategories[row.parsed.category] ?? row.parsed.category)
                                            : (movementKinds[row.parsed.kind] ?? row.parsed.kind)
                                    }}
                                </template>
                                <template v-if="row.message"> · {{ row.message }}</template>
                            </p>
                        </div>
                        <span
                            v-if="row.parsed"
                            class="num shrink-0 font-semibold"
                            :class="
                                row.parsed.is_internal_transfer
                                    ? 'text-secondary'
                                    : !row.parsed.amount.startsWith('-')
                                      ? 'text-positive'
                                      : ''
                            "
                        >
                            {{ formatSigned(row.parsed.amount, 'money') }}
                        </span>
                    </li>
                </ul>
            </article>
        </div>
    </AppLayout>
</template>
