<script setup lang="ts">
import SaveButton from '@/components/SaveButton.vue';
import { showSaved } from '@/lib/motion';
import { router, useForm } from '@inertiajs/vue3';
import { computed, ref } from 'vue';

import LoadingSpinner from '@/components/LoadingSpinner.vue';
import ToggleSwitch from '@/components/ToggleSwitch.vue';
import { defaultAccountKind, diffFields, type Account, type Institution } from '@/lib/catalog';
import { accountKinds } from '@/lib/labels';
import { formatAlphaCodeMask } from '@/lib/masks';
import { notify } from '@/lib/toast';

const props = defineProps<{
    account?: Account | null;
    institutions: Institution[];
    defaultInstitutionId?: number | null;
}>();

const emit = defineEmits<{ saved: []; cancel: [] }>();

const initialInstitutionId =
    props.account?.institution_id ?? props.defaultInstitutionId ?? props.institutions[0]?.id ?? 0;

const form = useForm({
    institution_id: initialInstitutionId,
    name: props.account?.name ?? '',
    kind:
        props.account?.kind ?? defaultAccountKind(props.institutions.find((i) => i.id === initialInstitutionId)?.kind),
    currency: props.account?.currency ?? 'BRL',
    notes: props.account?.notes ?? '',
    excluded_from_net_worth: false,
});

const countsInNetWorth = computed({
    get: () => !form.excluded_from_net_worth,
    set: (counts: boolean) => {
        form.excluded_from_net_worth = !counts;
    },
});

const confirmingDelete = ref(false);
const deleting = ref(false);

const knownFields = new Set(['institution_id', 'name', 'kind', 'currency', 'notes', 'excluded_from_net_worth']);
const otherErrors = computed(() =>
    Object.entries(form.errors)
        .filter(([field]) => !knownFields.has(field))
        .map(([, message]) => message),
);

function onCurrencyInput(event: Event) {
    const el = event.target as HTMLInputElement;
    const masked = formatAlphaCodeMask(el.value, 3);
    form.currency = masked;
    if (el.value !== masked) el.value = masked;
}

function submit() {
    const payload = {
        name: form.name.trim(),
        kind: form.kind,
        currency: form.currency.trim().toUpperCase(),
        notes: form.notes.trim() || null,
    };

    if (props.account) {
        const original = {
            name: props.account.name,
            kind: props.account.kind,
            currency: props.account.currency,
            notes: props.account.notes ?? null,
        };
        const changes = diffFields(original, payload);
        if (!Object.keys(changes).length) {
            emit('saved');
            return;
        }
        form.transform(() => changes).patch(`/accounts/${props.account.id}`, {
            preserveScroll: true,
            onSuccess: async () => {
                await showSaved();
                notify('Conta atualizada');
                emit('saved');
            },
        });
    } else {
        form.transform(() => ({
            institution_id: Number(form.institution_id),
            ...payload,
            excluded_from_net_worth: form.excluded_from_net_worth,
        })).post('/accounts', {
            preserveScroll: true,
            onSuccess: async () => {
                await showSaved();
                notify('Conta criada');
                emit('saved');
            },
        });
    }
}

function remove() {
    if (!props.account) return;
    deleting.value = true;
    router.delete(`/accounts/${props.account.id}`, {
        preserveScroll: true,
        onSuccess: () => {
            notify('Conta excluída', 'info');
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
        <label v-if="!account">
            Instituição
            <select v-model="form.institution_id" class="field" required :aria-invalid="!!form.errors.institution_id">
                <option v-for="inst in institutions" :key="inst.id" :value="inst.id">{{ inst.name }}</option>
            </select>
            <span v-if="form.errors.institution_id" role="alert" class="text-sm text-negative">{{
                form.errors.institution_id
            }}</span>
        </label>

        <label>
            Nome da conta
            <input
                v-model="form.name"
                class="field"
                required
                maxlength="120"
                placeholder="Ex.: Conta corrente, Caixinha, Corretora"
                :aria-invalid="!!form.errors.name"
            />
            <span v-if="form.errors.name" role="alert" class="text-sm text-negative">{{ form.errors.name }}</span>
        </label>

        <div class="grid grid-cols-1 gap-[18px] min-[420px]:grid-cols-[1fr_110px]">
            <label>
                Tipo
                <select v-model="form.kind" class="field" :aria-invalid="!!form.errors.kind">
                    <option v-for="(label, value) in accountKinds" :key="value" :value="value">{{ label }}</option>
                </select>
                <span v-if="form.errors.kind" role="alert" class="text-sm text-negative">{{ form.errors.kind }}</span>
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
            Observações (opcional)
            <textarea
                v-model="form.notes"
                class="field"
                rows="2"
                maxlength="2000"
                placeholder="Detalhes adicionais sobre esta conta"
                :aria-invalid="!!form.errors.notes"
            />
            <span v-if="form.errors.notes" role="alert" class="text-sm text-negative">{{ form.errors.notes }}</span>
        </label>

        <div v-if="!account" class="rounded-2xl border border-divider px-3 py-1">
            <ToggleSwitch
                v-model="countsInNetWorth"
                label="Contar no patrimônio"
                description="Desligue para dinheiro de outra pessoa: a conta aparece, mas fica fora do total."
            />
        </div>

        <p v-for="message in otherErrors" :key="message" role="alert" class="text-sm text-negative">{{ message }}</p>

        <div class="flex flex-col gap-2">
            <SaveButton :form="form" :label="account ? 'Salvar alterações' : 'Criar conta'" class="w-full" />
            <button type="button" class="btn btn-control w-full" @click="emit('cancel')">Cancelar</button>
        </div>
    </form>

    <div v-if="account" class="mt-6 border-t border-divider pt-5">
        <template v-if="confirmingDelete">
            <p class="mb-3 text-sm text-ink">
                Excluir a conta <strong>{{ account.name }}</strong>? O histórico de transações já registradas é
                preservado.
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
            Excluir conta
        </button>
    </div>
</template>
