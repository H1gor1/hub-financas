<script setup lang="ts">
import { router, useForm } from '@inertiajs/vue3';
import { computed, ref } from 'vue';
import AppLayout from '@/layouts/AppLayout.vue';
import LoadingSpinner from '@/components/LoadingSpinner.vue';
import PanelDialog from '@/components/PanelDialog.vue';
import SaveButton from '@/components/SaveButton.vue';
import CopyField from '@/components/mcp/CopyField.vue';
import { formatDate } from '@/lib/format';
import {
    claudeCommand,
    clientJson,
    statusLabels,
    tokenStatus,
    tools,
    validityOptions,
    type McpToken,
    type TokenStatus,
} from '@/lib/mcp';
import { showSaved } from '@/lib/motion';
import { notify } from '@/lib/toast';

defineProps<{ tokens: McpToken[]; url: string }>();

/** O token em claro só chega na resposta que o cria; some ao recarregar ou sair da página. */
const created = ref<{ name: string; token: string }>();
const filled = computed(() => created.value?.token);

const creating = ref(false);
const form = useForm({ name: '', expires_in_days: null as number | null });
function createToken() {
    form.post('/integrations/mcp', {
        preserveScroll: true,
        onSuccess: async (page) => {
            const token = page.flash.token;
            if (typeof token === 'string') created.value = { name: form.name.trim(), token };
            await showSaved();
            notify('Token criado. Copie agora: ele não aparece de novo.');
            form.reset();
            creating.value = false;
        },
    });
}

const revoking = ref<number>();
function revoke(token: McpToken) {
    if (!window.confirm(`Revogar "${token.name}"? Os clientes que usam este token perdem o acesso em até 30 s.`)) {
        return;
    }
    revoking.value = token.id;
    router.delete(`/integrations/mcp/${token.id}`, {
        preserveScroll: true,
        onSuccess: () => notify('Token revogado'),
        onError: () => notify('Não foi possível revogar agora.', 'error'),
        onFinish: () => (revoking.value = undefined),
    });
}

const tones: Record<TokenStatus, string> = {
    active: 'bg-positive/12 text-positive',
    expired: 'bg-control text-secondary',
    revoked: 'bg-negative/12 text-negative',
};
</script>
<template>
    <AppLayout title="MCP">
        <section class="mx-auto max-w-3xl space-y-8 py-8">
            <div class="rounded-3xl bg-hero p-6 text-hero-text sm:p-8">
                <p class="text-sm text-hero-muted">Integrações · somente leitura</p>
                <h1 class="mt-2 text-3xl font-semibold">Conexão MCP</h1>
                <p class="mt-3 max-w-lg text-hero-muted">
                    Deixe o Claude e outros assistentes consultarem sua carteira. Cada cliente recebe o próprio token,
                    que você revoga aqui quando quiser.
                </p>
                <button
                    type="button"
                    class="primary-action mt-6"
                    aria-haspopup="dialog"
                    @click="
                        form.clearErrors();
                        creating = true;
                    "
                >
                    Criar token
                </button>
            </div>

            <section
                v-if="created"
                class="space-y-4 rounded-3xl border border-positive/40 p-5 sm:p-6"
                aria-labelledby="created-title"
            >
                <div>
                    <h2 id="created-title" class="text-lg font-semibold">Token de "{{ created.name }}"</h2>
                    <p class="mt-1 text-sm text-secondary">
                        Copie agora e guarde no cliente. Por segurança ele não é salvo e não aparece de novo.
                    </p>
                </div>
                <CopyField label="Token" :value="created.token" toast="Token copiado" />
                <CopyField label="Comando do Claude Code" :value="claudeCommand(url, created.token)" />
                <button type="button" class="btn btn-control min-h-11" @click="created = undefined">
                    Já copiei, esconder
                </button>
            </section>

            <section class="space-y-3" aria-labelledby="tokens-title">
                <h2 id="tokens-title" class="section-title">Tokens</h2>
                <article
                    v-for="token in tokens"
                    :key="token.id"
                    :data-record="token.id"
                    class="flex flex-wrap items-center gap-3 rounded-2xl border border-divider p-4"
                >
                    <div class="min-w-0 flex-1">
                        <div class="flex flex-wrap items-center gap-2">
                            <strong class="leading-snug">{{ token.name }}</strong>
                            <span
                                class="rounded-full px-2.5 py-0.5 text-xs font-medium"
                                :class="tones[tokenStatus(token)]"
                                >{{ statusLabels[tokenStatus(token)] }}</span
                            >
                        </div>
                        <small class="block font-mono text-secondary">{{ token.prefix }}…</small>
                        <small class="block text-secondary">
                            Criado em {{ formatDate(token.created_at) }} ·
                            <template v-if="token.revoked_at">revogado em {{ formatDate(token.revoked_at) }}</template>
                            <template v-else-if="token.expires_at"
                                >{{ tokenStatus(token) === 'expired' ? 'expirou' : 'expira' }} em
                                {{ formatDate(token.expires_at) }}</template
                            >
                            <template v-else>sem validade</template>
                        </small>
                    </div>
                    <button
                        v-if="tokenStatus(token) === 'active'"
                        type="button"
                        class="btn min-h-11 bg-control text-negative"
                        :disabled="revoking === token.id"
                        :aria-busy="revoking === token.id || undefined"
                        :aria-label="`Revogar ${token.name}`"
                        @click="revoke(token)"
                    >
                        <LoadingSpinner v-if="revoking === token.id" />Revogar
                    </button>
                </article>
                <div v-if="!tokens.length" class="empty">
                    Nenhum token ainda. Crie um para cada cliente (ex.: "Claude Code no notebook").
                </div>
            </section>

            <section class="space-y-5" aria-labelledby="connect-title">
                <h2 id="connect-title" class="section-title">Como conectar</h2>
                <CopyField label="Endereço do servidor" :value="url" />

                <div class="space-y-2">
                    <CopyField label="Claude Code" :value="claudeCommand(url, filled)" />
                    <p class="text-sm text-secondary">
                        Rode no terminal.
                        <template v-if="!filled">Troque SEU_TOKEN pelo token criado acima.</template>
                        Sem <code>--scope user</code>, o servidor vale só para a pasta atual.
                    </p>
                </div>

                <div class="space-y-2">
                    <CopyField label="JSON (url + headers)" :value="clientJson(url, filled)" multiline />
                    <p class="text-sm text-secondary">
                        Para o <code>.mcp.json</code> de um projeto no Claude Code e para clientes que aceitam servidor
                        remoto com <code>url</code> e <code>headers</code> (como o Cursor, em <code>mcp.json</code>).
                    </p>
                </div>

                <div class="rounded-2xl border border-divider p-4 text-sm">
                    <strong class="block">Claude Desktop e claude.ai</strong>
                    <p class="mt-1 text-secondary">
                        Em Configurações › Conectores › Adicionar conector personalizado, cole o endereço acima. Em
                        método de acesso, escolha chave de API enviada como "Authorization: Bearer" e cole o token. O
                        acesso parte dos servidores da Anthropic, não do seu computador.
                    </p>
                </div>
            </section>

            <section class="space-y-3" aria-labelledby="tools-title">
                <h2 id="tools-title" class="section-title">Ferramentas disponíveis</h2>
                <ul class="divide-y divide-divider rounded-2xl border border-divider">
                    <li v-for="tool in tools" :key="tool.name" class="p-4">
                        <code class="text-sm font-semibold">{{ tool.name }}</code>
                        <p class="mt-0.5 text-sm text-secondary">{{ tool.description }}</p>
                    </li>
                </ul>
            </section>

            <aside class="rounded-2xl bg-negative/10 p-4 text-sm" aria-label="Aviso de segurança">
                <strong class="block text-negative">Trate o token como uma senha</strong>
                <p class="mt-1">
                    Quem tiver o token lê a carteira inteira: posições, saldos, lançamentos e notícias. Não há ordens
                    nem alterações. Use um token por cliente, só em máquinas suas, e revogue na hora se ele vazar.
                </p>
            </aside>
        </section>

        <PanelDialog v-if="creating" title="Novo token do MCP" @close="creating = false">
            <form class="dialog-form grid gap-4" @submit.prevent="createToken">
                <label class="grid gap-1.5 text-sm">
                    Nome do cliente
                    <input
                        v-model="form.name"
                        class="field min-h-11"
                        required
                        maxlength="80"
                        autocomplete="off"
                        placeholder="Ex.: Claude Code no notebook"
                        :aria-invalid="!!form.errors.name"
                    />
                    <span v-if="form.errors.name" class="text-negative">{{ form.errors.name }}</span>
                </label>
                <fieldset class="grid gap-1.5 text-sm">
                    <legend class="mb-1.5">Validade</legend>
                    <div class="grid grid-cols-2 gap-2">
                        <label
                            v-for="option in validityOptions"
                            :key="option.label"
                            class="btn min-h-11 cursor-pointer has-focus-visible:outline-2"
                            :class="form.expires_in_days === option.days ? 'btn-action' : 'bg-control'"
                        >
                            <input
                                v-model="form.expires_in_days"
                                type="radio"
                                name="expires_in_days"
                                class="sr-only"
                                :value="option.days"
                            />
                            {{ option.label }}
                        </label>
                    </div>
                    <span v-if="form.errors.expires_in_days" class="text-negative">{{
                        form.errors.expires_in_days
                    }}</span>
                </fieldset>
                <SaveButton :form="form" label="Criar token" pending="Criando…" />
            </form>
        </PanelDialog>
    </AppLayout>
</template>
