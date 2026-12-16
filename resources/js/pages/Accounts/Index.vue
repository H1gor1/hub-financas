<script setup lang="ts">
import { Link } from '@inertiajs/vue3';
import { computed, ref } from 'vue';

import AssetAvatar from '@/components/AssetAvatar.vue';
import RollingValue from '@/components/RollingValue.vue';

import AccountForm from '@/components/accounts/AccountForm.vue';
import BalanceForm from '@/components/accounts/BalanceForm.vue';
import HoldingForm from '@/components/accounts/HoldingForm.vue';
import InstitutionForm from '@/components/accounts/InstitutionForm.vue';
import NetWorthBadge from '@/components/accounts/NetWorthBadge.vue';
import NetWorthSwitch from '@/components/accounts/NetWorthSwitch.vue';
import HeroSummary from '@/components/HeroSummary.vue';
import Initials from '@/components/Initials.vue';
import PanelDialog from '@/components/PanelDialog.vue';
import AppLayout from '@/layouts/AppLayout.vue';
import {
    groupAccountsByInstitution,
    summarizeAccounts,
    takesReportedCoins,
    withHoldings,
    type Account,
    type AccountHolding,
    type AccountWithBalance,
    type Asset,
    type Institution,
} from '@/lib/catalog';
import { formatBRL, formatMoney, formatQuantity } from '@/lib/format';
import { accountKinds, balanceOperations, institutionKinds, type BalanceOperation } from '@/lib/labels';
import { MASKED_QUANTITY, money, moneyForCurrency, valuesHidden } from '@/lib/privacy';

const props = defineProps<{
    institutions: Institution[];
    accounts: Account[];
    /** Dinheiro por conta, pela mesma regra da Visão geral (extrato quando houver). */
    balances: Record<string, string>;
    /** Contas cujo saldo vem do extrato (Pluggy ou arquivo). */
    statement_accounts: number[];
    /** Moedas e ativos de cada conta (ex.: BTC na OKX Pay). */
    holdings: AccountHolding[];
    /** Cripto já cadastradas, para "Informar saldo atual". */
    crypto_assets: Asset[];
}>();

const shownBalances = computed(() => withHoldings(props.balances, props.holdings, props.accounts));
const grouped = computed(() => groupAccountsByInstitution(props.institutions, props.accounts, shownBalances.value));
const summary = computed(() => summarizeAccounts(props.accounts, shownBalances.value));
const fromStatement = computed(() => new Set(props.statement_accounts));

function holdingsOf(accountId: number): AccountHolding[] {
    return props.holdings.filter((holding) => holding.account_id === accountId);
}

function holdingsLine(account: AccountWithBalance): string | null {
    if (account.kind !== 'crypto') return null;
    const symbols = holdingsOf(account.id).map((holding) => holding.symbol);
    return symbols.length ? symbols.join(' · ') : null;
}

const institutionById = computed(() => new Map(props.institutions.map((item) => [item.id, item])));

const accountSummaryLine = computed(() => {
    const accountsCount = summary.value.totalCount;
    const instCount = props.institutions.length;
    if (!accountsCount && !instCount) return 'Nenhuma conta cadastrada';
    if (!accountsCount) {
        return instCount === 1 ? 'Nenhuma conta · 1 instituição' : `Nenhuma conta · ${instCount} instituições`;
    }
    const accLabel = accountsCount === 1 ? '1 conta' : `${accountsCount} contas`;
    const instLabel = instCount === 1 ? '1 instituição' : `${instCount} instituições`;
    return instCount ? `Total em reais · ${accLabel} em ${instLabel}` : `Total em reais · ${accLabel}`;
});

type DialogState =
    | { kind: 'create-institution' }
    | { kind: 'edit-institution'; institution: Institution; accountCount: number }
    | { kind: 'create-account'; defaultInstitutionId: number | null }
    | { kind: 'edit-account'; account: AccountWithBalance }
    | { kind: 'balance'; account: AccountWithBalance; operation: BalanceOperation }
    | { kind: 'holding'; account: AccountWithBalance; symbol: string | null }
    | null;

const dialog = ref<DialogState>(null);

const dialogTitle = computed(() => {
    if (!dialog.value) return '';
    switch (dialog.value.kind) {
        case 'create-institution':
            return 'Nova instituição';
        case 'edit-institution':
            return dialog.value.institution.name;
        case 'create-account':
            return 'Nova conta';
        case 'edit-account':
            return dialog.value.account.name;
        case 'balance':
            return `Movimentar · ${dialog.value.account.name}`;
        case 'holding':
            return `Informar saldo · ${dialog.value.account.name}`;
    }
});

function closeDialog() {
    dialog.value = null;
}

function openNewInstitution() {
    dialog.value = { kind: 'create-institution' };
}

function openEditInstitution(institution: Institution, accountCount: number) {
    dialog.value = { kind: 'edit-institution', institution, accountCount };
}

function openNewAccount(defaultInstitutionId: number | null = null) {
    dialog.value = { kind: 'create-account', defaultInstitutionId };
}

function openAccount(account: AccountWithBalance) {
    dialog.value = { kind: 'edit-account', account };
}

function openBalance(account: AccountWithBalance, operation: BalanceOperation) {
    dialog.value = { kind: 'balance', account, operation };
}

function openHolding(account: AccountWithBalance, symbol: string | null = null) {
    dialog.value = { kind: 'holding', account, symbol };
}

function cashBalance(account: AccountWithBalance): string | null {
    return props.balances[String(account.id)] ?? null;
}

function displayBalance(account: AccountWithBalance): string {
    if (account.balance === null) return 'Sem saldo';
    return moneyForCurrency(formatMoney(account.balance, account.currency), account.currency);
}

function isForeignCurrency(currency: string): boolean {
    return currency.toUpperCase() !== 'BRL';
}
</script>

<template>
    <AppLayout title="Contas">
        <template #summary>
            <HeroSummary label="Contas" :value="summary.brlTotal">
                <small>{{ accountSummaryLine }}</small>
                <small v-if="summary.otherCurrencyCount > 0" class="mt-1 block">
                    {{
                        summary.otherCurrencyCount === 1
                            ? '1 conta em outra moeda fora do total em reais'
                            : `${summary.otherCurrencyCount} contas em outras moedas fora do total em reais`
                    }}
                </small>
                <small v-if="summary.excludedCount > 0" class="mt-1 block">
                    {{ money(formatBRL(summary.excludedTotal)) }} fora do total ·
                    {{ summary.excludedCount === 1 ? '1 conta' : `${summary.excludedCount} contas` }} fora do patrimônio
                </small>
                <template #actions>
                    <button
                        type="button"
                        class="primary-action max-[440px]:!px-4 max-[440px]:text-[14px]"
                        aria-haspopup="dialog"
                        @click="openNewAccount()"
                    >
                        <svg
                            width="20"
                            height="20"
                            viewBox="0 0 20 20"
                            stroke="currentColor"
                            stroke-width="1.8"
                            stroke-linecap="round"
                            aria-hidden="true"
                        >
                            <path d="M10 3v14M3 10h14" />
                        </svg>
                        Nova conta
                    </button>
                    <button
                        type="button"
                        class="btn h-[49px] bg-hero-control text-hero-text max-[440px]:!px-3.5 max-[440px]:text-[13px]"
                        aria-haspopup="dialog"
                        @click="openNewInstitution()"
                    >
                        Nova instituição
                    </button>
                </template>
            </HeroSummary>
        </template>

        <section class="single-list" aria-label="Instituições e contas">
            <div
                v-if="!grouped.groups.length && !grouped.orphans.length"
                class="rounded-[20px] border border-divider px-6 py-10 text-center"
            >
                <h2 class="text-lg font-semibold tracking-[-0.02em]">Nenhuma conta cadastrada</h2>
                <p class="mx-auto mt-2 max-w-md text-sm text-secondary">
                    Comece cadastrando um banco, corretora ou exchange para organizar suas contas e acompanhar seus
                    saldos.
                </p>
                <button
                    type="button"
                    class="btn btn-control mt-6 min-h-11"
                    aria-haspopup="dialog"
                    @click="openNewInstitution()"
                >
                    Nova instituição
                </button>
            </div>

            <TransitionGroup tag="div" class="relative space-y-6" name="records">
                <article
                    v-for="group in grouped.groups"
                    data-stagger
                    :data-record="`/institutions/${group.institution.id}`"
                    :key="group.institution.id"
                    class="overflow-hidden rounded-[20px] border border-divider"
                >
                    <header
                        class="flex items-center justify-between gap-3 border-b border-divider px-5 py-4 max-[800px]:px-4"
                    >
                        <button
                            type="button"
                            class="flex min-h-11 min-w-0 flex-1 items-center gap-3 rounded-xl px-1 py-1 text-left transition-[opacity,transform,background-color] duration-[160ms] hover:bg-row-hover active:scale-[0.99] motion-reduce:transform-none"
                            :aria-label="`Editar instituição ${group.institution.name}`"
                            aria-haspopup="dialog"
                            @click="openEditInstitution(group.institution, group.accounts.length)"
                        >
                            <Initials :name="group.institution.name" />
                            <span class="min-w-0 flex-1">
                                <span class="block truncate text-[16px] font-semibold tracking-[-0.4px]">
                                    {{ group.institution.name }}
                                </span>
                                <span class="mt-0.5 block truncate text-[13px] text-secondary">
                                    {{ institutionKinds[group.institution.kind] ?? group.institution.kind }} ·
                                    {{ group.institution.country }}
                                </span>
                            </span>
                        </button>

                        <button
                            type="button"
                            class="grid size-11 shrink-0 place-items-center rounded-full bg-control text-ink transition-[opacity,transform] duration-[160ms] hover:opacity-80 active:scale-[0.95] motion-reduce:transform-none"
                            :aria-label="`Adicionar conta em ${group.institution.name}`"
                            title="Adicionar conta"
                            aria-haspopup="dialog"
                            @click="openNewAccount(group.institution.id)"
                        >
                            <svg
                                width="18"
                                height="18"
                                viewBox="0 0 20 20"
                                stroke="currentColor"
                                stroke-width="1.8"
                                stroke-linecap="round"
                                aria-hidden="true"
                            >
                                <path d="M10 3v14M3 10h14" />
                            </svg>
                        </button>
                    </header>

                    <div
                        v-if="!group.accounts.length"
                        class="flex flex-wrap items-center justify-between gap-3 px-5 py-5 max-[800px]:px-4"
                    >
                        <p class="text-sm text-secondary">Nenhuma conta nesta instituição.</p>
                        <button
                            type="button"
                            class="btn btn-control min-h-11"
                            aria-haspopup="dialog"
                            @click="openNewAccount(group.institution.id)"
                        >
                            Adicionar conta
                        </button>
                    </div>

                    <TransitionGroup name="records" tag="div" class="relative">
                        <button
                            v-for="account in group.accounts"
                            :key="account.id"
                            :data-record="`/accounts/${account.id}`"
                            type="button"
                            class="row record card-row"
                            aria-haspopup="dialog"
                            @click="openAccount(account)"
                        >
                            <span class="record-name">
                                <strong>{{ account.name }}</strong>
                                <small>
                                    {{ accountKinds[account.kind] ?? account.kind }}
                                    <template v-if="holdingsLine(account)"> · {{ holdingsLine(account) }}</template>
                                </small>
                            </span>
                            <span class="record-value">
                                <strong
                                    :class="
                                        account.balance === null
                                            ? 'font-medium text-secondary'
                                            : [
                                                  'num text-[17px] max-[800px]:text-[15px]',
                                                  { 'text-negative': !valuesHidden && Number(account.balance) < 0 },
                                              ]
                                    "
                                >
                                    <RollingValue :text="displayBalance(account)" />
                                </strong>
                                <small v-if="isForeignCurrency(account.currency)">
                                    {{ account.currency.toUpperCase() }}
                                </small>
                                <small v-if="account.excluded_from_net_worth" class="mt-1 block">
                                    <NetWorthBadge />
                                </small>
                            </span>
                            <span class="shrink-0 text-secondary" aria-hidden="true">›</span>
                        </button>
                    </TransitionGroup>
                </article>

                <article
                    key="orphans"
                    v-if="grouped.orphans.length"
                    class="overflow-hidden rounded-[20px] border border-divider"
                >
                    <header class="border-b border-divider px-5 py-4 max-[800px]:px-4">
                        <h2 class="text-[16px] font-semibold tracking-[-0.4px]">Sem instituição</h2>
                        <p class="mt-0.5 text-[13px] text-secondary">Contas cuja instituição foi excluída</p>
                    </header>
                    <TransitionGroup name="records" tag="div" class="relative">
                        <button
                            v-for="account in grouped.orphans"
                            :key="account.id"
                            :data-record="`/accounts/${account.id}`"
                            type="button"
                            class="row record card-row"
                            aria-haspopup="dialog"
                            @click="openAccount(account)"
                        >
                            <span class="record-name">
                                <strong>{{ account.name }}</strong>
                                <small>
                                    {{ accountKinds[account.kind] ?? account.kind }}
                                    <template v-if="holdingsLine(account)"> · {{ holdingsLine(account) }}</template>
                                </small>
                            </span>
                            <span class="record-value">
                                <strong
                                    :class="
                                        account.balance === null
                                            ? 'font-medium text-secondary'
                                            : [
                                                  'num text-[17px] max-[800px]:text-[15px]',
                                                  { 'text-negative': !valuesHidden && Number(account.balance) < 0 },
                                              ]
                                    "
                                >
                                    <RollingValue :text="displayBalance(account)" />
                                </strong>
                                <small v-if="isForeignCurrency(account.currency)">
                                    {{ account.currency.toUpperCase() }}
                                </small>
                                <small v-if="account.excluded_from_net_worth" class="mt-1 block">
                                    <NetWorthBadge />
                                </small>
                            </span>
                            <span class="shrink-0 text-secondary" aria-hidden="true">›</span>
                        </button>
                    </TransitionGroup>
                </article>
            </TransitionGroup>
        </section>

        <PanelDialog v-if="dialog" :title="dialogTitle" @close="closeDialog">
            <InstitutionForm v-if="dialog.kind === 'create-institution'" @saved="closeDialog" @cancel="closeDialog" />

            <InstitutionForm
                v-else-if="dialog.kind === 'edit-institution'"
                :key="dialog.institution.id"
                :institution="dialog.institution"
                :account-count="dialog.accountCount"
                @saved="closeDialog"
                @cancel="closeDialog"
            />

            <template v-else-if="dialog.kind === 'create-account'">
                <div v-if="!institutions.length" class="space-y-4">
                    <p class="text-sm text-secondary">
                        Antes de criar uma conta, cadastre a instituição financeira onde ela fica.
                    </p>
                    <div class="flex flex-col gap-2">
                        <button type="button" class="btn btn-action min-h-11 w-full" @click="openNewInstitution()">
                            Cadastrar instituição
                        </button>
                        <button type="button" class="btn btn-control min-h-11 w-full" @click="closeDialog">
                            Cancelar
                        </button>
                    </div>
                </div>
                <AccountForm
                    v-else
                    :key="`new-${dialog.defaultInstitutionId ?? 'default'}`"
                    :institutions="institutions"
                    :default-institution-id="dialog.defaultInstitutionId"
                    @saved="closeDialog"
                    @cancel="closeDialog"
                />
            </template>

            <template v-else-if="dialog.kind === 'edit-account'">
                <div class="mb-6 rounded-2xl border border-divider p-4">
                    <div class="flex items-baseline justify-between gap-3">
                        <span class="text-sm text-secondary">
                            {{ institutionById.get(dialog.account.institution_id)?.name ?? 'Sem instituição' }} ·
                            {{ accountKinds[dialog.account.kind] ?? dialog.account.kind }}
                        </span>
                        <strong
                            class="text-base"
                            :class="
                                dialog.account.balance === null ? 'font-medium text-secondary' : 'num font-semibold'
                            "
                        >
                            {{ displayBalance(dialog.account) }}
                        </strong>
                    </div>

                    <div class="mt-4">
                        <div v-if="fromStatement.has(dialog.account.id)" class="space-y-2">
                            <p class="text-sm text-secondary">
                                O saldo vem do extrato ({{
                                    dialog.account.kind === 'credit_card' ? 'compras e parcelas' : 'movimentações'
                                }}
                                sincronizadas ou importadas). Para conferir, abra as movimentações.
                            </p>
                            <Link
                                :href="`/statements?account_id=${dialog.account.id}`"
                                class="btn btn-control min-h-11 w-full"
                            >
                                Ver movimentações
                            </Link>
                        </div>
                        <p v-else-if="valuesHidden" class="text-sm text-secondary">
                            Mostre os valores para movimentar o saldo.
                        </p>
                        <div v-else class="space-y-3">
                            <template v-if="dialog.account.kind === 'crypto'">
                                <ul v-if="holdingsOf(dialog.account.id).length" class="divide-y divide-divider">
                                    <li v-for="holding in holdingsOf(dialog.account.id)" :key="holding.asset_id">
                                        <button
                                            type="button"
                                            class="flex min-h-12 w-full items-center gap-3 rounded-xl px-1 py-2 text-left transition-[background-color,transform] duration-[160ms] hover:bg-row-hover active:scale-[0.99] motion-reduce:transform-none"
                                            :aria-label="`Informar saldo de ${holding.symbol}`"
                                            :disabled="!takesReportedCoins(dialog.account)"
                                            @click="openHolding(dialog.account, holding.symbol)"
                                        >
                                            <AssetAvatar
                                                :name="holding.symbol"
                                                :logo-url="holding.logo_url"
                                                :asset-class="holding.class"
                                            />
                                            <span class="min-w-0 flex-1">
                                                <strong class="block text-sm">{{ holding.symbol }}</strong>
                                                <small class="block text-xs text-secondary">
                                                    {{
                                                        valuesHidden
                                                            ? MASKED_QUANTITY
                                                            : formatQuantity(holding.quantity)
                                                    }}
                                                </small>
                                            </span>
                                            <span class="num text-sm font-medium">
                                                {{
                                                    holding.market_value === null
                                                        ? 'Sem cotação'
                                                        : money(formatMoney(holding.market_value))
                                                }}
                                            </span>
                                        </button>
                                    </li>
                                </ul>
                                <template v-if="takesReportedCoins(dialog.account)">
                                    <button
                                        type="button"
                                        class="btn btn-action min-h-11 w-full"
                                        @click="openHolding(dialog.account)"
                                    >
                                        Informar saldo atual
                                    </button>
                                    <p class="text-xs leading-relaxed text-secondary">
                                        Para carteiras sem integração, como a OKX Pay: informe quanto tem de cada moeda.
                                        A cotação vem do CoinGecko.
                                    </p>
                                </template>
                                <p v-else class="text-xs leading-relaxed text-secondary">
                                    As moedas desta conta vêm da sincronização da OKX. Para o OKX Pay, crie uma conta
                                    cripto à parte e informe o saldo nela.
                                </p>
                                <p class="pt-1 text-xs font-medium text-secondary">Dinheiro em reais nesta conta</p>
                            </template>
                            <div class="grid grid-cols-3 gap-2 max-[380px]:gap-1.5">
                                <button
                                    v-for="(label, op) in balanceOperations"
                                    :key="op"
                                    type="button"
                                    class="btn btn-control min-h-11 w-full !px-2 text-center !text-[12.5px] min-[420px]:!px-3 min-[420px]:!text-sm"
                                    @click="openBalance(dialog.account, op)"
                                >
                                    {{ label }}
                                </button>
                            </div>
                        </div>
                    </div>
                </div>

                <div class="mb-6 rounded-2xl border border-divider px-3 py-1">
                    <NetWorthSwitch :key="`net-worth-${dialog.account.id}`" :account="dialog.account" />
                </div>

                <AccountForm
                    :key="dialog.account.id"
                    :account="dialog.account"
                    :institutions="institutions"
                    @saved="closeDialog"
                    @cancel="closeDialog"
                />
            </template>

            <BalanceForm
                v-else-if="dialog.kind === 'balance'"
                :key="`${dialog.account.id}-${dialog.operation}`"
                :account="dialog.account"
                :initial-operation="dialog.operation"
                :has-balance="cashBalance(dialog.account) !== null"
                @saved="closeDialog"
                @cancel="openAccount(dialog.account)"
            />

            <HoldingForm
                v-else-if="dialog.kind === 'holding'"
                :key="`${dialog.account.id}-holding-${dialog.symbol ?? ''}`"
                :account="dialog.account"
                :coins="crypto_assets"
                :holdings="holdingsOf(dialog.account.id)"
                :initial-symbol="dialog.symbol"
                @saved="closeDialog"
                @cancel="openAccount(dialog.account)"
            />
        </PanelDialog>
    </AppLayout>
</template>
