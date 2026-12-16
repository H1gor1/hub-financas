<script setup lang="ts">
import { Link, router } from '@inertiajs/vue3';
import { computed, ref } from 'vue';
import AppLayout from '@/layouts/AppLayout.vue';
import LoadingSpinner from '@/components/LoadingSpinner.vue';
import { dateTime, duration, firecrawlHealth, jobLabel, type NewsRun } from '@/lib/news';

interface Run {
    id: number;
    job: string;
    status: 'running' | 'succeeded' | 'failed';
    started_at: string;
    finished_at: string | null;
    error: string | null;
}

interface Quota {
    provider: string;
    cycle: string;
    used: number;
    limit_total: number | null;
    remaining: number | null;
    reset_at: string | null;
    blocked_until: string | null;
}

const props = defineProps<{
    runs: Run[];
    quotas: Quota[];
    brapi: { remaining: number; reserve: number };
    firecrawl: { configured: boolean; last_run: NewsRun | null };
}>();

const health = computed(() => firecrawlHealth(props.firecrawl.configured, props.firecrawl.last_run));
const healthText = {
    online: 'Respondendo',
    offline: 'Indisponível na última tentativa',
    disabled: 'Desligado (FIRECRAWL_URL vazio)',
    unknown: 'Ainda não consultado',
} as const;
const providers: Record<string, string> = { brapi: 'brapi.dev', coingecko: 'CoinGecko' };

function usage(quota: Quota) {
    const limit = quota.limit_total ?? (quota.remaining !== null ? quota.used + quota.remaining : null);
    return limit ? Math.min(1, quota.used / limit) : null;
}

const reloading = ref(false);
function reload() {
    router.reload({
        onStart: () => (reloading.value = true),
        onFinish: () => (reloading.value = false),
    });
}
</script>
<template>
    <AppLayout title="Status">
        <section class="mx-auto max-w-3xl space-y-6 py-8">
            <div class="flex flex-wrap items-end justify-between gap-3">
                <div>
                    <h1 class="text-3xl font-semibold">Status</h1>
                    <p class="mt-1 text-secondary">Integrações, cotas gratuitas e execuções automáticas.</p>
                </div>
                <button
                    type="button"
                    class="btn btn-control min-h-11"
                    :disabled="reloading"
                    :aria-busy="reloading || undefined"
                    @click="reload"
                >
                    <LoadingSpinner v-if="reloading" />{{ reloading ? 'Atualizando…' : 'Recarregar' }}
                </button>
            </div>

            <article class="rounded-2xl border border-divider p-5">
                <div class="flex items-center gap-3">
                    <span
                        class="size-3 shrink-0 rounded-full"
                        :class="{
                            'bg-positive': health === 'online',
                            'bg-negative': health === 'offline',
                            'bg-divider': health === 'disabled' || health === 'unknown',
                        }"
                        aria-hidden="true"
                    />
                    <div class="min-w-0 flex-1">
                        <h2 class="font-semibold">Notebook Firecrawl</h2>
                        <p class="text-sm" :class="health === 'offline' ? 'text-negative' : 'text-secondary'">
                            {{ healthText[health] }}
                        </p>
                    </div>
                    <Link href="/news" class="btn min-h-11 bg-control">Notícias</Link>
                </div>
                <p v-if="firecrawl.last_run" class="mt-3 text-sm text-secondary">
                    Última rodada {{ dateTime(firecrawl.last_run.finished_at ?? firecrawl.last_run.started_at) }} ·
                    {{ firecrawl.last_run.created }} nova(s)
                    <template v-if="firecrawl.last_run.failures">
                        · {{ firecrawl.last_run.failures }} página(s) sem leitura</template
                    >
                </p>
                <p v-if="health === 'offline'" class="mt-2 text-sm text-secondary">
                    Cotações e carteira seguem normais. A próxima rodada tenta de novo às 7h ou às 18h.
                </p>
            </article>

            <section class="space-y-3">
                <h2 class="section-title">Cotas de API</h2>
                <article v-if="!quotas.length" class="empty">Nenhuma chamada registrada ainda.</article>
                <article v-for="quota in quotas" :key="quota.provider" class="rounded-2xl border border-divider p-5">
                    <div class="flex items-baseline justify-between gap-3">
                        <h3 class="font-semibold">{{ providers[quota.provider] ?? quota.provider }}</h3>
                        <span class="text-sm text-secondary">
                            {{ quota.remaining ?? '—' }} restantes
                            <template v-if="quota.limit_total"> de {{ quota.limit_total }}</template>
                        </span>
                    </div>
                    <div
                        v-if="usage(quota) !== null"
                        class="mt-3 h-2 rounded-full bg-control"
                        role="meter"
                        :aria-valuenow="Math.round((usage(quota) ?? 0) * 100)"
                        aria-valuemin="0"
                        aria-valuemax="100"
                        :aria-label="`Uso da cota ${quota.provider}`"
                    >
                        <div
                            class="h-full rounded-full"
                            :class="(usage(quota) ?? 0) > 0.8 ? 'bg-negative' : 'bg-brand'"
                            :style="{ width: (usage(quota) ?? 0) * 100 + '%' }"
                        />
                    </div>
                    <p class="mt-2 text-sm text-secondary">
                        {{ quota.used }} usadas no ciclo
                        <template v-if="quota.reset_at"> · renova {{ dateTime(quota.reset_at) }}</template>
                        <template v-if="quota.provider === 'brapi'">
                            · reserva para o botão: {{ brapi.reserve }}</template
                        >
                    </p>
                    <p v-if="quota.blocked_until" class="mt-1 text-sm text-negative">
                        Pausada até {{ dateTime(quota.blocked_until) }}
                    </p>
                </article>
            </section>

            <section class="space-y-3">
                <h2 class="section-title">Execuções recentes</h2>
                <div v-if="!runs.length" class="empty">Nenhuma execução registrada.</div>
                <ul v-else class="divide-y divide-divider rounded-2xl border border-divider">
                    <li v-for="run in runs" :key="run.id" class="flex items-start gap-3 p-4">
                        <span
                            class="mt-1.5 size-2.5 shrink-0 rounded-full"
                            :class="{
                                'bg-positive': run.status === 'succeeded' && !run.error,
                                'bg-brand': run.status === 'succeeded' && run.error,
                                'bg-negative': run.status === 'failed',
                                'bg-divider': run.status === 'running',
                            }"
                            aria-hidden="true"
                        />
                        <div class="min-w-0 flex-1">
                            <div class="flex flex-wrap items-baseline justify-between gap-x-3">
                                <strong>{{ jobLabel(run.job) }}</strong>
                                <small class="text-secondary">{{ dateTime(run.started_at) }}</small>
                            </div>
                            <small class="block text-secondary">
                                {{
                                    run.status === 'failed'
                                        ? 'Falhou'
                                        : run.status === 'running'
                                          ? 'Em andamento'
                                          : run.error
                                            ? 'Concluída com aviso'
                                            : 'Concluída'
                                }}
                                · {{ duration(run.started_at, run.finished_at) }}
                            </small>
                            <small
                                v-if="run.error"
                                class="mt-1 block break-words"
                                :class="run.status === 'failed' ? 'text-negative' : 'text-ink'"
                                >{{ run.error }}</small
                            >
                        </div>
                    </li>
                </ul>
            </section>
        </section>
    </AppLayout>
</template>
