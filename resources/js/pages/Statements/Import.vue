<script setup lang="ts">
import { Link, useForm } from '@inertiajs/vue3';
import { ref } from 'vue';

import LoadingSpinner from '@/components/LoadingSpinner.vue';
import AppLayout from '@/layouts/AppLayout.vue';
import { formatDate } from '@/lib/format';
import { accountKinds, importStatuses } from '@/lib/labels';

interface AccountOption {
    id: number;
    name: string;
    kind: string;
}

interface BatchItem {
    id: number;
    file_name: string;
    status: string;
    created_at: string;
    summary: {
        upload_group_id?: string;
        format_label?: string;
        counts?: Record<string, number>;
        internal_transfers?: number;
        balance_check?: { difference: string } | null;
    };
}

const props = defineProps<{
    batches: BatchItem[];
    accounts: AccountOption[];
    owner_name: string | null;
}>();

const fileInput = ref<HTMLInputElement | null>(null);
const selectedFiles = ref<File[]>([]);

const form = useForm({
    files: [] as File[],
    account_id: '' as string | number,
    owner_name: props.owner_name ?? '',
});

function onFilesChange(event: Event) {
    const input = event.target as HTMLInputElement;
    if (!input.files) return;
    selectedFiles.value = Array.from(input.files);
    form.files = selectedFiles.value;
}

function removeFile(index: number) {
    selectedFiles.value.splice(index, 1);
    form.files = [...selectedFiles.value];
}

function submit() {
    form.transform((data) => ({
        files: selectedFiles.value,
        account_id: data.account_id === '' ? null : Number(data.account_id),
        owner_name: data.owner_name.trim() || null,
    })).post('/statements/imports', {
        forceFormData: true,
    });
}

function formatSize(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}
</script>

<template>
    <AppLayout title="Importar extratos e faturas">
        <p class="mb-6 text-sm text-secondary">
            Detecção automática para OFX (Nubank, Inter e outros bancos), CSV (cartão Inter e conta Mercado Pago) e PDF
            (fatura Mercado Pago). Nada é gravado antes de você conferir a prévia. ·
            <Link href="/statements" class="underline underline-offset-4">Ver extratos</Link>
        </p>

        <form
            class="mb-12 flex max-w-2xl flex-col gap-5 rounded-[20px] border border-divider p-6"
            @submit.prevent="submit"
        >
            <div>
                <label class="field-label" for="statement-files">Arquivos de extrato ou fatura (upload múltiplo)</label>
                <input
                    id="statement-files"
                    ref="fileInput"
                    type="file"
                    multiple
                    accept=".ofx,.csv,.pdf"
                    class="field mt-1.5"
                    @change="onFilesChange"
                />
                <p class="mt-1.5 text-xs text-secondary">
                    Você pode selecionar vários arquivos de uma vez (OFX, CSV ou PDF). Períodos sobrepostos e
                    reimportações são deduplicados automaticamente.
                </p>
            </div>

            <ul v-if="selectedFiles.length" class="divide-y divide-divider rounded-2xl border border-divider px-4">
                <li
                    v-for="(file, idx) in selectedFiles"
                    :key="`${file.name}-${idx}`"
                    class="flex items-center justify-between gap-3 py-2.5 text-sm"
                >
                    <span class="min-w-0 flex-1 truncate font-medium">{{ file.name }}</span>
                    <span class="shrink-0 text-xs text-secondary">{{ formatSize(file.size) }}</span>
                    <button
                        type="button"
                        class="text-xs text-negative underline underline-offset-4"
                        @click="removeFile(idx)"
                    >
                        Remover
                    </button>
                </li>
            </ul>

            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
                <label class="field-label">
                    Conta de destino
                    <select v-model="form.account_id" class="field">
                        <option value="">Detectar / criar automaticamente</option>
                        <option v-for="acc in accounts" :key="acc.id" :value="acc.id">
                            {{ acc.name }} ({{ accountKinds[acc.kind] ?? acc.kind }})
                        </option>
                    </select>
                </label>

                <label class="field-label">
                    Nome do titular (opcional, para Pix próprio)
                    <input
                        v-model="form.owner_name"
                        type="text"
                        maxlength="160"
                        placeholder="Ex.: Maria da Silva"
                        class="field"
                    />
                </label>
            </div>

            <p v-for="(message, field) in form.errors" :key="field" role="alert" class="text-sm text-negative">
                {{ message }}
            </p>

            <button
                type="submit"
                :disabled="form.processing || !selectedFiles.length"
                :aria-busy="form.processing || undefined"
                class="btn btn-action min-h-11 self-start"
            >
                <LoadingSpinner v-if="form.processing" />
                <span aria-live="polite">
                    {{
                        !form.processing
                            ? selectedFiles.length > 1
                                ? `Gerar prévia (${selectedFiles.length} arquivos)`
                                : 'Gerar prévia'
                            : (form.progress?.percentage ?? 0) < 100
                              ? `Enviando arquivos… ${form.progress?.percentage ?? 0}%`
                              : 'Analisando extratos…'
                    }}
                </span>
            </button>
        </form>

        <section>
            <h2 class="section-title">Importações recentes</h2>
            <p v-if="!batches.length" class="text-sm text-secondary">Nenhum extrato importado ainda.</p>
            <div v-else class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <Link
                    v-for="batch in batches"
                    :key="batch.id"
                    :href="`/statements/imports/${batch.id}`"
                    class="flex flex-col gap-1.5 rounded-[18px] border border-divider p-4 transition-colors hover:bg-row-hover"
                >
                    <div class="flex items-start justify-between gap-2">
                        <span class="truncate text-sm font-semibold">{{ batch.file_name }}</span>
                        <span
                            class="shrink-0 rounded-full bg-control px-2.5 py-0.5 text-[11px] font-medium"
                            :class="batch.status === 'confirmed' ? 'text-positive' : 'text-secondary'"
                        >
                            {{ importStatuses[batch.status] ?? batch.status }}
                        </span>
                    </div>
                    <p class="text-xs text-secondary">
                        {{ batch.summary.format_label ?? 'Extrato' }} · {{ formatDate(batch.created_at.slice(0, 10)) }}
                    </p>
                    <div v-if="batch.summary.counts" class="mt-1 flex flex-wrap gap-x-3 gap-y-1 text-xs text-secondary">
                        <span>Novos: <strong>{{ batch.summary.counts.new ?? 0 }}</strong></span>
                        <span>Duplicados: <strong>{{ batch.summary.counts.duplicate ?? 0 }}</strong></span>
                        <span v-if="batch.summary.internal_transfers">
                            Transf.: <strong>{{ batch.summary.internal_transfers }}</strong>
                        </span>
                    </div>
                </Link>
            </div>
        </section>
    </AppLayout>
</template>
