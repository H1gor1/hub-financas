<script setup lang="ts">
// Grade estilo planilha: edição na célula, navegação por teclado, desfazer (Ctrl+Z) e filtros.
import { AllCommunityModule, ModuleRegistry, themeQuartz, type CellValueChangedEvent } from 'ag-grid-community';
import { AgGridVue } from 'ag-grid-vue3';
import { computed } from 'vue';

import { type CellChange, type GridColumn, toColDef } from './columns';

ModuleRegistry.registerModules([AllCommunityModule]);

const props = withDefaults(defineProps<{ rows: Array<{ id: number }>; columns: GridColumn[]; editable?: boolean }>(), {
    editable: false,
});

const emit = defineEmits<{ 'cell-change': [change: CellChange] }>();

const columnDefs = computed(() => props.columns.map((column) => toColDef(column, props.editable)));

// Tema próprio a partir das variáveis CSS: segue claro/escuro sem JS e não tem a cara padrão do AG Grid...
const theme = themeQuartz.withParams({
    accentColor: 'var(--accent)',
    backgroundColor: 'var(--surface)',
    foregroundColor: 'var(--text)',
    borderColor: 'var(--border)',
    headerBackgroundColor: 'var(--surface-muted)',
    oddRowBackgroundColor: 'var(--surface)',
    borderRadius: 2,
    wrapperBorderRadius: 2,
    fontSize: 13,
    headerFontWeight: 600,
    spacing: 6,
});

function onCellValueChanged(event: CellValueChangedEvent) {
    if (event.oldValue === event.newValue) return;
    emit('cell-change', {
        id: (event.data as { id: number }).id,
        field: event.colDef.field as string,
        oldValue: event.oldValue,
        newValue: event.newValue,
    });
}
</script>

<template>
    <AgGridVue
        class="h-[28rem] w-full"
        :theme="theme"
        :row-data="rows"
        :column-defs="columnDefs"
        :get-row-id="(p: { data: { id: number } }) => String(p.data.id)"
        :undo-redo-cell-editing="true"
        :undo-redo-cell-editing-limit="20"
        :stop-editing-when-cells-lose-focus="true"
        @cell-value-changed="onCellValueChanged"
    />
</template>
