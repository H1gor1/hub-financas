import { parseDecimalBR } from './format';
import type { Entry } from './dashboard';

export const fieldLabels = {
    gross_amount: 'Valor em reais',
    quantity: 'Quantidade',
    unit_price: 'Preço unitário em reais',
    fees: 'Custos em reais',
    ratio: 'Fator',
};
type Field = keyof typeof fieldLabels;
type Draft = Record<Field, string> & { kind: string; asset_id: string | number; trade_date: string; notes: string };

export function numericFields(form: Pick<Draft, 'kind' | 'asset_id'>, entry?: Entry): Field[] {
    if (form.kind === 'buy' || form.kind === 'sell') return ['quantity', 'unit_price', 'fees'];
    // Na B3, um desdobramento pode registrar apenas as ações recebidas, sem multiplicador.
    if (form.kind === 'split' && entry?.quantity != null && entry.ratio == null) return ['quantity'];
    if (form.kind === 'split' || form.kind === 'reverse_split') return ['ratio'];
    if (
        form.kind === 'bonus' ||
        form.kind === 'position_adjustment' ||
        (form.kind === 'initial_balance' && form.asset_id !== '')
    )
        return ['quantity', 'unit_price'];
    return ['gross_amount'];
}

// Mantém a precisão de NUMERIC sem converter para ponto flutuante.
function normalize(value: string | null) {
    if (value == null) return null;
    const trimmed = value
        .replace(/^(-?)0+(?=\d)/, '$1')
        .replace(/(\.\d*?)0+$/, '$1')
        .replace(/\.$/, '');
    return trimmed === '-0' ? '0' : trimmed;
}

export function canonicalInput(value?: string | null) {
    return normalize(value ?? null) ?? '';
}

export function decimalInput(value?: string | null) {
    return normalize(value ?? null)?.replace('.', ',') ?? '';
}

function parseInput(input: string, canonical = false) {
    if (canonical) {
        const trimmed = input.trim().replace(/−/g, '-');
        return trimmed === '' ? null : normalize(trimmed);
    }
    const text = input.replace(/R\$|\s/g, '');
    // Em pt-BR, 1.000 é mil. Frações menores que um também aceitam 0.001.
    if (/^-?[1-9]\d{0,2}(\.\d{3})+$/.test(text)) return text.replaceAll('.', '');
    return normalize(parseDecimalBR(text));
}

export function transactionFields(form: Draft, entry?: Entry, options?: { canonical?: boolean }) {
    const fields: Record<string, string | null> = {};
    if (form.trade_date !== entry?.trade_date) fields.trade_date = form.trade_date;
    const notes = form.notes.trim() || null;
    if (!entry || notes !== (entry.notes?.trim() || null)) fields.notes = notes;
    for (const key of numericFields(form, entry)) {
        const value = parseInput(form[key], options?.canonical) ?? (key === 'fees' ? '0' : null);
        if (!entry || value !== normalize(entry[key])) fields[key] = value;
    }
    return fields;
}
