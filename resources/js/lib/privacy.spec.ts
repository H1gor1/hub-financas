import { afterEach, describe, expect, it, vi } from 'vite-plus/test';
import { nextTick } from 'vue';

import { MASKED_MONEY, MASKED_QUANTITY, money, moneyForCurrency, valuesHidden } from './privacy';

describe('modo privado', () => {
    afterEach(() => {
        vi.unstubAllGlobals();
        valuesHidden.value = false;
    });

    it('restaura o modo privado ao recarregar e grava a preferência', async () => {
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

    it('mascara valores em reais e em outras moedas quando oculto', () => {
        valuesHidden.value = true;

        expect(money('R$ 1.234,50')).toBe(MASKED_MONEY);
        expect(moneyForCurrency('R$ 1.234,50', 'BRL')).toBe(MASKED_MONEY);
        expect(moneyForCurrency('US$ 500,00', 'usd')).toBe(`USD ${MASKED_QUANTITY}`);
    });

    it('exibe os valores originais quando o olho está aberto', () => {
        valuesHidden.value = false;

        expect(money('R$ 1.234,50')).toBe('R$ 1.234,50');
        expect(moneyForCurrency('US$ 500,00', 'USD')).toBe('US$ 500,00');
    });
});
