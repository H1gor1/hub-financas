<script setup lang="ts">
import { router, useForm } from '@inertiajs/vue3';
import { computed, ref } from 'vue';

import LoadingSpinner from '@/components/LoadingSpinner.vue';
import { diffFields, type Institution } from '@/lib/catalog';
import { institutionKinds } from '@/lib/labels';
import { formatAlphaCodeMask } from '@/lib/masks';
import { notify } from '@/lib/toast';

const props = defineProps<{
    institution?: Institution | null;
    accountCount?: number;
}>();

const emit = defineEmits<{ saved: []; cancel: [] }>();

const form = useForm({
    name: props.institution?.name ?? '',
    kind: props.institution?.kind ?? 'bank',
    country: props.institution?.country ?? 'BR',
    notes: props.institution?.notes ?? '',
});

const confirmingDelete = ref(false);
const deleting = ref(false);

const knownFields = new Set(['name', 'kind', 'country', 'notes']);
const otherErrors = computed(() =>
    Object.entries(form.errors)
        .filter(([field]) => !knownFields.has(field))
        .map(([, message]) => message),
);

function normalized() {
    return {
        name: form.name.trim(),
        kind: form.kind,
        country: form.country.trim().toUpperCase(),
        notes: form.notes.trim() || null,
    };
}

function onCountryInput(event: Event) {
    const el = event.target as HTMLInputElement;
    const masked = formatAlphaCodeMask(el.value, 2);
    form.country = masked;
    if (el.value !== masked) el.value = masked;
}

function submit() {
    const payload = normalized();

    if (props.institution) {
        const original = {
            name: props.institution.name,
            kind: props.institution.kind,
            country: props.institution.country,
            notes: props.institution.notes ?? null,
        };
        const changes = diffFields(original, payload);
        if (!Object.keys(changes).length) {
            emit('saved');
            return;
        }
        form.transform(() => changes).patch(`/institutions/${props.institution.id}`, {
            preserveScroll: true,
            onSuccess: () => {
                notify('Instituição atualizada');
                emit('saved');
            },
        });
    } else {
        form.transform(() => payload).post('/institutions', {
            preserveScroll: true,
            onSuccess: () => {
                notify('Instituição criada');
                emit('saved');
            },
        });
    }
}

function remove() {
    if (!props.institution) return;
    deleting.value = true;
    router.delete(`/institutions/${props.institution.id}`, {
        preserveScroll: true,
        onSuccess: () => {
            notify('Instituição excluída', 'info');
            emit('saved');
        },
        onFinish: () => {
            deleting.value = false;
        },
    });
}
</script>

<template>
    <form class="dialog-form" @submit.prevent="submit">
        <label>
            Nome
            <input
                v-model="form.name"
                class="field"
                required
                maxlength="120"
                placeholder="Ex.: Banco Inter, XP, Nubank"
                :aria-invalid="!!form.errors.name"
            />
            <span v-if="form.errors.name" role="alert" class="text-sm text-negative">{{ form.errors.name }}</span>
        </label>

        <div class="grid grid-cols-1 gap-[18px] min-[420px]:grid-cols-[1fr_110px]">
            <label>
                Tipo
                <select v-model="form.kind" class="field" :aria-invalid="!!form.errors.kind">
                    <option v-for="(label, value) in institutionKinds" :key="value" :value="value">{{ label }}</option>
                </select>
                <span v-if="form.errors.kind" role="alert" class="text-sm text-negative">{{ form.errors.kind }}</span>
            </label>

            <label>
                País
                <input
                    :value="form.country"
                    class="field uppercase"
                    required
                    minlength="2"
                    maxlength="2"
                    placeholder="BR"
                    autocomplete="off"
                    :aria-invalid="!!form.errors.country"
                    @input="onCountryInput"
                />
                <span v-if="form.errors.country" role="alert" class="text-sm text-negative">{{
                    form.errors.country
                }}</span>
            </label>
        </div>

        <label>
            Observações (opcional)
            <textarea
                v-model="form.notes"
                class="field"
                rows="2"
                maxlength="2000"
                placeholder="Anotações sobre esta instituição"
                :aria-invalid="!!form.errors.notes"
            />
            <span v-if="form.errors.notes" role="alert" class="text-sm text-negative">{{ form.errors.notes }}</span>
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
                {{
                    form.processing
                        ? institution
                            ? 'Salvando…'
                            : 'Criando…'
                        : institution
                          ? 'Salvar alterações'
                          : 'Criar instituição'
                }}
            </button>
            <button type="button" class="btn btn-control w-full" @click="emit('cancel')">Cancelar</button>
        </div>
    </form>

    <div v-if="institution" class="mt-6 border-t border-divider pt-5">
        <template v-if="confirmingDelete">
            <p class="mb-3 text-sm text-ink">
                Excluir <strong>{{ institution.name }}</strong>?
                <span v-if="accountCount" class="mt-1 block text-secondary">
                    {{
                        accountCount === 1
                            ? 'Esta instituição tem 1 conta ativa, que continuará cadastrada sem instituição vinculada.'
                            : `Esta instituição tem ${accountCount} contas ativas, que continuarão cadastradas sem instituição vinculada.`
                    }}
                </span>
            </p>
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
            Excluir instituição
        </button>
    </div>
</template>
