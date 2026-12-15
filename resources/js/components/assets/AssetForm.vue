<script setup lang="ts">
import { router, useForm } from '@inertiajs/vue3';
import { computed, ref } from 'vue';

import LoadingSpinner from '@/components/LoadingSpinner.vue';
import { diffFields, type Asset } from '@/lib/catalog';
import { assetClasses, priceSources } from '@/lib/labels';
import { formatAlphaCodeMask, formatTickerMask } from '@/lib/masks';
import { valuesHidden } from '@/lib/privacy';
import { notify } from '@/lib/toast';

const props = defineProps<{
    asset?: Asset | null;
}>();

const emit = defineEmits<{ saved: []; cancel: [] }>();

const form = useForm({
    symbol: props.asset?.symbol ?? '',
    name: props.asset?.name ?? '',
    class: props.asset?.class ?? 'stock',
    currency: props.asset?.currency ?? 'BRL',
    sector: props.asset?.sector ?? '',
    is_financial: props.asset?.is_financial ?? false,
    price_source: props.asset?.price_source ?? 'brapi',
});

const confirmingDelete = ref(false);
const deleting = ref(false);

const knownFields = new Set(['symbol', 'name', 'class', 'currency', 'sector', 'is_financial', 'price_source']);
const otherErrors = computed(() =>
    Object.entries(form.errors)
        .filter(([field]) => !knownFields.has(field))
        .map(([, message]) => message),
);

function onSymbolInput(event: Event) {
    const el = event.target as HTMLInputElement;
    const masked = formatTickerMask(el.value, 40);
    form.symbol = masked;
    if (el.value !== masked) el.value = masked;
}

function onCurrencyInput(event: Event) {
    const el = event.target as HTMLInputElement;
    const masked = formatAlphaCodeMask(el.value, 3);
    form.currency = masked;
    if (el.value !== masked) el.value = masked;
}

function normalized() {
    return {
        symbol: form.symbol.trim().toUpperCase(),
        name: form.name.trim(),
        class: form.class,
        currency: form.currency.trim().toUpperCase(),
        sector: form.sector.trim() || null,
        is_financial: Boolean(form.is_financial),
        price_source: form.price_source,
    };
}

function submit() {
    const payload = normalized();

    if (props.asset) {
        const original = {
            symbol: props.asset.symbol,
            name: props.asset.name,
            class: props.asset.class,
            currency: props.asset.currency,
            sector: props.asset.sector ?? null,
            is_financial: props.asset.is_financial,
            price_source: props.asset.price_source,
        };
        const changes = diffFields(original, payload);
        if (!Object.keys(changes).length) {
            emit('saved');
            return;
        }
        form.transform(() => changes).patch(`/assets/${props.asset.id}`, {
            preserveScroll: true,
            onSuccess: () => {
                notify('Ativo atualizado');
                emit('saved');
            },
        });
    } else {
        form.transform(() => payload).post('/assets', {
            preserveScroll: true,
            onSuccess: () => {
                notify('Ativo criado');
                emit('saved');
            },
        });
    }
}

function remove() {
    if (!props.asset) return;
    deleting.value = true;
    router.delete(`/assets/${props.asset.id}`, {
        preserveScroll: true,
        onSuccess: () => {
            notify('Ativo excluído', 'info');
            emit('saved');
        },
        onFinish: () => {
            deleting.value = false;
        },
    });
}
</script>

<template>
    <p
        v-if="asset?.ledger_error && !valuesHidden"
        role="alert"
        class="mb-5 rounded-xl border border-negative/40 px-4 py-3 text-sm text-negative"
    >
        Erro no cálculo da posição: {{ asset.ledger_error }}
    </p>

    <form class="dialog-form" @submit.prevent="submit">
        <div class="grid grid-cols-1 gap-[18px] min-[420px]:grid-cols-[1fr_110px]">
            <label>
                Código (ticker)
                <input
                    :value="form.symbol"
                    class="field uppercase"
                    required
                    maxlength="40"
                    placeholder="Ex.: ITSA4, HGLG11, BTC"
                    autocomplete="off"
                    :aria-invalid="!!form.errors.symbol"
                    @input="onSymbolInput"
                />
                <span v-if="form.errors.symbol" role="alert" class="text-sm text-negative">{{
                    form.errors.symbol
                }}</span>
            </label>

            <label>
                Moeda
                <input
                    :value="form.currency"
                    class="field uppercase"
                    required
                    minlength="3"
                    maxlength="3"
                    placeholder="BRL"
                    autocomplete="off"
                    :aria-invalid="!!form.errors.currency"
                    @input="onCurrencyInput"
                />
                <span v-if="form.errors.currency" role="alert" class="text-sm text-negative">{{
                    form.errors.currency
                }}</span>
            </label>
        </div>

        <label>
            Nome
            <input
                v-model="form.name"
                class="field"
                required
                maxlength="160"
                placeholder="Ex.: Itaúsa PN"
                :aria-invalid="!!form.errors.name"
            />
            <span v-if="form.errors.name" role="alert" class="text-sm text-negative">{{ form.errors.name }}</span>
        </label>

        <div class="grid grid-cols-1 gap-[18px] min-[420px]:grid-cols-2">
            <label>
                Classe
                <select v-model="form.class" class="field" :aria-invalid="!!form.errors.class">
                    <option v-for="(label, value) in assetClasses" :key="value" :value="value">{{ label }}</option>
                </select>
                <span v-if="form.errors.class" role="alert" class="text-sm text-negative">{{ form.errors.class }}</span>
            </label>

            <label>
                Fonte de cotação
                <select v-model="form.price_source" class="field" :aria-invalid="!!form.errors.price_source">
                    <option v-for="(label, value) in priceSources" :key="value" :value="value">{{ label }}</option>
                </select>
                <span v-if="form.errors.price_source" role="alert" class="text-sm text-negative">{{
                    form.errors.price_source
                }}</span>
            </label>
        </div>

        <label>
            Setor (opcional)
            <input
                v-model="form.sector"
                class="field"
                maxlength="120"
                placeholder="Ex.: Bancos, Logística, Energia"
                :aria-invalid="!!form.errors.sector"
            />
            <span v-if="form.errors.sector" role="alert" class="text-sm text-negative">{{ form.errors.sector }}</span>
        </label>

        <label class="!flex min-h-11 cursor-pointer items-center gap-3 text-sm">
            <input v-model="form.is_financial" type="checkbox" class="size-5 shrink-0" />
            <span>Instituição financeira</span>
        </label>

        <p v-for="message in otherErrors" :key="message" role="alert" class="text-sm text-negative">{{ message }}</p>

        <div class="flex flex-col gap-2">
            <button
                type="submit"
                :disabled="form.processing"
                :aria-busy="form.processing || undefined"
                class="btn btn-action w-full"
            >
                <LoadingSpinner v-if="form.processing" />
                {{ form.processing ? (asset ? 'Salvando…' : 'Criando…') : asset ? 'Salvar alterações' : 'Criar ativo' }}
            </button>
            <button type="button" class="btn btn-control w-full" @click="emit('cancel')">Cancelar</button>
        </div>
    </form>

    <div v-if="asset" class="mt-6 border-t border-divider pt-5">
        <template v-if="confirmingDelete">
            <p class="mb-3 text-sm text-ink">Excluir <strong>{{ asset.symbol }}</strong>?</p>
            <div class="flex flex-wrap gap-2">
                <button
                    type="button"
                    :disabled="deleting"
                    :aria-busy="deleting || undefined"
                    class="btn btn-action min-h-11"
                    @click="remove"
                >
                    <LoadingSpinner v-if="deleting" />
                    {{ deleting ? 'Excluindo…' : 'Confirmar exclusão' }}
                </button>
                <button type="button" class="btn btn-control min-h-11" @click="confirmingDelete = false">
                    Cancelar
                </button>
            </div>
        </template>
        <button v-else type="button" class="btn btn-control min-h-11 text-negative" @click="confirmingDelete = true">
            Excluir ativo
        </button>
    </div>
</template>
