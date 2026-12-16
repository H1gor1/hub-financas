<script setup lang="ts">
import { Link, router, useForm } from '@inertiajs/vue3';
import { computed, ref, watch } from 'vue';

import HeroSummary from '@/components/HeroSummary.vue';
import NetWorthBadge from '@/components/accounts/NetWorthBadge.vue';
import Initials from '@/components/Initials.vue';
import LoadingSpinner from '@/components/LoadingSpinner.vue';
import PanelDialog from '@/components/PanelDialog.vue';
import RollingValue from '@/components/RollingValue.vue';
import SaveButton from '@/components/SaveButton.vue';
import AppLayout from '@/layouts/AppLayout.vue';
import { relativeDate } from '@/lib/dashboard';
import { formatBRL, formatDate, formatSigned } from '@/lib/format';
import { accountKinds, movementCategories, movementKinds, movementSources, openingBalanceTitle } from '@/lib/labels';
import { showSaved } from '@/lib/motion';
import { money, valuesHidden } from '@/lib/privacy';
import { notify } from '@/lib/toast';

interface BalanceCheck {
    id: number;
    as_of_date: string;
    reported_balance: string;
    computed_balance: string;
    difference: string;
    notes: string | null;
}

interface AccountSummary {
    account_id: number;
    institution_name: string;
    account_name: string;
    account_kind: string;
    currency: string;
    bank_code: string | null;
    account_number: string | null;
    excluded_from_net_worth: boolean;
    total_count: number;
    inflows: string;
    outflows: string;
    internal_transfers_count: number;
    paired_transfers_count: number;
    computed_balance: string;
    pending_count: number;
    pending_balance: string;
    display_balance: string;
    latest_check: BalanceCheck | null;
}

interface StatementCycle {
    id: number;
    account_id: number;
    cycle_month: string;
    period_start: string | null;
    period_end: string | null;
    due_date: string | null;
    issued_on: string | null;
    reported_total: string | null;
    computed_total: string;
}

interface Movement {
    id: number;
    account_id: number;
    statement_id: number | null;
    source: string;
    status?: string;
    kind: string;
    posted_on: string;
    amount: string;
    currency: string;
    original_amount: string | null;
    original_currency: string | null;
    fx_rate: string | null;
    external_id: string | null;
    description_original: string;
    description_normalized: string;
    category: string | null;
    installment_number: number | null;
    installment_total: number | null;
    is_internal_transfer: boolean;
    transfer_group_id: string | null;
    counterparty: string | null;
    notes: string | null;
}

interface Filters {
    account_id: number | null;
    statement_id: number | null;
    filter: string;
    category: string;
    q: string;
}

const props = defineProps<{
    accounts: AccountSummary[];
    selected_account: AccountSummary | null;
    statements: StatementCycle[];
    selected_statement: StatementCycle | null;
    movements: { data: Movement[]; next_page_url: string | null; prev_page_url: string | null };
    filters: Filters;
    owner_name: string | null;
    today: string;
}>();

const bankAccounts = computed(() =>
    props.accounts.filter((a) => a.account_kind !== 'credit_card' && a.account_kind !== 'savings'),
);
const reserveAccounts = computed(() => props.accounts.filter((a) => a.account_kind === 'savings'));
const cardAccounts = computed(() => props.accounts.filter((a) => a.account_kind === 'credit_card'));

const searchQuery = ref(props.filters.q);
const selectedCategory = ref(props.filters.category);
watch(
    () => props.filters.q,
    (v) => {
        searchQuery.value = v;
    },
);
watch(
    () => props.filters.category,
    (v) => {
        selectedCategory.value = v;
    },
);

const filterPills = computed(() => {
    const pending = props.selected_account?.pending_count ?? 0;
    return [
        { key: '', label: 'Todos' },
        { key: 'income', label: 'Entradas' },
        { key: 'expense', label: 'Saídas' },
        { key: 'transfer', label: 'Transferências' },
        { key: 'installment', label: 'Parcelados' },
        { key: 'pending', label: pending > 0 ? `Pendentes (${pending})` : 'Pendentes' },
    ];
});

function visit(patch: Partial<Filters>) {
    const next: Record<string, string | number> = {};
    const merged: Filters = { ...props.filters, ...patch };
    if (merged.account_id) next.account_id = merged.account_id;
    if (merged.statement_id) next.statement_id = merged.statement_id;
    if (merged.filter) next.filter = merged.filter;
    if (merged.category) next.category = merged.category;
    if (merged.q.trim()) next.q = merged.q.trim();
    router.get('/statements', next, { preserveState: true, preserveScroll: true });
}

function selectAccount(accountId: number) {
    visit({ account_id: accountId, statement_id: null });
}

function selectStatement(statementId: number | null) {
    visit({ statement_id: statementId });
}

function submitSearch() {
    visit({ q: searchQuery.value, category: selectedCategory.value });
}

// Edição de movimentação selecionada
const kindByAccount = computed(() => new Map(props.accounts.map((a) => [a.account_id, a.account_kind])));

function isOpening(m: Movement): boolean {
    return m.category === 'opening_balance';
}

function movementTitle(m: Movement): string {
    return isOpening(m)
        ? openingBalanceTitle(m.description_normalized, kindByAccount.value.get(m.account_id))
        : m.description_normalized;
}

const selected = ref<Movement | null>(null);
const confirmingDelete = ref(false);
const deleting = ref(false);

const editForm = useForm({
    description_normalized: '',
    category: '',
    is_internal_transfer: false,
    notes: '',
});

function openMovement(movement: Movement) {
    selected.value = movement;
    confirmingDelete.value = false;
    editForm.description_normalized = movement.description_normalized;
    editForm.category = movement.category ?? '';
    editForm.is_internal_transfer = movement.is_internal_transfer;
    editForm.notes = movement.notes ?? '';
    editForm.clearErrors();
}

function closeMovement() {
    selected.value = null;
    confirmingDelete.value = false;
}

function saveMovement() {
    if (!selected.value) return;
    const id = selected.value.id;
    editForm
        .transform((data) => ({
            description_normalized: data.description_normalized.trim(),
            category: data.category || null,
            is_internal_transfer: data.is_internal_transfer,
            notes: data.notes.trim() || null,
        }))
        .patch(`/statements/movements/${id}`, {
            preserveScroll: true,
            onSuccess: async () => {
                await showSaved();
                notify('Movimentação atualizada');
                closeMovement();
            },
        });
}

function deleteMovement() {
    if (!selected.value) return;
    deleting.value = true;
    router.delete(`/statements/movements/${selected.value.id}`, {
        preserveScroll: true,
        onSuccess: () => {
            notify('Movimentação excluída', 'info');
            closeMovement();
        },
        onFinish: () => {
            deleting.value = false;
        },
    });
}

// Pareamento de transferências internas
const pairDialogOpen = ref(false);
const pairForm = useForm({
    owner_name: props.owner_name ?? '',
});

function openPairDialog() {
    pairForm.owner_name = props.owner_name ?? '';
    pairDialogOpen.value = true;
}

function runPairing() {
    pairForm.post('/statements/transfers/pair', {
        preserveScroll: true,
        onSuccess: async () => {
            await showSaved();
            notify('Transferências internas atualizadas');
            pairDialogOpen.value = false;
        },
    });
}

function isZeroDecimal(val: string | null | undefined): boolean {
    if (!val) return true;
    return Number(val) === 0;
}

function formatCycleLabel(cycle: string): string {
    const [year, month] = cycle.split('-');
    if (!year || !month) return cycle;
    const months = ['Jan', 'Fev', 'Mar', 'Abr', 'Mai', 'Jun', 'Jul', 'Ago', 'Set', 'Out', 'Nov', 'Dez'];
    const idx = Number(month) - 1;
    return idx >= 0 && idx < 12 ? `${months[idx]}/${year}` : cycle;
}
</script>

<template>
    <AppLayout title="Extratos e faturas">
        <template v-if="selected_account" #summary>
            <HeroSummary :label="selected_account.account_name" :value="selected_account.display_balance">
                <small>
                    {{ selected_account.institution_name }} ·
                    {{ accountKinds[selected_account.account_kind] ?? selected_account.account_kind }}
                    <template v-if="selected_account.account_number">
                        · {{ selected_account.account_number }}
                    </template>
                    <template v-if="selected_account.pending_count > 0">
                        · {{ selected_account.pending_count }} pendente(s) ({{
                            money(formatBRL(selected_account.pending_balance))
                        }})
                    </template>
                    <template v-if="selected_account.excluded_from_net_worth"> · fora do patrimônio</template>
                </small>

                <template #actions>
                    <Link href="/statements/imports" class="primary-action"> + Importar extratos </Link>
                    <button type="button" class="btn h-[49px] bg-hero-control text-hero-text" @click="openPairDialog">
                        Parear transferências
                    </button>
                </template>

                <template #visual>
                    <div class="min-[801px]:pl-10">
                        <dl class="grid grid-cols-2 gap-x-4 gap-y-5 text-sm">
                            <div>
                                <dt class="text-hero-muted">Entradas (fora transf.)</dt>
                                <dd class="mt-1 text-base font-semibold text-hero-gain">
                                    <RollingValue :text="money(formatBRL(selected_account.inflows))" />
                                </dd>
                            </div>
                            <div>
                                <dt class="text-hero-muted">Saídas (fora transf.)</dt>
                                <dd class="mt-1 text-base font-semibold">
                                    <RollingValue :text="money(formatBRL(selected_account.outflows))" />
                                </dd>
                            </div>
                            <div>
                                <dt class="text-hero-muted">Transferências internas</dt>
                                <dd class="mt-1 text-base font-semibold">
                                    {{ selected_account.internal_transfers_count }}
                                    <span class="text-xs font-normal text-hero-muted">
                                        ({{ selected_account.paired_transfers_count }} pareadas)
                                    </span>
                                </dd>
                            </div>
                            <div v-if="selected_account.latest_check">
                                <dt class="text-hero-muted">
                                    Conferência ({{ formatDate(selected_account.latest_check.as_of_date) }})
                                </dt>
                                <dd class="mt-1 text-base font-semibold">
                                    <RollingValue
                                        :text="money(formatBRL(selected_account.latest_check.reported_balance))"
                                    />
                                </dd>
                                <dd
                                    class="text-xs"
                                    :class="
                                        isZeroDecimal(selected_account.latest_check.difference)
                                            ? 'text-hero-gain'
                                            : 'text-negative'
                                    "
                                >
                                    <template v-if="isZeroDecimal(selected_account.latest_check.difference)">
                                        Saldo confere (R$ 0,00)
                                    </template>
                                    <template v-else>
                                        Diferença:
                                        {{ money(formatSigned(selected_account.latest_check.difference, 'money')) }}
                                    </template>
                                </dd>
                            </div>
                        </dl>
                    </div>
                </template>
            </HeroSummary>
        </template>

        <section v-if="!accounts.length" class="rounded-[20px] border border-divider px-6 py-10 text-center">
            <h2 class="text-lg font-semibold tracking-[-0.02em]">Nenhum extrato ou fatura importado</h2>
            <p class="mx-auto mt-2 max-w-md text-sm text-secondary">
                Importe arquivos OFX, CSV ou PDF dos seus bancos e cartões de crédito para acompanhar entradas, saídas,
                faturas e conferência de saldo.
            </p>
            <Link href="/statements/imports" class="btn btn-action mt-6 inline-flex min-h-11">
                Importar extratos e faturas
            </Link>
        </section>

        <template v-else>
            <!-- Seletor de contas e cartões em cartões clicáveis -->
            <section aria-label="Contas e cartões" class="space-y-4">
                <div v-if="bankAccounts.length">
                    <h2 class="mb-2 text-xs font-semibold tracking-wider text-secondary uppercase">Contas bancárias</h2>
                    <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
                        <button
                            v-for="acc in bankAccounts"
                            :key="acc.account_id"
                            type="button"
                            class="flex items-center gap-3 rounded-[18px] border px-4 py-3.5 text-left transition-[border-color,background-color,transform] duration-[160ms] hover:bg-row-hover active:scale-[0.99]"
                            :class="
                                selected_account?.account_id === acc.account_id
                                    ? 'border-ink bg-row-hover'
                                    : 'border-divider'
                            "
                            @click="selectAccount(acc.account_id)"
                        >
                            <Initials :name="acc.institution_name" />
                            <div class="min-w-0 flex-1">
                                <p class="truncate text-sm font-semibold">{{ acc.account_name }}</p>
                                <NetWorthBadge v-if="acc.excluded_from_net_worth" class="my-0.5" />
                                <p class="text-xs text-secondary">{{ acc.total_count }} lançamentos</p>
                            </div>
                            <div class="text-right">
                                <p class="num text-sm font-semibold">
                                    {{ money(formatBRL(acc.display_balance)) }}
                                </p>
                                <p
                                    v-if="acc.latest_check"
                                    class="text-[11px]"
                                    :class="
                                        isZeroDecimal(acc.latest_check.difference) ? 'text-positive' : 'text-negative'
                                    "
                                >
                                    {{ isZeroDecimal(acc.latest_check.difference) ? 'Confere' : 'Diferença' }}
                                </p>
                            </div>
                        </button>
                    </div>
                </div>

                <div v-if="reserveAccounts.length">
                    <h2 class="mb-2 text-xs font-semibold tracking-wider text-secondary uppercase">
                        Reservas e cofrinhos
                    </h2>
                    <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
                        <button
                            v-for="acc in reserveAccounts"
                            :key="acc.account_id"
                            type="button"
                            class="flex items-center gap-3 rounded-[18px] border px-4 py-3.5 text-left transition-[border-color,background-color,transform] duration-[160ms] hover:bg-row-hover active:scale-[0.99]"
                            :class="
                                selected_account?.account_id === acc.account_id
                                    ? 'border-ink bg-row-hover'
                                    : 'border-divider'
                            "
                            @click="selectAccount(acc.account_id)"
                        >
                            <Initials :name="acc.institution_name" />
                            <div class="min-w-0 flex-1">
                                <p class="truncate text-sm font-semibold">{{ acc.account_name }}</p>
                                <NetWorthBadge v-if="acc.excluded_from_net_worth" class="my-0.5" />
                                <p class="text-xs text-secondary">{{ acc.institution_name }}</p>
                            </div>
                            <div class="text-right">
                                <p class="num text-sm font-semibold">
                                    {{ money(formatBRL(acc.display_balance)) }}
                                </p>
                                <p
                                    v-if="acc.latest_check"
                                    class="text-[11px]"
                                    :class="
                                        isZeroDecimal(acc.latest_check.difference) ? 'text-positive' : 'text-negative'
                                    "
                                >
                                    {{ isZeroDecimal(acc.latest_check.difference) ? 'Confere' : 'Diferença' }}
                                </p>
                            </div>
                        </button>
                    </div>
                </div>

                <div v-if="cardAccounts.length">
                    <h2 class="mb-2 text-xs font-semibold tracking-wider text-secondary uppercase">
                        Cartões de crédito
                    </h2>
                    <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
                        <button
                            v-for="acc in cardAccounts"
                            :key="acc.account_id"
                            type="button"
                            class="flex items-center gap-3 rounded-[18px] border px-4 py-3.5 text-left transition-[border-color,background-color,transform] duration-[160ms] hover:bg-row-hover active:scale-[0.99]"
                            :class="
                                selected_account?.account_id === acc.account_id
                                    ? 'border-ink bg-row-hover'
                                    : 'border-divider'
                            "
                            @click="selectAccount(acc.account_id)"
                        >
                            <Initials :name="acc.institution_name" />
                            <div class="min-w-0 flex-1">
                                <p class="truncate text-sm font-semibold">{{ acc.account_name }}</p>
                                <NetWorthBadge v-if="acc.excluded_from_net_worth" class="my-0.5" />
                                <p class="text-xs text-secondary">
                                    {{ acc.total_count }} lançamentos
                                    <template v-if="acc.pending_count > 0"> · {{ acc.pending_count }} pend. </template>
                                </p>
                            </div>
                            <div class="text-right">
                                <p class="num text-sm font-semibold">
                                    {{ money(formatBRL(acc.display_balance)) }}
                                </p>
                                <p
                                    v-if="acc.latest_check"
                                    class="text-[11px]"
                                    :class="
                                        isZeroDecimal(acc.latest_check.difference) ? 'text-positive' : 'text-negative'
                                    "
                                >
                                    {{ isZeroDecimal(acc.latest_check.difference) ? 'Confere' : 'Diferença' }}
                                </p>
                            </div>
                        </button>
                    </div>
                </div>
            </section>

            <!-- Faturas / ciclos quando um cartão de crédito está selecionado -->
            <section v-if="statements.length" aria-labelledby="cycles-heading" class="mt-8">
                <div class="mb-3 flex items-center justify-between gap-2">
                    <h2 id="cycles-heading" class="text-xs font-semibold tracking-wider text-secondary uppercase">
                        Faturas do cartão
                    </h2>
                    <button
                        v-if="selected_statement"
                        type="button"
                        class="text-xs font-medium underline underline-offset-4"
                        @click="selectStatement(null)"
                    >
                        Ver todas as faturas
                    </button>
                </div>
                <div class="flex flex-wrap gap-2">
                    <button
                        type="button"
                        class="btn min-h-10 !px-4 !text-xs"
                        :class="!selected_statement ? 'btn-action' : 'btn-control'"
                        @click="selectStatement(null)"
                    >
                        Todas
                    </button>
                    <button
                        v-for="stmt in statements"
                        :key="stmt.id"
                        type="button"
                        class="rounded-[14px] border px-3.5 py-2 text-left text-xs transition-colors hover:bg-row-hover"
                        :class="
                            selected_statement?.id === stmt.id
                                ? 'border-ink bg-action text-action-text hover:bg-action'
                                : 'border-divider'
                        "
                        @click="selectStatement(stmt.id)"
                    >
                        <span class="block font-semibold">{{ formatCycleLabel(stmt.cycle_month) }}</span>
                        <span
                            class="num block"
                            :class="selected_statement?.id === stmt.id ? 'opacity-80' : 'text-secondary'"
                        >
                            {{
                                stmt.reported_total
                                    ? money(formatBRL(stmt.reported_total))
                                    : money(formatBRL(stmt.computed_total))
                            }}
                        </span>
                    </button>
                </div>
            </section>

            <!-- Filtros e busca -->
            <section class="mt-8 flex flex-wrap items-center justify-between gap-3">
                <div class="flex flex-wrap gap-2">
                    <button
                        v-for="pill in filterPills"
                        :key="pill.key"
                        type="button"
                        class="btn min-h-10 !px-4 !text-xs"
                        :class="filters.filter === pill.key ? 'btn-action' : 'btn-control'"
                        @click="visit({ filter: pill.key })"
                    >
                        {{ pill.label }}
                    </button>
                </div>

                <form class="flex flex-wrap items-center gap-2" @submit.prevent="submitSearch">
                    <select
                        v-model="selectedCategory"
                        aria-label="Filtrar por categoria"
                        class="field !h-10 !w-auto !py-1.5 text-sm"
                        @change="submitSearch"
                    >
                        <option value="">Todas as categorias</option>
                        <option v-for="(label, key) in movementCategories" :key="key" :value="key">{{ label }}</option>
                    </select>
                    <input
                        v-model="searchQuery"
                        type="search"
                        placeholder="Buscar descrição ou nome..."
                        class="field !h-10 !w-52 !py-1.5 text-sm"
                    />
                    <button type="submit" class="btn btn-control min-h-10 !px-4 !text-xs">Filtrar</button>
                </form>
            </section>

            <!-- Listagem de movimentações em cartões/linhas -->
            <section aria-labelledby="movements-heading" class="mt-8">
                <div class="mb-3 flex items-baseline justify-between gap-3">
                    <h2 id="movements-heading" class="section-title !mb-0">
                        Movimentações
                        <span v-if="selected_statement" class="text-base font-normal text-secondary">
                            · Fatura {{ formatCycleLabel(selected_statement.cycle_month) }}
                        </span>
                    </h2>
                    <Link href="/statements/imports" class="text-sm font-medium underline underline-offset-4">
                        + Importar
                    </Link>
                </div>

                <p v-if="!movements.data.length" class="py-8 text-sm text-secondary">
                    Nenhuma movimentação encontrada com os filtros atuais.
                </p>

                <ul v-else>
                    <li v-for="m in movements.data" :key="m.id">
                        <button type="button" class="row record" @click="openMovement(m)">
                            <Initials :name="m.counterparty ?? m.description_normalized" />
                            <span class="record-name">
                                <strong class="flex flex-wrap items-center gap-1.5">
                                    <span>{{ movementTitle(m) }}</span>
                                    <span
                                        v-if="m.installment_number && m.installment_total"
                                        class="rounded-full bg-control px-2 py-0.5 text-[11px] font-medium text-secondary"
                                    >
                                        {{ m.installment_number }}/{{ m.installment_total }}
                                    </span>
                                    <span
                                        v-if="m.status === 'pending'"
                                        class="rounded-full bg-control px-2 py-0.5 text-[11px] font-medium text-negative"
                                    >
                                        Pendente
                                    </span>
                                    <span
                                        v-if="m.is_internal_transfer && !isOpening(m)"
                                        class="rounded-full bg-control px-2 py-0.5 text-[11px] font-medium text-secondary"
                                    >
                                        {{ m.transfer_group_id ? 'Transf. pareada' : 'Transf. interna' }}
                                    </span>
                                </strong>
                                <small v-if="isOpening(m)">
                                    Antes do histórico · {{ movementSources[m.source] ?? m.source }}
                                </small>
                                <small v-else>
                                    {{
                                        m.category
                                            ? (movementCategories[m.category] ?? m.category)
                                            : (movementKinds[m.kind] ?? m.kind)
                                    }}
                                    · {{ movementSources[m.source] ?? m.source }}
                                    <template v-if="m.original_amount && m.original_currency">
                                        · {{ m.original_currency }} {{ m.original_amount }}
                                    </template>
                                </small>
                            </span>
                            <span class="record-value">
                                <strong
                                    class="num"
                                    :class="
                                        m.is_internal_transfer || isOpening(m)
                                            ? 'text-secondary'
                                            : !m.amount.startsWith('-')
                                              ? 'text-positive'
                                              : ''
                                    "
                                >
                                    {{
                                        isOpening(m)
                                            ? money(formatBRL(m.amount))
                                            : money(formatSigned(m.amount, 'money'))
                                    }}
                                </strong>
                                <small>{{
                                    isOpening(m) ? 'saldo de partida' : relativeDate(m.posted_on, today)
                                }}</small>
                            </span>
                        </button>
                    </li>
                </ul>

                <nav
                    v-if="movements.prev_page_url || movements.next_page_url"
                    class="mt-6 flex gap-2"
                    aria-label="Páginas das movimentações"
                >
                    <Link
                        v-if="movements.prev_page_url"
                        :href="movements.prev_page_url"
                        class="btn btn-control min-h-11"
                    >
                        Anteriores
                    </Link>
                    <Link
                        v-if="movements.next_page_url"
                        :href="movements.next_page_url"
                        class="btn btn-control min-h-11"
                    >
                        Mais antigos
                    </Link>
                </nav>
            </section>
        </template>

        <!-- Diálogo de detalhes e edição -->
        <PanelDialog
            v-if="selected"
            :title="isOpening(selected) ? movementTitle(selected) : 'Detalhes da movimentação'"
            @close="closeMovement"
        >
            <p v-if="isOpening(selected)" class="mb-4 text-sm leading-relaxed text-secondary">
                É o dinheiro que já estava na conta antes do período que o banco envia. Não é uma entrada nova: o
                Patrimônio usa este valor só para o saldo bater com o banco.
            </p>
            <dl class="details mb-6">
                <dt>{{ isOpening(selected) ? 'Registrado em' : 'Data' }}</dt>
                <dd>{{ formatDate(selected.posted_on) }}</dd>
                <dt>{{ isOpening(selected) ? 'Saldo' : 'Valor' }}</dt>
                <dd class="num font-semibold">
                    {{
                        isOpening(selected)
                            ? money(formatBRL(selected.amount))
                            : money(formatSigned(selected.amount, 'money'))
                    }}
                </dd>
                <dt>Tipo</dt>
                <dd>{{ movementKinds[selected.kind] ?? selected.kind }}</dd>
                <dt>Origem</dt>
                <dd>{{ movementSources[selected.source] ?? selected.source }}</dd>
                <template v-if="selected.installment_number && selected.installment_total">
                    <dt>Parcela</dt>
                    <dd>{{ selected.installment_number }} de {{ selected.installment_total }}</dd>
                </template>
                <template v-if="selected.original_amount && selected.original_currency">
                    <dt>Moeda original</dt>
                    <dd>
                        {{ selected.original_currency }} {{ selected.original_amount }}
                        <span v-if="selected.fx_rate"> (câmbio {{ selected.fx_rate }})</span>
                    </dd>
                </template>
                <template v-if="selected.counterparty">
                    <dt>Contraparte</dt>
                    <dd>{{ selected.counterparty }}</dd>
                </template>
                <template v-if="selected.external_id">
                    <dt>ID externo</dt>
                    <dd class="break-all text-xs">{{ selected.external_id }}</dd>
                </template>
                <dt>Descrição original</dt>
                <dd class="text-xs break-words">{{ selected.description_original }}</dd>
            </dl>

            <p v-if="valuesHidden" class="text-sm text-secondary">Mostre os valores para editar esta movimentação.</p>
            <form v-else class="dialog-form" @submit.prevent="saveMovement">
                <label>
                    Descrição exibida
                    <input v-model="editForm.description_normalized" class="field" required maxlength="255" />
                </label>

                <label>
                    Categoria
                    <select v-model="editForm.category" class="field">
                        <option value="">Sem categoria</option>
                        <option v-for="(label, key) in movementCategories" :key="key" :value="key">{{ label }}</option>
                    </select>
                </label>

                <label class="flex flex-row items-center gap-2.5 text-sm">
                    <input v-model="editForm.is_internal_transfer" type="checkbox" class="size-4 accent-brand" />
                    <span>Transferência interna (não contar como receita ou despesa)</span>
                </label>

                <label>
                    Observações
                    <textarea v-model="editForm.notes" class="field" rows="2" maxlength="2000" />
                </label>

                <div class="flex flex-col gap-2">
                    <SaveButton :form="editForm" label="Salvar alterações" class="w-full" />
                    <button type="button" class="btn btn-control w-full" @click="closeMovement">Fechar</button>
                </div>
            </form>

            <div v-if="!valuesHidden" class="mt-6 border-t border-divider pt-5">
                <template v-if="confirmingDelete">
                    <p class="mb-3 text-sm">Excluir esta movimentação? Reimportações não vão recriá-la.</p>
                    <div class="flex gap-2">
                        <button
                            type="button"
                            class="btn btn-action min-h-11"
                            :disabled="deleting"
                            @click="deleteMovement"
                        >
                            <LoadingSpinner v-if="deleting" />
                            {{ deleting ? 'Excluindo…' : 'Confirmar exclusão' }}
                        </button>
                        <button type="button" class="btn btn-control min-h-11" @click="confirmingDelete = false">
                            Cancelar
                        </button>
                    </div>
                </template>
                <button
                    v-else
                    type="button"
                    class="btn btn-control min-h-11 text-negative"
                    @click="confirmingDelete = true"
                >
                    Excluir movimentação
                </button>
            </div>
        </PanelDialog>

        <!-- Diálogo de pareamento de transferências -->
        <PanelDialog v-if="pairDialogOpen" title="Parear transferências internas" @close="pairDialogOpen = false">
            <p class="mb-4 text-sm text-secondary">
                Conecta pagamentos de fatura ao crédito no cartão, marca aplicações RDB / Dinheiro reservado e
                identifica Pix enviados entre contas do mesmo titular.
            </p>
            <form class="dialog-form" @submit.prevent="runPairing">
                <label>
                    Nome completo do titular (para Pix entre contas próprias)
                    <input
                        v-model="pairForm.owner_name"
                        class="field"
                        maxlength="160"
                        placeholder="Ex.: Maria da Silva"
                    />
                </label>
                <div class="flex flex-col gap-2">
                    <SaveButton :form="pairForm" label="Executar pareamento" class="w-full" />
                    <button type="button" class="btn btn-control w-full" @click="pairDialogOpen = false">
                        Cancelar
                    </button>
                </div>
            </form>
        </PanelDialog>
    </AppLayout>
</template>
