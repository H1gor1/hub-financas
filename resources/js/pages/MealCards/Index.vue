<script setup lang="ts">
import RollingValue from '@/components/RollingValue.vue';
import { Link } from '@inertiajs/vue3';
import { computed, ref } from 'vue';

import HeroSummary from '@/components/HeroSummary.vue';
import PanelDialog from '@/components/PanelDialog.vue';
import Initials from '@/components/Initials.vue';
import { relativeDate } from '@/lib/dashboard';
import CardForm from '@/components/meal-cards/CardForm.vue';
import EntryForm from '@/components/meal-cards/EntryForm.vue';
import { cardKinds, categories, entryKinds, type Entry, type MealCard } from '@/components/meal-cards/types';
import AppLayout from '@/layouts/AppLayout.vue';
import { formatBRL, formatDate, formatSigned } from '@/lib/format';
import { money, valuesHidden } from '@/lib/privacy';

interface Recharge {
    next_on: string;
    days: number;
    daily_budget: string;
    overdue_amount: string | null;
    projected_balance: string | null;
}

interface Summary {
    balance: string;
    received: string;
    spent: string;
    daily_average: string;
    categories: Partial<Record<keyof typeof categories, string>>;
    recharge: Recharge | null;
}

const props = defineProps<{
    cards: MealCard[];
    card: MealCard | null;
    today: string;
    summary: Summary | null;
    entries: { data: Entry[]; next_page_url: string | null; prev_page_url: string | null } | null;
}>();

const editor = ref<'create-card' | 'edit-card' | Entry['kind'] | null>(null);
const original = ref<Entry | null>(null);
const selected = ref<Entry>();
const titles = { ...entryKinds, 'create-card': 'Novo cartão', 'edit-card': 'Editar cartão' };

const categoryBars = computed(() => {
    const totals = props.summary?.categories ?? {};
    const rows = Object.entries(categories).flatMap(([key, label]) => {
        const amount = totals[key as keyof typeof categories];
        return amount === undefined ? [] : [{ key, label, amount }];
    });
    if (!valuesHidden.value) rows.sort((a, b) => Number(b.amount) - Number(a.amount));
    const highest = Number(rows[0]?.amount ?? '0');
    return rows.map((row) => ({ ...row, width: highest ? (Number(row.amount) / highest) * 100 : 0 }));
});

function openForm(form: NonNullable<typeof editor.value>, entry: Entry | null = null) {
    original.value = entry;
    editor.value = form;
    selected.value = undefined;
}

function closeForm() {
    editor.value = null;
    original.value = null;
}
</script>

<template>
    <AppLayout title="Cartão alimentação">
        <template v-if="card && summary" #summary>
            <HeroSummary :label="card.name" :value="summary.balance">
                <small>Saldo disponível · {{ cardKinds[card.kind] }}{{ card.active ? '' : ' · Inativo' }}</small>
                <template #actions>
                    <template v-if="card.active">
                        <button type="button" class="primary-action" @click="openForm('expense')">+ Gasto</button>
                        <button type="button" class="btn h-[49px] bg-hero-control" @click="openForm('recharge')">
                            + Recarga
                        </button>
                    </template>
                </template>
                <template #visual>
                    <div class="min-[801px]:pl-10">
                        <dl class="grid grid-cols-2 gap-x-3 gap-y-6 text-sm">
                            <div>
                                <dt class="text-hero-muted">Recargas do mês</dt>
                                <dd class="mt-1 text-base font-semibold">
                                    <RollingValue :text="money(formatBRL(summary.received))" />
                                </dd>
                            </div>
                            <div>
                                <dt class="text-hero-muted">Gasto líquido do mês</dt>
                                <dd class="mt-1 text-base font-semibold">
                                    <RollingValue :text="money(formatBRL(summary.spent))" />
                                </dd>
                            </div>
                            <div>
                                <dt class="text-hero-muted">Gasto médio por dia</dt>
                                <dd class="mt-1 text-base font-semibold">
                                    <RollingValue :text="money(formatBRL(summary.daily_average))" />
                                </dd>
                            </div>
                            <div v-if="summary.recharge">
                                <dt class="text-hero-muted">Disponível por dia</dt>
                                <dd class="mt-1 text-base font-semibold">
                                    <RollingValue :text="money(formatBRL(summary.recharge.daily_budget))" />
                                </dd>
                                <dd class="text-hero-muted">
                                    Até {{ formatDate(summary.recharge.next_on) }} ·
                                    {{ summary.recharge.days === 1 ? '1 dia' : summary.recharge.days + ' dias' }}
                                </dd>
                            </div>
                        </dl>
                        <p
                            v-if="summary.recharge?.overdue_amount && summary.recharge.projected_balance !== null"
                            class="mt-5 max-w-xl border-t border-hero-divider pt-4 text-sm text-hero-label"
                        >
                            Faltam <RollingValue :text="money(formatBRL(summary.recharge.overdue_amount))" /> da recarga
                            deste mês. No ritmo atual, o saldo projetado antes da próxima data de recarga é
                            <RollingValue :text="money(formatBRL(summary.recharge.projected_balance))" />.
                        </p>
                    </div>
                </template>
            </HeroSummary>
        </template>

        <div class="flex flex-wrap items-center justify-between gap-4">
            <div class="flex flex-wrap items-center gap-2">
                <Link
                    v-for="item in cards"
                    data-stagger
                    :data-record="`/meal-cards/${item.id}`"
                    :key="item.id"
                    :href="`/meal-cards/${item.id}`"
                    :aria-current="item.id === card?.id ? 'page' : undefined"
                    class="btn min-h-11"
                    :class="item.id === card?.id ? 'btn-action' : 'btn-control'"
                    @click="closeForm"
                >
                    {{ item.name }}
                </Link>
                <button type="button" class="btn btn-control min-h-11" @click="openForm('create-card')">
                    + Cartão
                </button>
            </div>

            <div v-if="card" class="flex flex-wrap items-center gap-3">
                <p class="text-sm text-secondary">
                    {{ card.issuer }} · {{ cardKinds[card.kind] }}
                    <span v-if="!card.active"> · Inativo</span>
                </p>
                <div class="flex flex-wrap gap-2">
                    <button
                        v-if="card.active"
                        type="button"
                        class="btn btn-control min-h-11"
                        @click="openForm('adjustment')"
                    >
                        Informar saldo real
                    </button>
                    <button type="button" class="btn btn-control min-h-11" @click="openForm('edit-card')">
                        Editar cartão
                    </button>
                </div>
            </div>
        </div>
        <PanelDialog v-if="editor" :title="titles[editor]" @close="closeForm">
            <p v-if="valuesHidden">Mostre os valores para continuar.</p>
            <CardForm
                v-else-if="editor === 'create-card' || editor === 'edit-card'"
                :key="editor"
                :card="editor === 'edit-card' ? card : null"
                @saved="closeForm"
                @cancel="closeForm"
            />
            <EntryForm
                v-else-if="card"
                :key="`${editor}-${original?.id ?? ''}`"
                :card-id="card.id"
                :operation="editor"
                :original="original"
                :today="today"
                @saved="closeForm"
                @cancel="closeForm"
            />
        </PanelDialog>

        <p v-if="!card && !editor" class="mt-6 text-secondary">Cadastre seu cartão para registrar recargas e gastos.</p>

        <div v-if="card && entries" class="overview-lists mt-10">
            <section aria-labelledby="history-title">
                <h2 id="history-title" class="section-title">Lançamentos</h2>
                <p v-if="!entries.data.length" class="text-sm text-secondary">Nenhum lançamento nesta página.</p>
                <ul v-else>
                    <li v-for="entry in entries.data" :key="entry.id">
                        <button
                            :data-record="`/meal-cards/${card.id}/entries/${entry.id}`"
                            class="row record"
                            type="button"
                            @click="selected = entry"
                        >
                            <Initials :name="entry.merchant ?? entryKinds[entry.kind]" />
                            <span class="record-name">
                                <strong>{{ entry.merchant ?? entryKinds[entry.kind] }}</strong>
                                <small
                                    >{{
                                        entry.kind === 'expense' && entry.category
                                            ? categories[entry.category]
                                            : entryKinds[entry.kind]
                                    }}{{ entry.refunded ? ' · Estornado' : '' }}</small
                                >
                            </span>
                            <span class="record-value">
                                <strong :class="{ 'text-positive': !entry.delta.startsWith('-') }">{{
                                    money(formatSigned(entry.delta, 'money'))
                                }}</strong>
                                <small>{{ relativeDate(entry.on_date, today) }}</small>
                            </span>
                        </button>
                    </li>
                </ul>
                <PanelDialog v-if="selected" :title="entryKinds[selected.kind]" @close="selected = undefined">
                    <dl class="details">
                        <template v-if="selected.merchant"
                            ><dt>Estabelecimento</dt>
                            <dd>{{ selected.merchant }}</dd></template
                        >
                        <template v-if="selected.category"
                            ><dt>Categoria</dt>
                            <dd>{{ categories[selected.category] }}</dd></template
                        >
                        <dt>Data</dt>
                        <dd>{{ formatDate(selected.on_date) }}</dd>
                        <dt>Valor</dt>
                        <dd>{{ money(formatSigned(selected.delta, 'money')) }}</dd>
                        <template v-if="selected.notes && !valuesHidden"
                            ><dt>Nota</dt>
                            <dd>{{ selected.notes }}</dd></template
                        >
                    </dl>
                    <button
                        v-if="!valuesHidden && card.active && selected.kind === 'expense' && !selected.refunded"
                        type="button"
                        class="btn btn-control mt-5 min-h-11"
                        @click="openForm('refund', selected)"
                    >
                        Estornar
                    </button>
                </PanelDialog>
                <nav
                    v-if="entries.prev_page_url || entries.next_page_url"
                    class="mt-4 flex gap-2"
                    aria-label="Páginas dos lançamentos"
                >
                    <Link v-if="entries.prev_page_url" :href="entries.prev_page_url" class="btn btn-control min-h-11"
                        >Anteriores</Link
                    >
                    <Link v-if="entries.next_page_url" :href="entries.next_page_url" class="btn btn-control min-h-11"
                        >Mais antigos</Link
                    >
                </nav>
            </section>
            <section aria-labelledby="categories-title">
                <h2 id="categories-title" class="section-title">Gastos por categoria</h2>
                <p v-if="!categoryBars.length" class="text-sm text-secondary">Nenhum gasto líquido neste mês.</p>
                <ul v-else class="grid gap-4">
                    <li v-for="row in categoryBars" :key="row.key">
                        <div class="flex justify-between gap-2 text-sm">
                            <span>{{ row.label }}</span>
                            <span class="font-semibold">{{ money(formatBRL(row.amount)) }}</span>
                        </div>
                        <svg
                            v-if="!valuesHidden"
                            viewBox="0 0 100 8"
                            preserveAspectRatio="none"
                            class="mt-2 h-2 w-full overflow-hidden rounded-full"
                            aria-hidden="true"
                        >
                            <rect width="100" height="8" class="fill-control" />
                            <rect :width="row.width" height="8" class="fill-brand" />
                        </svg>
                    </li>
                </ul>
            </section>
        </div>
    </AppLayout>
</template>
