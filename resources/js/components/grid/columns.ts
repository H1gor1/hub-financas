import type { ColDef } from 'ag-grid-community';

import { formatBRL, formatDate, formatPct } from '@/lib/format';

/** Como uma coluna se comporta na grade. `field` é o nome da coluna no backend. */
export interface GridColumn {
    field: string;
    header: string;
    type?: 'text' | 'money' | 'quantity' | 'percent' | 'date' | 'choice' | 'boolean';
    /** Para `choice`: valor gravado → rótulo em pt-BR. */
    options?: Record<string, string>;
    editable?: boolean;
    pinned?: boolean;
}

/** Emitido pela grade quando o usuário termina de editar uma célula. */
export interface CellChange {
    id: number;
    field: string;
    oldValue: unknown;
    newValue: unknown;
}

const NUMERIC = ['money', 'quantity', 'percent'];

/** Traduz nossa descrição simples de coluna para a configuração do AG Grid. */
export function toColDef(column: GridColumn, gridEditable: boolean): ColDef {
    const type = column.type ?? 'text';
    const def: ColDef = {
        field: column.field,
        headerName: column.header,
        editable: gridEditable && (column.editable ?? true),
        pinned: column.pinned ? 'left' : undefined,
        sortable: true,
        filter: true,
    };

    if (NUMERIC.includes(type)) {
        def.cellClass = 'num';
        def.headerClass = 'ag-right-aligned-header';
    }

    switch (type) {
        case 'money':
            def.valueFormatter = (p) => (p.value == null ? '' : formatBRL(String(p.value)));
            break;
        case 'percent':
            def.valueFormatter = (p) => (p.value == null ? '' : formatPct(String(p.value)));
            break;
        case 'quantity':
            def.valueFormatter = (p) => (p.value == null ? '' : String(p.value).replace('.', ','));
            break;
        case 'date':
            def.valueFormatter = (p) => formatDate(p.value);
            break;
        case 'choice':
            def.valueFormatter = (p) => column.options?.[p.value] ?? p.value ?? '';
            def.cellEditor = 'agSelectCellEditor';
            def.cellEditorParams = { values: Object.keys(column.options ?? {}) };
            break;
        case 'boolean':
            def.cellDataType = 'boolean';
            break;
    }

    return def;
}
