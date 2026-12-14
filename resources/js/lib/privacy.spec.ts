import type { ValueFormatterParams } from 'ag-grid-community';
import { afterEach, describe, expect, it } from 'vite-plus/test';

import { toColDef } from '@/components/grid/columns';

import { MASKED_MONEY, money, valuesHidden } from './privacy';

function show(type: 'money' | 'signedMoney' | 'signedPercent', value: string): string {
    const formatter = toColDef({ field: 'v', header: 'V', type }, false).valueFormatter as (
        params: ValueFormatterParams,
    ) => string;
    return formatter({ value } as ValueFormatterParams);
}

describe('modo privado', () => {
    afterEach(() => {
        valuesHidden.value = false;
    });

    it('privacy_mode_masks_amounts', () => {
        valuesHidden.value = true;

        expect(money('R$ 1.234,50')).toBe(MASKED_MONEY);
        expect(show('money', '1234.5')).toBe(MASKED_MONEY);
        expect(show('signedMoney', '-12.5')).toBe(MASKED_MONEY);
    });

    it('percentual continua visível: não revela o montante', () => {
        valuesHidden.value = true;

        expect(show('signedPercent', '0.25')).toBe('+25,0%');
    });

    it('com o olho aberto mostra os valores com sinal', () => {
        expect(show('money', '1234.5')).toBe('R$ 1.234,50');
        expect(show('signedMoney', '-12.5')).toBe('−R$ 12,50');
    });
});
