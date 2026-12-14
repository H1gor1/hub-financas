import { describe, expect, it } from 'vite-plus/test';
import { parseDecimalBR, toColDef } from '@/components/grid/columns';

import { formatBRL, formatDate, formatPct, formatQuantity, formatSigned } from './format';

describe('format', () => {
    it('formata reais no padrão brasileiro', () => {
        expect(formatBRL('1234.5')).toBe('R$ 1.234,50');
        expect(formatBRL('0')).toBe('R$ 0,00');
        expect(formatBRL('-10')).toBe('−R$ 10,00');
    });

    it('formata percentual a partir da fração', () => {
        expect(formatPct('0.123')).toBe('12,3%');
        expect(formatPct('0.12345', 2)).toBe('12,35%');
    });

    it('variação sempre leva sinal + ou −', () => {
        expect(formatSigned('-0.05')).toBe('−5,0%');
        expect(formatSigned('0.05')).toBe('+5,0%');
        expect(formatSigned('12.5', 'money')).toBe('+R$ 12,50');
    });

    it('não perde centavos em valores grandes (string, não float)', () => {
        expect(formatBRL('12345678901.23')).toBe('R$ 12.345.678.901,23');
    });

    it('formata data ISO como dd/mm/aaaa sem passar por fuso horário', () => {
        expect(formatDate('2026-03-02')).toBe('02/03/2026');
        expect(formatDate('2026-03-02T23:30:00Z')).toBe('02/03/2026');
        expect(formatDate(null)).toBe('');
    });
});

describe('formatQuantity', () => {
    it('não mostra zeros à direita e agrupa milhares', () => {
        expect(formatQuantity('50.0000000000')).toBe('50');
        expect(formatQuantity('1234.5')).toBe('1.234,5');
        expect(formatQuantity('0.00012345')).toBe('0,00012345');
    });
});

describe('parseDecimalBR', () => {
    it('aceita o jeito brasileiro de digitar números', () => {
        expect(parseDecimalBR('1.234,56')).toBe('1234.56');
        expect(parseDecimalBR('R$ 10,5')).toBe('10.5');
        expect(parseDecimalBR('7')).toBe('7');
        expect(parseDecimalBR('')).toBeNull();
    });
});

describe('ordenação numérica da grade', () => {
    it.each(['money', 'signedMoney', 'quantity', 'percent', 'signedPercent'] as const)(
        'ordena %s pelo valor',
        (type) => {
            const compare = toColDef({ field: 'v', header: 'V', type }, false).comparator as (
                a: string | null,
                b: string | null,
            ) => number;
            expect(['1250', null, '-10', '200', '-100', null].sort(compare)).toEqual([
                null,
                null,
                '-100',
                '-10',
                '200',
                '1250',
            ]);
        },
    );
});
