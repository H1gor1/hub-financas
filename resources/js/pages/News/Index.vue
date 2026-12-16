<script setup lang="ts">
import { Link, router, useForm } from '@inertiajs/vue3';
import { computed, onBeforeUnmount, ref } from 'vue';
import AppLayout from '@/layouts/AppLayout.vue';
import AssetAvatar from '@/components/AssetAvatar.vue';
import LoadingSpinner from '@/components/LoadingSpinner.vue';
import PanelDialog from '@/components/PanelDialog.vue';
import SaveButton from '@/components/SaveButton.vue';
import NewsList, { type NewsAsset } from '@/components/news/NewsList.vue';
import { dateTime, type NewsCard, type NewsRun } from '@/lib/news';
import { showSaved } from '@/lib/motion';
import { notify } from '@/lib/toast';

interface Source {
    id: number;
    asset_id: number | null;
    label: string;
    url: string;
    min_interval_hours: number;
    last_ok_at: string | null;
    last_error: string | null;
}

const props = defineProps<{
    items: NewsCard[];
    assets: NewsAsset[];
    options: NewsAsset[];
    sources: Source[];
    selected: number | null;
    configured: boolean;
    last_run: NewsRun | null;
}>();

const byId = computed(() => Object.fromEntries(props.assets.map((asset) => [asset.id, asset])));
const optionsById = computed(() => Object.fromEntries(props.options.map((asset) => [asset.id, asset])));

const refresh = useForm({});
const waiting = ref(false);
let poll: ReturnType<typeof setInterval> | undefined;
const running = computed(
    () =>
        waiting.value ||
        (props.last_run?.status === 'running' && Date.now() - Date.parse(props.last_run.started_at) < 45 * 60_000),
);

function refreshNews() {
    const previous = props.last_run?.id ?? 0;
    refresh.post('/news/refresh', {
        preserveScroll: true,
        onSuccess: () => {
            notify('Buscando notícias no notebook…', 'info');
            follow(previous);
        },
        onError: (errors) => notify(Object.values(errors)[0] ?? 'Não foi possível atualizar agora.', 'error'),
    });
}

/** Recarrega a cada 4 s até a rodada nova terminar (no máximo ~5 min). */
function follow(previous: number) {
    waiting.value = true;
    let tries = 0;
    clearInterval(poll);
    poll = setInterval(() => {
        tries += 1;
        router.reload({
            only: ['items', 'assets', 'sources', 'last_run'],
            onSuccess: () => {
                const run = props.last_run;
                if ((run && run.id !== previous && run.status !== 'running') || tries > 75) {
                    clearInterval(poll);
                    waiting.value = false;
                    if (run?.notice) notify(run.notice, run.firecrawl === 'offline' ? 'error' : 'info');
                    else if (run) notify(run.created ? `${run.created} notícia(s) nova(s)` : 'Nenhuma notícia nova');
                }
            },
        });
    }, 4000);
}
onBeforeUnmount(() => clearInterval(poll));

const adding = ref(false);
const form = useForm({ label: '', url: '', asset_id: '' as number | '', min_interval_hours: 12 });
function addSource() {
    form.transform((data) => ({ ...data, asset_id: data.asset_id === '' ? null : data.asset_id })).post(
        '/news/sources',
        {
            preserveScroll: true,
            onSuccess: async () => {
                await showSaved();
                notify('Página adicionada. Ela será lida na próxima atualização.');
                form.reset();
                adding.value = false;
            },
        },
    );
}

const removing = ref<number>();
function removeSource(source: Source) {
    if (!window.confirm(`Parar de acompanhar "${source.label}"?`)) return;
    removing.value = source.id;
    router.delete(`/news/sources/${source.id}`, {
        preserveScroll: true,
        onSuccess: () => notify('Página removida'),
        onFinish: () => (removing.value = undefined),
    });
}

function host(url: string) {
    try {
        return new URL(url).host.replace(/^www\./, '');
    } catch {
        return url;
    }
}
</script>
<template>
    <AppLayout title="Notícias">
        <section class="mx-auto max-w-3xl space-y-6 py-8">
            <div class="rounded-3xl bg-hero p-6 text-hero-text sm:p-8">
                <p class="text-sm text-hero-muted">Ativos da carteira · Firecrawl no notebook</p>
                <h1 class="mt-2 text-3xl font-semibold">Notícias</h1>
                <p class="mt-3 max-w-lg text-hero-muted">
                    Fatos relevantes, proventos e comunicados dos seus ativos. Os resumos são trechos das próprias
                    páginas, sem opinião nem recomendação de investimento.
                </p>
                <div class="mt-6 flex flex-wrap items-center gap-3">
                    <button
                        type="button"
                        class="primary-action"
                        :disabled="!configured || refresh.processing || running"
                        :aria-busy="refresh.processing || running || undefined"
                        @click="refreshNews"
                    >
                        <LoadingSpinner v-if="refresh.processing || running" />
                        <span aria-live="polite">{{
                            refresh.processing ? 'Solicitando…' : running ? 'Buscando…' : 'Atualizar notícias'
                        }}</span>
                    </button>
                    <Link href="/status" class="btn h-[49px] bg-hero-control text-hero-text">Status</Link>
                </div>
                <p v-if="!configured" class="mt-5 font-semibold">
                    Defina FIRECRAWL_URL no servidor para buscar notícias.
                </p>
                <p v-else-if="last_run" class="mt-5 text-sm text-hero-muted">
                    Última busca: {{ dateTime(last_run.finished_at ?? last_run.started_at) }}
                    <span v-if="last_run.notice" class="font-semibold text-hero-text"> · {{ last_run.notice }}</span>
                </p>
            </div>

            <nav v-if="assets.length" aria-label="Filtrar por ativo" class="-mx-1 flex gap-2 overflow-x-auto px-1 pb-1">
                <Link
                    href="/news"
                    preserve-scroll
                    class="btn min-h-11 shrink-0"
                    :class="selected === null ? 'btn-action' : 'bg-control'"
                    :aria-current="selected === null ? 'page' : undefined"
                    >Todos</Link
                >
                <Link
                    v-for="asset in assets"
                    :key="asset.id"
                    :href="`/news?asset=${asset.id}`"
                    preserve-scroll
                    class="btn min-h-11 shrink-0 gap-2"
                    :class="selected === asset.id ? 'btn-action' : 'bg-control'"
                    :aria-current="selected === asset.id ? 'page' : undefined"
                >
                    <AssetAvatar
                        class="size-6!"
                        :name="asset.symbol"
                        :logo-url="asset.logo_url"
                        :asset-class="asset.class"
                    />{{ asset.symbol }}
                </Link>
            </nav>

            <NewsList v-if="items.length" :items="items" :assets="byId" />
            <div v-else class="empty">
                {{
                    selected
                        ? 'Nenhuma notícia deste ativo ainda.'
                        : 'Nenhuma notícia ainda. Elas chegam às 7h e às 18h, ou quando você atualizar.'
                }}
            </div>

            <section class="space-y-3">
                <div class="flex flex-wrap items-center justify-between gap-3">
                    <h2 class="section-title">Páginas de RI</h2>
                    <button
                        type="button"
                        class="btn btn-control min-h-11"
                        aria-haspopup="dialog"
                        @click="adding = true"
                    >
                        Adicionar página
                    </button>
                </div>
                <p class="text-sm text-secondary">
                    Páginas públicas de comunicados ou relatórios. Uma nova entrada aparece quando o conteúdo muda.
                    Sites que pedem para não serem lidos (robots.txt) ficam de fora.
                </p>
                <article
                    v-for="source in sources"
                    :key="source.id"
                    class="flex items-center gap-3 rounded-2xl border border-divider p-4"
                >
                    <AssetAvatar
                        :name="
                            source.asset_id && optionsById[source.asset_id]
                                ? optionsById[source.asset_id].symbol
                                : source.label
                        "
                        :logo-url="source.asset_id ? optionsById[source.asset_id]?.logo_url : null"
                        :asset-class="source.asset_id ? optionsById[source.asset_id]?.class : null"
                    />
                    <div class="min-w-0 flex-1">
                        <strong class="block leading-snug">{{ source.label }}</strong>
                        <small class="block truncate text-secondary">
                            {{ host(source.url) }} · a cada {{ source.min_interval_hours }} h
                        </small>
                        <small v-if="source.last_error" class="block text-negative">{{ source.last_error }}</small>
                        <small v-else-if="source.last_ok_at" class="block text-positive">
                            Lida em {{ dateTime(source.last_ok_at) }}
                        </small>
                        <small v-else class="block text-secondary">Aguardando a primeira leitura</small>
                    </div>
                    <button
                        type="button"
                        class="btn min-h-11 bg-control"
                        :disabled="removing === source.id"
                        :aria-busy="removing === source.id || undefined"
                        :aria-label="`Remover ${source.label}`"
                        @click="removeSource(source)"
                    >
                        <LoadingSpinner v-if="removing === source.id" />Remover
                    </button>
                </article>
            </section>
        </section>

        <PanelDialog v-if="adding" title="Acompanhar página de RI" @close="adding = false">
            <form class="dialog-form grid gap-4" @submit.prevent="addSource">
                <label class="grid gap-1.5 text-sm">
                    Nome
                    <input
                        v-model="form.label"
                        class="field min-h-11"
                        required
                        maxlength="120"
                        placeholder="Ex.: Comunicados Petrobras"
                        :aria-invalid="!!form.errors.label"
                    />
                    <span v-if="form.errors.label" class="text-negative">{{ form.errors.label }}</span>
                </label>
                <label class="grid gap-1.5 text-sm">
                    Endereço (https)
                    <input
                        v-model.trim="form.url"
                        class="field min-h-11"
                        type="url"
                        inputmode="url"
                        autocapitalize="off"
                        autocomplete="off"
                        spellcheck="false"
                        required
                        maxlength="2000"
                        placeholder="https://ri.empresa.com.br/comunicados"
                        :aria-invalid="!!form.errors.url"
                    />
                    <span v-if="form.errors.url" class="text-negative">{{ form.errors.url }}</span>
                </label>
                <label class="grid gap-1.5 text-sm">
                    Ativo
                    <select v-model="form.asset_id" class="field min-h-11">
                        <option value="">Nenhum</option>
                        <option v-for="asset in options" :key="asset.id" :value="asset.id">
                            {{ asset.symbol }} · {{ asset.name }}
                        </option>
                    </select>
                </label>
                <label class="grid gap-1.5 text-sm">
                    Ler no máximo a cada
                    <select v-model.number="form.min_interval_hours" class="field min-h-11">
                        <option :value="12">12 horas</option>
                        <option :value="24">1 dia</option>
                        <option :value="72">3 dias</option>
                        <option :value="168">1 semana</option>
                    </select>
                </label>
                <SaveButton :form="form" label="Acompanhar" pending="Salvando…" />
            </form>
        </PanelDialog>
    </AppLayout>
</template>
