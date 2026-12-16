<script setup lang="ts">
import { useForm } from '@inertiajs/vue3';
import { computed, ref } from 'vue';

import AssetAvatar from '@/components/AssetAvatar.vue';
import DecimalInput from '@/components/DecimalInput.vue';
import MoneyInput from '@/components/MoneyInput.vue';
import SaveButton from '@/components/SaveButton.vue';
import type { AccountHolding, Asset } from '@/lib/catalog';
import { formatQuantity } from '@/lib/format';
import { showSaved } from '@/lib/motion';
import { valuesHidden } from '@/lib/privacy';
import { notify } from '@/lib/toast';

const props = defineProps<{
    account: { id: number; name: string };
    coins: Asset[];
    holdings: AccountHolding[];
    initialSymbol?: string | null;
}>();

const emit = defineEmits<{ saved: []; cancel: [] }>();

interface Coin {
    symbol: string;
    name: string;
    logoUrl: string | null;
}

// Moedas que o CoinGecko já cota sem configuração extra (mesmo mapa do backend).
const KNOWN: Coin[] = [
    { symbol: 'BTC', name: 'Bitcoin', logoUrl: null },
    { symbol: 'USDT', name: 'Tether', logoUrl: null },
    { symbol: 'USDC', name: 'USD Coin', logoUrl: null },
    { symbol: 'USDG', name: 'Global Dollar', logoUrl: null },
    { symbol: 'ETH', name: 'Ethereum', logoUrl: null },
    { symbol: 'SOL', name: 'Solana', logoUrl: null },
];

const choices = computed<Coin[]>(() => {
    const bySymbol = new Map<string, Coin>();
    for (const holding of props.holdings) {
        bySymbol.set(holding.symbol, { symbol: holding.symbol, name: holding.name, logoUrl: holding.logo_url });
    }
    for (const coin of KNOWN) {
        if (!bySymbol.has(coin.symbol)) bySymbol.set(coin.symbol, { ...coin });
    }
    for (const asset of props.coins) {
        const symbol = asset.symbol.toUpperCase();
        const known = bySymbol.get(symbol);
        if (known) {
            known.logoUrl ??= asset.logo_url ?? null;
            if (known.name === known.symbol) known.name = asset.name;
        } else {
            bySymbol.set(symbol, { symbol, name: asset.name, logoUrl: asset.logo_url ?? null });
        }
    }
    return [...bySymbol.values()];
});

const search = ref('');
const filtered = computed(() => {
    const query = search.value;
    if (!query) return choices.value;
    return choices.value.filter((coin) => coin.symbol.includes(query) || coin.name.toUpperCase().includes(query));
});
const canUseTyped = computed(
    () => search.value.length >= 2 && !choices.value.some((coin) => coin.symbol === search.value),
);

const form = useForm({
    symbol: props.initialSymbol ?? '',
    quantity: '',
    total_cost: '',
});

const current = computed(() => props.holdings.find((holding) => holding.symbol === form.symbol) ?? null);

function onSearch(event: Event) {
    const el = event.target as HTMLInputElement;
    search.value = el.value
        .toUpperCase()
        .replace(/[^A-Z0-9]/g, '')
        .slice(0, 12);
    el.value = search.value;
}

function pick(symbol: string) {
    form.symbol = symbol;
    form.clearErrors('symbol');
}

const knownFields = new Set(['symbol', 'quantity', 'total_cost']);
const otherErrors = computed(() =>
    Object.entries(form.errors)
        .filter(([field]) => !knownFields.has(field))
        .map(([, message]) => message),
);

function submit() {
    const symbol = form.symbol;
    form.transform((data) => ({
        symbol: data.symbol,
        quantity: data.quantity === '' ? null : data.quantity,
        total_cost: data.total_cost === '' ? null : data.total_cost,
    })).post(`/accounts/${props.account.id}/holdings`, {
        preserveScroll: true,
        onSuccess: async () => {
            await showSaved();
            notify(`Saldo de ${symbol} atualizado`);
            emit('saved');
        },
    });
}
</script>

<template>
    <div v-if="valuesHidden" class="space-y-4">
        <p class="text-sm text-secondary">Mostre os valores para informar o saldo desta carteira.</p>
        <button type="button" class="btn btn-control min-h-11 w-full" @click="emit('cancel')">Voltar</button>
    </div>

    <form v-else class="dialog-form" @submit.prevent="submit">
        <p class="text-sm leading-relaxed text-secondary">
            Abra o app da carteira, veja quanto você tem de cada moeda e digite aqui. O valor substitui o anterior; o
            Patrimônio só registra, nunca envia ordens.
        </p>

        <fieldset class="space-y-3">
            <legend class="mb-2 text-sm font-medium">Moeda</legend>
            <input
                type="search"
                class="field"
                placeholder="Buscar ou digitar o código (ex.: BTC)"
                aria-label="Buscar moeda"
                autocomplete="off"
                autocapitalize="characters"
                :value="search"
                @input="onSearch"
            />
            <div class="grid grid-cols-2 gap-2 min-[420px]:grid-cols-3" role="radiogroup" aria-label="Moeda">
                <button
                    v-for="coin in filtered"
                    :key="coin.symbol"
                    type="button"
                    role="radio"
                    :aria-checked="form.symbol === coin.symbol"
                    class="flex min-h-14 items-center gap-2.5 rounded-2xl border px-3 py-2 text-left transition-[background-color,border-color,transform] duration-[160ms] active:scale-[0.97] motion-reduce:transform-none"
                    :class="form.symbol === coin.symbol ? 'border-ink bg-control' : 'border-divider hover:bg-row-hover'"
                    @click="pick(coin.symbol)"
                >
                    <AssetAvatar :name="coin.symbol" :logo-url="coin.logoUrl" asset-class="crypto" />
                    <span class="min-w-0">
                        <strong class="block text-sm">{{ coin.symbol }}</strong>
                        <small class="block truncate text-xs text-secondary">{{ coin.name }}</small>
                    </span>
                </button>
                <button
                    v-if="canUseTyped"
                    type="button"
                    role="radio"
                    :aria-checked="form.symbol === search"
                    class="flex min-h-14 items-center gap-2.5 rounded-2xl border border-dashed px-3 py-2 text-left transition-[background-color,transform] duration-[160ms] active:scale-[0.97] motion-reduce:transform-none"
                    :class="form.symbol === search ? 'border-ink bg-control' : 'border-divider hover:bg-row-hover'"
                    @click="pick(search)"
                >
                    <AssetAvatar :name="search" asset-class="crypto" />
                    <span class="min-w-0">
                        <strong class="block text-sm">{{ search }}</strong>
                        <small class="block text-xs text-secondary">Outra moeda</small>
                    </span>
                </button>
            </div>
            <span v-if="form.errors.symbol" role="alert" class="text-sm text-negative">{{ form.errors.symbol }}</span>
        </fieldset>

        <template v-if="form.symbol">
            <label>
                Quantidade de {{ form.symbol }} que você tem hoje
                <DecimalInput
                    v-model="form.quantity"
                    :max-decimals="8"
                    placeholder="0,00000000"
                    required
                    :aria-invalid="!!form.errors.quantity"
                />
                <small v-if="current" class="text-xs text-secondary">
                    Registrado até agora: {{ formatQuantity(current.quantity) }} {{ current.symbol }}
                </small>
                <span v-if="form.errors.quantity" role="alert" class="text-sm text-negative">
                    {{ form.errors.quantity }}
                </span>
            </label>

            <label>
                Quanto pagou no total (opcional)
                <MoneyInput v-model="form.total_cost" currency="BRL" :aria-invalid="!!form.errors.total_cost" />
                <small class="text-xs text-secondary">
                    Serve só para calcular lucro ou prejuízo. Sem ele, usamos o preço médio ou a cotação do dia.
                </small>
                <span v-if="form.errors.total_cost" role="alert" class="text-sm text-negative">
                    {{ form.errors.total_cost }}
                </span>
            </label>
        </template>

        <p v-for="message in otherErrors" :key="message" role="alert" class="text-sm text-negative">{{ message }}</p>

        <div class="flex flex-col gap-2">
            <SaveButton
                v-if="form.symbol"
                :form="form"
                :label="`Salvar saldo de ${form.symbol}`"
                class="w-full"
                pending="Salvando…"
            />
            <button type="button" class="btn btn-control w-full" @click="emit('cancel')">Voltar</button>
        </div>
    </form>
</template>
