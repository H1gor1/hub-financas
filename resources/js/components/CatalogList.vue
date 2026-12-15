<script setup lang="ts">
import { router } from '@inertiajs/vue3';
import { defineAsyncComponent, onMounted, onUnmounted, ref } from 'vue';
import type { GridColumn } from '@/components/grid/columns';
import { formatBRL } from '@/lib/format';
import { money, valuesHidden } from '@/lib/privacy';
import { saveCell } from '@/lib/save-cell';
import Initials from './Initials.vue';
import PanelDialog from './PanelDialog.vue';

const DataGrid = defineAsyncComponent(() => import('./grid/DataGrid.vue'));
type Item = {
    id: number;
    name: string;
    symbol?: string;
    balance?: string | null;
    kind?: string;
    class?: string;
    ledger_error?: string | null;
};
const props = defineProps<{ rows: Item[]; columns: GridColumn[]; resource: 'assets' | 'institutions' | 'accounts' }>();
const mobile = ref(true);
const size = matchMedia('(max-width:800px)');
function resize() {
    mobile.value = size.matches;
}
onMounted(() => {
    resize();
    size.addEventListener('change', resize);
});
onUnmounted(() => size.removeEventListener('change', resize));

const editing = ref<Item>();
const draft = ref<Record<string, string | number | boolean | null>>({});
const errors = ref<Record<string, string>>({});
function edit(item: Item) {
    editing.value = item;
    draft.value = Object.fromEntries(Object.entries(item));
    errors.value = {};
}
function submit(item: Item) {
    const original = Object.fromEntries(Object.entries(item));
    const changes = Object.fromEntries(
        props.columns
            .filter((c) => c.editable !== false && original[c.field] !== draft.value[c.field])
            .map((c) => [c.field, draft.value[c.field]]),
    );
    if (!Object.keys(changes).length) {
        editing.value = undefined;
        return;
    }
    router.patch(`/${props.resource}/${item.id}`, changes, {
        preserveScroll: true,
        onSuccess: () => {
            editing.value = undefined;
        },
        onError: (e) => (errors.value = e),
    });
}
function subtitle(item: Item) {
    const field = item.symbol ? 'class' : 'kind';
    const options = props.columns.find((c) => c.field === field)?.options;
    return options?.[item.class ?? item.kind ?? ''];
}
</script>
<template>
    <DataGrid
        v-if="!mobile"
        :rows="
            valuesHidden
                ? rows.map((row) => ({ ...row, ledger_error: null, balance: row.balance == null ? null : 0 }))
                : rows
        "
        :columns="columns"
        editable
        @cell-change="(change) => saveCell(resource, change)"
    />
    <div v-else>
        <button v-for="row in rows" :key="row.id" class="record row" @click="edit(row)">
            <Initials :name="row.symbol || row.name" />
            <span class="record-name"
                ><strong>{{ row.symbol || row.name }}</strong
                ><small>{{ row.symbol ? row.name : subtitle(row) }}</small></span
            >
            <span v-if="resource === 'accounts'" class="record-value"
                ><strong>{{ row.balance == null ? '—' : money(formatBRL(row.balance)) }}</strong></span
            >
            <span aria-hidden="true">›</span>
        </button>
    </div>
    <PanelDialog v-if="editing" :title="editing.name" @close="editing = undefined">
        <form class="dialog-form" @submit.prevent="submit(editing)">
            <p v-if="editing.ledger_error && !valuesHidden" class="text-negative">{{ editing.ledger_error }}</p>
            <label v-for="column in columns.filter((c) => c.editable !== false)" :key="column.field"
                >{{ column.header }}
                <select v-if="column.options" v-model="draft[column.field]" class="field">
                    <option v-for="(name, value) in column.options" :key="value" :value="value">{{ name }}</option>
                </select>
                <input
                    v-else-if="column.type === 'boolean'"
                    v-model="draft[column.field]"
                    class="size-5"
                    type="checkbox"
                />
                <input v-else v-model="draft[column.field]" class="field" />
            </label>
            <p v-for="message in errors" :key="message" role="alert" class="text-negative">{{ message }}</p>
            <button class="btn btn-action">Salvar alterações</button>
        </form>
    </PanelDialog>
</template>
