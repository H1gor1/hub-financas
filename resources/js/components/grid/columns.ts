import type { ColDef } from 'ag-grid-community';

import { formatBRL, formatDate, formatPct, formatQuantity, formatSigned } from '@/lib/format';
import { MASKED_QUANTITY, money, valuesHidden } from '@/lib/privacy';

/** Como uma coluna se comporta na grade. `field` é o nome da coluna no backend. */
export interface GridColumn {
    field: string;
    header: string;
    type?: 'text' | 'money' | 'signedMoney' | 'quantity' | 'percent' | 'signedPercent' | 'date' | 'choice' | 'boolean';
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

const NUMERIC = ['money', 'signedMoney', 'quantity', 'percent', 'signedPercent'];

// Resultado: sinal junto da cor (docs/design.md §2).
const SIGN_COLORS = {
    'text-positive': (p: { value: unknown }) => Number(p.value) > 0,
    'text-negative': (p: { value: unknown }) => Number(p.value) < 0,
};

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
        def.comparator = (a, b) => {
            if (a == null) return b == null ? 0 : -1;
            if (b == null) return 1;
            return Number(a) - Number(b);
        };
        def.cellClass = 'num';
        def.headerClass = 'ag-right-aligned-header';
        def.valueParser = (p) => parseDecimalBR(p.newValue as string | number | null);
    }

    // O editor exibe o valor original mesmo nas células mascaradas.
    if (def.editable === true && ['money', 'signedMoney', 'quantity'].includes(type)) {
        def.editable = () => !valuesHidden.value;
    }

    switch (type) {
        case 'money':
            def.valueFormatter = (p) => (p.value == null ? '' : money(formatBRL(String(p.value))));
            break;
        case 'signedMoney':
            def.valueFormatter = (p) => (p.value == null ? '' : money(formatSigned(String(p.value), 'money')));
            def.cellClassRules = SIGN_COLORS;
            break;
        case 'signedPercent':
            def.valueFormatter = (p) => (p.value == null ? '' : formatSigned(String(p.value)));
            def.cellClassRules = SIGN_COLORS;
            break;
        case 'percent':
            def.valueFormatter = (p) => (p.value == null ? '' : formatPct(String(p.value)));
            break;
        case 'quantity':
            def.valueFormatter = (p) => {
                if (p.value == null) return '';
                return valuesHidden.value ? MASKED_QUANTITY : formatQuantity(String(p.value));
            };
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

/** O que o usuário digitou ("1.234,56", "R$ 10,5", "7") → string decimal para o backend ("1234.56"). */
export function parseDecimalBR(typed: string | number | null | undefined): string | null {
    const text = String(typed ?? '')
        .replace(/R\$|\s/g, '')
        .trim();
    if (text === '') return null;
    return text.includes(',') ? text.replace(/\./g, '').replace(',', '.') : text;
}
