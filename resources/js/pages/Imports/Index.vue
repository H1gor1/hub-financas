<script setup lang="ts">
import { Form, Link } from '@inertiajs/vue3';
import { ref } from 'vue';

import AppLayout from '@/layouts/AppLayout.vue';
import { formatDate } from '@/lib/format';
import { importKinds, importStatuses } from '@/lib/labels';

interface Batch {
    id: number;
    kind: string;
    file_name: string;
    status: string;
    created_at: string;
}

defineProps<{ batches: Batch[]; accounts: Array<{ id: number; name: string }>; pending: number }>();

const kind = ref('b3_movement');
const input = 'rounded border border-line bg-surface px-2 py-1 text-sm';
</script>

<template>
    <AppLayout title="Importar planilhas da B3">
        <p v-if="pending > 0" class="mb-6 text-sm">
            {{ pending }} linha(s) esperando revisão.
            <Link href="/imports/review" class="text-accent underline">Revisar agora</Link>
        </p>

        <Form
            action="/imports"
            method="post"
            class="mb-10 flex max-w-xl flex-col gap-3"
            #default="{ errors, processing }"
        >
            <label class="flex flex-col gap-1 text-sm">
                Tipo de planilha
                <select v-model="kind" name="kind" :class="input">
                    <option v-for="(label, value) in importKinds" :key="value" :value="value">{{ label }}</option>
                </select>
            </label>
            <label v-if="kind === 'b3_movement'" class="flex flex-col gap-1 text-sm">
                Conta onde as movimentações aconteceram
                <select name="account_id" :class="input">
                    <option v-for="a in accounts" :key="a.id" :value="a.id">{{ a.name }}</option>
                </select>
            </label>
            <label class="flex flex-col gap-1 text-sm">
                Arquivo .xlsx exportado da Área do Investidor
                <input type="file" name="file" accept=".xlsx,.xls" :class="input" />
            </label>
            <p class="text-xs text-muted">Nada é gravado agora: primeiro você vê a prévia e confirma.</p>
            <button
                type="submit"
                :disabled="processing"
                class="self-start rounded border border-accent px-3 py-1 text-sm text-accent"
            >
                Ver prévia
            </button>
            <p v-for="(message, field) in errors" :key="field" class="text-xs text-negative">{{ message }}</p>
        </Form>

        <h2 class="mb-3 text-sm font-semibold text-muted">Importações recentes</h2>
        <p v-if="batches.length === 0" class="text-sm text-muted">Nenhuma importação ainda.</p>
        <ul class="divide-y divide-line text-sm">
            <li v-for="batch in batches" :key="batch.id" class="flex flex-wrap items-center gap-x-4 py-2">
                <Link :href="`/imports/${batch.id}`" class="font-medium text-accent">{{ batch.file_name }}</Link>
                <span class="text-muted">{{ importKinds[batch.kind] ?? batch.kind }}</span>
                <span class="text-muted">{{ importStatuses[batch.status] ?? batch.status }}</span>
                <span class="text-muted">{{ formatDate(batch.created_at.slice(0, 10)) }}</span>
            </li>
        </ul>
    </AppLayout>
</template>
