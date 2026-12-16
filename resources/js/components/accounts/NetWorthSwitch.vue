<script setup lang="ts">
import { router } from '@inertiajs/vue3';
import { ref } from 'vue';

import ToggleSwitch from '@/components/ToggleSwitch.vue';
import type { Account } from '@/lib/catalog';
import { notify } from '@/lib/toast';

const props = defineProps<{ account: Account }>();

const counts = ref(!props.account.excluded_from_net_worth);
const saving = ref(false);

function save(next: boolean) {
    const previous = !next;
    saving.value = true;
    router.put(
        `/accounts/${props.account.id}/net-worth`,
        { excluded_from_net_worth: !next },
        {
            preserveScroll: true,
            preserveState: true,
            onSuccess: () => notify(next ? 'Conta voltou para o patrimônio' : 'Conta fora do patrimônio'),
            onError: () => {
                counts.value = previous;
                notify('Não foi possível salvar. Tente de novo.', 'error');
            },
            onFinish: () => {
                saving.value = false;
            },
        },
    );
}
</script>
<template>
    <ToggleSwitch
        v-model="counts"
        label="Contar no patrimônio"
        :description="
            counts
                ? 'O saldo soma no patrimônio total e no gráfico.'
                : 'Dinheiro de outra pessoa: continua aqui, mas fica fora do total e do gráfico.'
        "
        :busy="saving"
        @update:model-value="save"
    />
</template>
