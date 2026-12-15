<script setup lang="ts">
import { Link } from '@inertiajs/vue3';
import { computed, ref } from 'vue';

import AssetAvatar from '@/components/AssetAvatar.vue';
import AssetForm from '@/components/assets/AssetForm.vue';
import MoreMenu from '@/components/MoreMenu.vue';
import PanelDialog from '@/components/PanelDialog.vue';
import PrivacyToggle from '@/components/PrivacyToggle.vue';
import AppLayout from '@/layouts/AppLayout.vue';
import { filterAssets, groupAssetsByClass, type Asset } from '@/lib/catalog';
import { formatBRL, formatDate } from '@/lib/format';
import { assetClasses } from '@/lib/labels';
import { money, valuesHidden } from '@/lib/privacy';

const SEARCH_THRESHOLD = 6;

const props = defineProps<{ assets: Asset[] }>();

const search = ref('');
const allGroups = computed(() => groupAssetsByClass(props.assets));
const showSearch = computed(() => props.assets.length >= SEARCH_THRESHOLD);
const filtered = computed(() => (showSearch.value ? filterAssets(props.assets, search.value) : props.assets));
const groups = computed(() => groupAssetsByClass(filtered.value));

const summaryLine = computed(() => {
    const total = props.assets.length;
    if (!total) return 'Nenhum ativo cadastrado';
    const classCount = allGroups.value.length;
    const assetLabel = total === 1 ? '1 ativo' : `${total} ativos`;
    const classLabel = classCount === 1 ? '1 classe' : `${classCount} classes`;
    return `${assetLabel} em ${classLabel}`;
});

type DialogState = { kind: 'create' } | { kind: 'edit'; asset: Asset } | null;
const dialog = ref<DialogState>(null);

const dialogTitle = computed(() => {
    if (!dialog.value) return '';
    return dialog.value.kind === 'create' ? 'Novo ativo' : dialog.value.asset.symbol;
});

function openCreate() {
    dialog.value = { kind: 'create' };
}

function openEdit(asset: Asset) {
    dialog.value = { kind: 'edit', asset };
}

function closeDialog() {
    dialog.value = null;
}

function classAndCurrency(asset: Asset): string {
    const label = assetClasses[asset.class] ?? asset.class;
    const currency = asset.currency.toUpperCase();
    return currency === 'BRL' ? label : `${label} · ${currency}`;
}
</script>

<template>
    <AppLayout title="Ativos">
        <template #summary>
            <div class="flex flex-wrap items-end justify-between gap-6 py-10 max-[800px]:py-8">
                <div class="min-w-0">
                    <div
                        class="flex items-center gap-3 text-[20px] tracking-[-0.5px] text-hero-label max-[800px]:text-[18px]"
                    >
                        <span>Cadastro</span>
                        <PrivacyToggle />
                    </div>
                    <p
                        class="mt-2 text-[clamp(30px,4vw,48px)] leading-[1.1] font-[520] tracking-[-0.04em] text-hero-text"
                    >
                        Ativos
                    </p>
                    <p class="mt-2 text-sm text-hero-muted">{{ summaryLine }}</p>
                </div>

                <div class="flex flex-wrap items-center gap-3">
                    <button type="button" class="primary-action" aria-haspopup="dialog" @click="openCreate()">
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
                        Novo ativo
                    </button>
                    <MoreMenu />
                </div>
            </div>
        </template>

        <section class="single-list" aria-label="Lista de ativos">
            <div v-if="!assets.length" class="rounded-[20px] border border-divider px-6 py-10 text-center">
                <h2 class="text-lg font-semibold tracking-[-0.02em]">Nenhum ativo cadastrado</h2>
                <p class="mx-auto mt-2 max-w-md text-sm text-secondary">
                    Cadastre ações, FIIs, ETFs, renda fixa ou cripto manualmente, ou importe suas planilhas da B3.
                </p>
                <div class="mt-6 flex flex-wrap justify-center gap-3">
                    <button type="button" class="btn btn-control min-h-11" aria-haspopup="dialog" @click="openCreate()">
                        Novo ativo
                    </button>
                    <Link href="/imports" class="btn btn-control min-h-11">Importar da B3</Link>
                </div>
            </div>

            <template v-else>
                <div v-if="showSearch" class="mb-7">
                    <label class="sr-only" for="assets-search">Buscar ativos</label>
                    <input
                        id="assets-search"
                        v-model="search"
                        type="search"
                        class="field min-h-11 w-full min-[801px]:w-80"
                        placeholder="Buscar por código, nome, classe ou setor"
                    />
                </div>

                <div v-if="!groups.length" class="py-8 text-center">
                    <p class="text-sm text-secondary">Nenhum ativo encontrado para "{{ search.trim() }}".</p>
                    <button type="button" class="btn btn-control mt-4 min-h-11" @click="search = ''">
                        Limpar busca
                    </button>
                </div>

                <TransitionGroup name="records" tag="div" class="relative space-y-8">
                    <section v-for="group in groups" :key="group.key" :aria-labelledby="`asset-group-${group.key}`">
                        <div class="mb-2 flex items-baseline justify-between gap-2">
                            <h2 :id="`asset-group-${group.key}`" class="section-title mb-0">{{ group.label }}</h2>
                            <span class="text-sm text-secondary">{{ group.assets.length }}</span>
                        </div>

                        <TransitionGroup
                            name="records"
                            tag="div"
                            class="relative overflow-hidden rounded-[20px] border border-divider"
                        >
                            <button
                                v-for="asset in group.assets"
                                :key="asset.id"
                                :data-record="`/assets/${asset.id}`"
                                type="button"
                                class="row record card-row"
                                aria-haspopup="dialog"
                                @click="openEdit(asset)"
                            >
                                <AssetAvatar
                                    :name="asset.symbol"
                                    :logo-url="asset.logo_url"
                                    :asset-class="asset.class"
                                    :alt="asset.name ? `Logo de ${asset.symbol} (${asset.name})` : undefined"
                                />
                                <span class="record-name">
                                    <strong>{{ asset.symbol }}</strong>
                                    <small>
                                        {{ asset.name }}
                                        <template v-if="asset.sector"> · {{ asset.sector }}</template>
                                    </small>
                                </span>
                                <span class="record-value">
                                    <strong>{{ classAndCurrency(asset) }}</strong>
                                    <small v-if="asset.ledger_error && !valuesHidden" class="text-negative">
                                        Erro no cálculo
                                    </small>
                                    <small v-else-if="asset.last_price != null" class="tabular-nums">
                                        {{ money(formatBRL(asset.last_price))
                                        }}<template v-if="asset.price_on"> · {{ formatDate(asset.price_on) }}</template>
                                    </small>
                                    <small v-else>Sem cotação</small>
                                </span>
                                <span class="shrink-0 text-secondary" aria-hidden="true">›</span>
                            </button>
                        </TransitionGroup>
                    </section>
                </TransitionGroup>
            </template>
        </section>

        <PanelDialog v-if="dialog" :title="dialogTitle" @close="closeDialog">
            <AssetForm
                :key="dialog.kind === 'edit' ? dialog.asset.id : 'new'"
                :asset="dialog.kind === 'edit' ? dialog.asset : null"
                @saved="closeDialog"
                @cancel="closeDialog"
            />
        </PanelDialog>
    </AppLayout>
</template>
