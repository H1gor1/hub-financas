<script setup lang="ts">
import { Link, useForm } from '@inertiajs/vue3';
import { onBeforeUnmount, onMounted, ref } from 'vue';
import type { PluggyConnect } from 'pluggy-connect-sdk';
import AppLayout from '@/layouts/AppLayout.vue';
import Initials from '@/components/Initials.vue';
import LoadingSpinner from '@/components/LoadingSpinner.vue';
import { notify } from '@/lib/toast';

interface Connection {
    item_id: string;
    institution: string;
    status: string;
    last_sync: string | null;
}

interface SyncJobRun {
    id: number;
    status: string;
    started_at: string;
    finished_at: string | null;
    error: string | null;
    stats: {
        status?: string;
        items_synced?: number;
        accounts_synced?: number;
        inserted?: number;
        updated?: number;
        matched_existing?: number;
        pending_count?: number;
    };
}

defineProps<{ configured: boolean; connections: Connection[]; last_sync_job: SyncJobRun | null }>();
const labels: Record<string, string> = {
    UPDATED: 'Atualizada',
    UPDATING: 'Atualizando',
    LOGIN_ERROR: 'Revise a autorização',
    WAITING_USER_INPUT: 'Aguardando confirmação',
    OUTDATED: 'Desatualizada',
    MERGING: 'Sincronizando',
};
const date = new Intl.DateTimeFormat('pt-BR', {
    dateStyle: 'short',
    timeStyle: 'short',
    timeZone: 'America/Sao_Paulo',
});
const form = useForm({ item_id: '' });
const syncForm = useForm({ item_id: '' as string | null });
const syncingTarget = ref<string>('');
const manual = ref('');
const busy = ref('');
let widget: PluggyConnect | undefined;
const controller = new AbortController();

const pendingKey = 'pluggy.pending';
onMounted(() => {
    if (new URLSearchParams(location.search).get('retorno') !== 'pluggy') return;
    const pending = localStorage.getItem(pendingKey);
    if (!pending) return;
    const [id, expires] = pending.split('|');
    localStorage.removeItem(pendingKey);
    if (id && Number(expires) > Date.now()) save(id);
});

function save(id: string) {
    form.item_id = id;
    form.post('/connections', {
        preserveScroll: true,
        onSuccess: () => {
            manual.value = '';
            notify('Status da conexão salvo.');
        },
        onError: () => notify(form.errors.item_id ?? 'Falha ao consultar o item.', 'error'),
    });
}

function syncConnections(id?: string) {
    syncingTarget.value = id ?? 'all';
    syncForm
        .transform(() => (id ? { item_id: id } : {}))
        .post('/connections/syncs', {
            preserveScroll: true,
            onSuccess: () => notify('Sincronização Pluggy concluída.'),
            onError: () =>
                notify(
                    (syncForm.errors as Record<string, string>).sync ??
                        syncForm.errors.item_id ??
                        'Não foi possível iniciar a sincronização.',
                    'error',
                ),
            onFinish: () => {
                syncingTarget.value = '';
            },
        });
}

async function connect(id?: string) {
    busy.value = id ?? 'new';
    try {
        const cookie = document.cookie.split('; ').find((c) => c.startsWith('XSRF-TOKEN='));
        const response = await fetch('/connections/token', {
            method: 'POST',
            headers: {
                Accept: 'application/json',
                'Content-Type': 'application/json',
                'X-XSRF-TOKEN': decodeURIComponent(cookie?.slice(11) ?? ''),
            },
            body: JSON.stringify({ item_id: id }),
            signal: controller.signal,
        });
        if (!response.ok) throw new Error();
        const { token, connectorIds } = await response.json();
        const { PluggyConnect } = await import('pluggy-connect-sdk');
        if (controller.signal.aborted) return;
        let pendingId = '';
        widget = new PluggyConnect({
            connectToken: token.accessToken,
            updateItem: id,
            connectorIds,
            language: 'pt',
            includeSandbox: false,
            onEvent: (payload) => {
                if (payload.event !== 'ITEM_RESPONSE' || pendingId === payload.item.id) return;
                pendingId = payload.item.id;
                localStorage.setItem(pendingKey, [pendingId, Date.now() + 30 * 60_000].join('|'));
            },
            onSuccess: ({ item }) => {
                localStorage.removeItem(pendingKey);
                save(item.id);
            },
            onClose: () => {
                busy.value = '';
            },
            onError: () => {
                busy.value = '';
                notify('Não foi possível concluir a conexão.', 'error');
            },
        });
        await widget.init();
    } catch {
        busy.value = '';
        if (!controller.signal.aborted) notify('Não foi possível abrir o Pluggy Connect. Tente novamente.', 'error');
    }
}
onBeforeUnmount(() => {
    controller.abort();
    void widget?.destroy();
});
</script>
<template>
    <AppLayout title="Conexões">
        <section class="mx-auto max-w-3xl space-y-6 py-8">
            <div class="rounded-3xl bg-hero p-6 text-hero-text sm:p-8">
                <p class="text-sm text-hero-muted">Open Finance · Somente leitura</p>
                <h1 class="mt-2 text-3xl font-semibold">Conexões</h1>
                <p class="mt-3 max-w-lg text-hero-muted">
                    Escolha o banco no Pluggy Connect e autorize o compartilhamento no app do banco. O Patrimônio não
                    recebe sua senha.
                </p>
                <div v-if="configured" class="mt-6 flex flex-wrap items-center gap-3">
                    <button
                        type="button"
                        class="primary-action"
                        :disabled="!!busy || form.processing || syncForm.processing"
                        @click="connect()"
                    >
                        <LoadingSpinner v-if="busy === 'new'" />Conectar banco
                    </button>
                    <button
                        v-if="connections.length"
                        type="button"
                        class="btn h-[49px] bg-hero-control text-hero-text"
                        :disabled="!!busy || form.processing || syncForm.processing"
                        :aria-busy="(syncForm.processing && syncingTarget === 'all') || undefined"
                        @click="syncConnections()"
                    >
                        <LoadingSpinner v-if="syncForm.processing && syncingTarget === 'all'" />
                        <span aria-live="polite">{{
                            syncForm.processing && syncingTarget === 'all' ? 'Atualizando…' : 'Atualizar'
                        }}</span>
                    </button>
                    <Link href="/statements" class="btn h-[49px] bg-hero-control text-hero-text">Ver extratos</Link>
                </div>
                <p v-else class="mt-5 font-semibold">
                    Configure as credenciais da Pluggy no servidor para conectar um banco.
                </p>
            </div>
            <div
                v-if="last_sync_job"
                class="flex flex-wrap items-center justify-between gap-2 rounded-2xl border border-divider px-5 py-3.5 text-sm"
            >
                <div>
                    <span class="font-medium">Última coleta Pluggy:</span>
                    <span class="ml-1.5 text-secondary">
                        {{ date.format(new Date(last_sync_job.finished_at ?? last_sync_job.started_at)) }}
                    </span>
                    <template
                        v-if="last_sync_job.status === 'succeeded' && last_sync_job.stats?.items_synced !== undefined"
                    >
                        <span class="ml-2 text-positive">
                            {{ last_sync_job.stats.inserted ?? 0 }} novo(s) ·
                            {{ last_sync_job.stats.matched_existing ?? 0 }} conciliado(s) com arquivos
                        </span>
                    </template>
                    <span v-else-if="last_sync_job.error" class="ml-2 text-negative">{{ last_sync_job.error }}</span>
                </div>
            </div>
            <p v-if="form.errors.item_id" role="alert" class="text-negative">{{ form.errors.item_id }}</p>
            <p v-if="(syncForm.errors as Record<string, string>).sync" role="alert" class="text-negative">
                {{ (syncForm.errors as Record<string, string>).sync }}
            </p>
            <article v-for="item in connections" :key="item.item_id" class="rounded-2xl border border-divider p-5">
                <div class="flex items-center gap-3">
                    <Initials :name="item.institution" />
                    <div>
                        <h2 class="font-semibold">{{ item.institution }}</h2>
                        <p :class="item.status === 'UPDATED' ? 'text-positive' : 'text-secondary'">
                            {{ labels[item.status] ?? item.status }}
                        </p>
                    </div>
                </div>
                <p class="my-4 text-sm text-secondary">
                    {{
                        item.last_sync
                            ? 'Última sincronização em ' + date.format(new Date(item.last_sync))
                            : 'Aguardando a primeira sincronização'
                    }}
                </p>
                <div v-if="configured" class="flex flex-wrap gap-2">
                    <button
                        type="button"
                        class="btn btn-action"
                        :disabled="!!busy || form.processing || syncForm.processing"
                        :aria-busy="(syncForm.processing && syncingTarget === item.item_id) || undefined"
                        @click="syncConnections(item.item_id)"
                    >
                        <LoadingSpinner v-if="syncForm.processing && syncingTarget === item.item_id" />
                        {{ syncForm.processing && syncingTarget === item.item_id ? 'Atualizando…' : 'Atualizar' }}
                    </button>
                    <button
                        type="button"
                        class="btn bg-control"
                        :disabled="!!busy || form.processing || syncForm.processing"
                        @click="connect(item.item_id)"
                    >
                        <LoadingSpinner v-if="busy === item.item_id" />Reautorizar no banco
                    </button>
                    <button
                        type="button"
                        class="btn bg-control"
                        :disabled="!!busy || form.processing || syncForm.processing"
                        @click="save(item.item_id)"
                    >
                        <LoadingSpinner v-if="form.processing && form.item_id === item.item_id" />Consultar status
                    </button>
                </div>
            </article>
            <details v-if="configured" class="rounded-2xl border border-divider p-5">
                <summary class="cursor-pointer font-semibold">Já tenho um item na Pluggy</summary>
                <p class="my-4 text-sm text-secondary">
                    Cole o itemId da mesma aplicação. No Meu Pluggy a sincronização é automática. Use “Consultar status”
                    para conferir a última atualização.
                </p>
                <form class="flex flex-col gap-3 sm:flex-row" @submit.prevent="save(manual)">
                    <input
                        v-model.trim="manual"
                        aria-label="itemId"
                        class="field min-w-0 flex-1"
                        placeholder="itemId"
                        required
                        maxlength="36"
                        autocomplete="off"
                    />
                    <button class="btn btn-action" :disabled="!!busy || form.processing">
                        <LoadingSpinner v-if="form.processing && form.item_id === manual" />Vincular item
                    </button>
                </form>
            </details>
        </section>
    </AppLayout>
</template>
