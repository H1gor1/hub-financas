<script setup lang="ts">
// Grade estilo planilha: edição na célula, navegação por teclado, desfazer (Ctrl+Z) e filtros.
import {
    AllCommunityModule,
    ModuleRegistry,
    themeQuartz,
    type CellValueChangedEvent,
    type GridApi,
    type GridReadyEvent,
} from 'ag-grid-community';
import { AgGridVue } from 'ag-grid-vue3';
import { computed, shallowRef, watch } from 'vue';

import { valuesHidden } from '@/lib/privacy';

import { type CellChange, type GridColumn, toColDef } from './columns';

ModuleRegistry.registerModules([AllCommunityModule]);

const props = withDefaults(defineProps<{ rows: Array<{ id: number }>; columns: GridColumn[]; editable?: boolean }>(), {
    editable: false,
});

const emit = defineEmits<{ 'cell-change': [change: CellChange] }>();

// Poucas linhas: a grade cresce com o conteúdo (sem vazio). Muitas: altura fixa com rolagem.
const fitsOnScreen = computed(() => props.rows.length <= 12);

const columnDefs = computed(() => props.columns.map((column) => toColDef(column, props.editable)));

// Cores de docs/design.md via variáveis CSS: a grade segue o tema claro/escuro sem JS.
const theme = themeQuartz.withParams({
    // Barras de rolagem nativas seguem o `color-scheme` da página (claro/escuro).
    browserColorScheme: 'inherit',
    accentColor: 'var(--brand)',
    backgroundColor: 'var(--canvas)',
    foregroundColor: 'var(--ink)',
    textColor: 'var(--ink)',
    subtleTextColor: 'var(--secondary)',
    borderColor: 'var(--divider)',
    headerBackgroundColor: 'var(--canvas)',
    headerTextColor: 'var(--secondary)',
    oddRowBackgroundColor: 'var(--canvas)',
    rowHoverColor: 'var(--row-hover)',
    inputBackgroundColor: 'var(--field)',
    inputBorder: { color: 'var(--field-border)' },
    fontFamily: 'inherit',
    fontSize: 14,
    headerFontSize: 13,
    headerFontWeight: 510,
    borderRadius: 12,
    wrapperBorderRadius: 0,
    wrapperBorder: false,
    columnBorder: false,
    spacing: 7,
});

// O olho troca o texto das células de dinheiro e quantidade; a grade precisa redesenhar.
const api = shallowRef<GridApi>();
watch(valuesHidden, () => api.value?.refreshCells({ force: true }));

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
        class="w-full"
        :class="{ 'h-[32rem]': !fitsOnScreen }"
        :dom-layout="fitsOnScreen ? 'autoHeight' : 'normal'"
        :theme="theme"
        :row-data="rows"
        :column-defs="columnDefs"
        :get-row-id="(p: { data: { id: number } }) => String(p.data.id)"
        :undo-redo-cell-editing="true"
        :undo-redo-cell-editing-limit="20"
        :stop-editing-when-cells-lose-focus="true"
        @grid-ready="(event: GridReadyEvent) => (api = event.api)"
        @cell-value-changed="onCellValueChanged"
    />
</template>
