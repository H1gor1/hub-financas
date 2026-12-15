<script setup lang="ts">
import { Form, Link } from '@inertiajs/vue3';
import { ref } from 'vue';

import LoadingSpinner from '@/components/LoadingSpinner.vue';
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
const input = 'field';
</script>

<template>
    <AppLayout title="Importar planilhas da B3">
        <p v-if="pending > 0" class="mb-6 text-sm">
            {{ pending }} linha(s) esperando revisão.
            <Link href="/imports/review" class="underline underline-offset-4">Revisar agora</Link>
        </p>

        <Form
            action="/imports"
            method="post"
            class="mb-10 flex max-w-xl flex-col gap-[18px]"
            #default="{ errors, processing, progress }"
        >
            <label class="field-label">
                Tipo de planilha
                <select v-model="kind" name="kind" :class="input">
                    <option v-for="(label, value) in importKinds" :key="value" :value="value">{{ label }}</option>
                </select>
            </label>
            <label v-if="kind === 'b3_movement'" class="field-label">
                Conta onde as movimentações aconteceram
                <select name="account_id" :class="input">
                    <option v-for="a in accounts" :key="a.id" :value="a.id">{{ a.name }}</option>
                </select>
            </label>
            <label class="field-label">
                Arquivo .xlsx exportado da Área do Investidor
                <input type="file" name="file" accept=".xlsx,.xls" :class="input" />
            </label>
            <p class="text-xs text-secondary">Nada é gravado agora: primeiro você vê a prévia e confirma.</p>
            <button
                type="submit"
                :disabled="processing"
                :aria-busy="processing || undefined"
                class="btn btn-action min-h-11 self-start"
            >
                <LoadingSpinner v-if="processing" />
                <span aria-live="polite">{{
                    !processing
                        ? 'Ver prévia'
                        : (progress?.percentage ?? 0) < 100
                          ? `Enviando planilha… ${progress?.percentage ?? 0}%`
                          : 'Conferindo planilha…'
                }}</span>
            </button>
            <p v-for="(message, field) in errors" :key="field" role="alert" class="text-xs text-negative">
                {{ message }}
            </p>
        </Form>

        <h2 class="section-title">Importações recentes</h2>
        <p v-if="batches.length === 0" class="text-sm text-secondary">Nenhuma importação ainda.</p>
        <ul class="text-sm">
            <li
                v-for="batch in batches"
                :key="batch.id"
                class="row flex min-h-[79px] flex-wrap items-center gap-x-4 py-3"
            >
                <Link :href="`/imports/${batch.id}`" class="font-[600] underline-offset-4 hover:underline">{{
                    batch.file_name
                }}</Link>
                <span class="text-secondary">{{ importKinds[batch.kind] ?? batch.kind }}</span>
                <span class="text-secondary">{{ importStatuses[batch.status] ?? batch.status }}</span>
                <span class="text-secondary">{{ formatDate(batch.created_at.slice(0, 10)) }}</span>
            </li>
        </ul>
    </AppLayout>
</template>
