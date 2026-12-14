import type { ValueFormatterParams } from 'ag-grid-community';
import { afterEach, describe, expect, it, vi } from 'vite-plus/test';

import { nextTick } from 'vue';
import { toColDef } from '@/components/grid/columns';

import { MASKED_MONEY, money, valuesHidden } from './privacy';

function show(type: 'money' | 'signedMoney' | 'signedPercent' | 'quantity', value: string | null): string {
    const formatter = toColDef({ field: 'v', header: 'V', type }, false).valueFormatter as (
        params: ValueFormatterParams,
    ) => string;
    return formatter({ value } as ValueFormatterParams);
}

describe('modo privado', () => {
    afterEach(() => {
        vi.unstubAllGlobals();
        valuesHidden.value = false;
    });

    it('restaura o modo privado ao recarregar e grava as duas preferências', async () => {
        const storage = new Map<string, string>();
        vi.stubGlobal('localStorage', {
            getItem: (key: string) => storage.get(key) ?? null,
            setItem: (key: string, value: string) => storage.set(key, value),
        });
        valuesHidden.value = true;
        await nextTick();
        expect(storage.get('patrimonio-hide-values')).toBe('1');

        vi.resetModules();
        const reloaded = await import('./privacy');
        expect(reloaded.valuesHidden.value).toBe(true);
        reloaded.valuesHidden.value = false;
        await nextTick();
        expect(storage.get('patrimonio-hide-values')).toBe('0');
    });

    it.each(['money', 'signedMoney', 'quantity'] as const)('bloqueia edição de %s enquanto oculto', (type) => {
        const column = { field: 'v', header: 'V', type };
        const editable = toColDef(column, true).editable as () => boolean;
        expect(editable()).toBe(true);
        valuesHidden.value = true;
        expect(editable()).toBe(false);
        valuesHidden.value = false;
        expect(editable()).toBe(true);
        expect(toColDef(column, false).editable).toBe(false);
    });

    it('mascara valores e quantidades e mantém células vazias', () => {
        valuesHidden.value = true;

        expect(show('quantity', '10000')).toBe('•••••');
        expect(show('quantity', null)).toBe('');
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
