<script setup lang="ts">
import { Link } from '@inertiajs/vue3';
import { computed, nextTick, ref } from 'vue';

import HeroAmount from '@/components/HeroAmount.vue';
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
const formRegion = ref<HTMLElement | null>(null);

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

async function openForm(form: NonNullable<typeof editor.value>, entry: Entry | null = null) {
    original.value = entry;
    editor.value = form;
    await nextTick();
    formRegion.value?.focus();
}

function closeForm() {
    editor.value = null;
    original.value = null;
}
</script>

<template>
    <AppLayout title="Cartão alimentação">
        <template #summary>
            <div v-if="card && summary" class="mt-5">
                <p class="text-hero-label">Saldo disponível · {{ card.name }}</p>
                <HeroAmount :value="summary.balance" />
                <dl class="grid grid-cols-2 gap-x-4 gap-y-4 text-sm sm:grid-cols-4">
                    <div>
                        <dt class="text-hero-muted">Recargas do mês</dt>
                        <dd class="mt-1 text-base font-semibold">{{ money(formatBRL(summary.received)) }}</dd>
                    </div>
                    <div>
                        <dt class="text-hero-muted">Gasto líquido do mês</dt>
                        <dd class="mt-1 text-base font-semibold">{{ money(formatBRL(summary.spent)) }}</dd>
                    </div>
                    <div>
                        <dt class="text-hero-muted">Gasto médio por dia</dt>
                        <dd class="mt-1 text-base font-semibold">{{ money(formatBRL(summary.daily_average)) }}</dd>
                    </div>
                    <div v-if="summary.recharge">
                        <dt class="text-hero-muted">Disponível por dia</dt>
                        <dd class="mt-1 text-base font-semibold">
                            {{ money(formatBRL(summary.recharge.daily_budget)) }}
                        </dd>
                        <dd class="text-hero-muted">
                            Até {{ formatDate(summary.recharge.next_on) }} · {{ summary.recharge.days }} dias
                        </dd>
                    </div>
                </dl>
                <p
                    v-if="summary.recharge?.overdue_amount && summary.recharge.projected_balance !== null"
                    class="mt-5 max-w-xl border-t border-hero-divider pt-4 text-sm text-hero-label"
                >
                    Faltam {{ money(formatBRL(summary.recharge.overdue_amount)) }} da recarga deste mês. No ritmo atual,
                    o saldo projetado antes da próxima data de recarga é
                    {{ money(formatBRL(summary.recharge.projected_balance)) }}.
                </p>
                <div v-if="card.active" class="mt-6 grid grid-cols-2 gap-3 sm:flex">
                    <button
                        type="button"
                        class="btn min-h-12 justify-center bg-white px-5 text-black"
                        @click="openForm('expense')"
                    >
                        + Gasto
                    </button>
                    <button
                        type="button"
                        class="btn min-h-12 justify-center bg-hero-control px-5 text-white"
                        @click="openForm('recharge')"
                    >
                        + Recarga
                    </button>
                </div>
            </div>
        </template>

        <div class="flex flex-wrap items-center gap-2">
            <Link
                v-for="item in cards"
                :key="item.id"
                :href="`/meal-cards/${item.id}`"
                :aria-current="item.id === card?.id ? 'page' : undefined"
                class="btn min-h-11"
                :class="item.id === card?.id ? 'btn-action' : 'btn-control'"
                @click="closeForm"
            >
                {{ item.name }}
            </Link>
            <button type="button" class="btn btn-control min-h-11" @click="openForm('create-card')">+ Cartão</button>
        </div>

        <div v-if="card" class="mt-4 flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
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

        <section
            v-if="editor"
            ref="formRegion"
            tabindex="-1"
            class="mt-6 rounded-[24px] border border-divider p-5 sm:p-7"
        >
            <CardForm
                v-if="editor === 'create-card' || editor === 'edit-card'"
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
        </section>

        <p v-if="!card && !editor" class="mt-6 text-secondary">Cadastre seu cartão para registrar recargas e gastos.</p>

        <div v-if="card && entries" class="mt-8 grid gap-9 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
            <section aria-labelledby="history-title">
                <h2 id="history-title" class="section-title">Lançamentos</h2>
                <p v-if="!entries.data.length" class="text-sm text-secondary">Nenhum lançamento nesta página.</p>
                <ul v-else class="divide-y divide-divider">
                    <li v-for="entry in entries.data" :key="entry.id" class="grid gap-1 py-4">
                        <div class="flex items-start justify-between gap-3">
                            <div class="min-w-0">
                                <p class="font-semibold break-words">{{ entry.merchant ?? entryKinds[entry.kind] }}</p>
                                <p class="mt-1 text-sm text-secondary">
                                    {{
                                        entry.kind === 'expense' && entry.category
                                            ? categories[entry.category]
                                            : entryKinds[entry.kind]
                                    }}
                                    <span v-if="entry.refunded"> · Estornado</span>
                                </p>
                            </div>
                            <div class="shrink-0 text-right">
                                <p
                                    class="font-semibold"
                                    :class="{ 'text-positive': !valuesHidden && !entry.delta.startsWith('-') }"
                                >
                                    {{ money(formatSigned(entry.delta, 'money')) }}
                                </p>
                                <time :datetime="entry.on_date" class="mt-1 block text-sm text-secondary">{{
                                    formatDate(entry.on_date)
                                }}</time>
                            </div>
                        </div>
                        <p v-if="entry.notes" class="text-sm wrap-break-word text-secondary">{{ entry.notes }}</p>
                        <button
                            v-if="card.active && entry.kind === 'expense' && !entry.refunded"
                            type="button"
                            class="btn btn-control mt-1 min-h-11 justify-self-start"
                            @click="openForm('refund', entry)"
                        >
                            Estornar
                        </button>
                    </li>
                </ul>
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
