import { describe, expect, it } from 'vite-plus/test';

import {
    applyMoneyInput,
    backspaceMoney,
    formatAlphaCodeMask,
    formatDecimalDisplay,
    formatMoneyDisplay,
    formatTickerMask,
    parseDecimalInput,
    parseMoneyPaste,
    toggleMoneySign,
} from './masks';

describe('máscara de dinheiro (estilo app de banco)', () => {
    it('formata centavos à direita enquanto digita', () => {
        let state = applyMoneyInput('1', '');
        expect(state.canonical).toBe('0.01');
        expect(formatMoneyDisplay(state.canonical)).toBe('R$ 0,01');

        state = applyMoneyInput('R$ 0,012', state.canonical);
        expect(state.canonical).toBe('0.12');
        expect(formatMoneyDisplay(state.canonical)).toBe('R$ 0,12');

        state = applyMoneyInput('R$ 0,123', state.canonical);
        expect(state.canonical).toBe('1.23');
        expect(formatMoneyDisplay(state.canonical)).toBe('R$ 1,23');

        state = applyMoneyInput('R$ 1,234', state.canonical);
        expect(state.canonical).toBe('12.34');
        expect(formatMoneyDisplay(state.canonical)).toBe('R$ 12,34');

        state = applyMoneyInput('R$ 12,345', state.canonical);
        expect(state.canonical).toBe('123.45');
        expect(formatMoneyDisplay(state.canonical)).toBe('R$ 123,45');

        state = applyMoneyInput('R$ 123,456', state.canonical);
        expect(state.canonical).toBe('1234.56');
        expect(formatMoneyDisplay(state.canonical)).toBe('R$ 1.234,56');
    });

    it('aceita digitar zero e apaga corretamente com backspace até limpar', () => {
        const zero = applyMoneyInput('0', '');
        expect(zero.canonical).toBe('0.00');
        expect(formatMoneyDisplay(zero.canonical)).toBe('R$ 0,00');

        const clearedFromZero = backspaceMoney(zero.canonical);
        expect(clearedFromZero.canonical).toBe('');
        expect(formatMoneyDisplay(clearedFromZero.canonical)).toBe('');

        expect(backspaceMoney('1234.56').canonical).toBe('123.45');
        expect(backspaceMoney('0.05').canonical).toBe('0.00');
        expect(applyMoneyInput('R$ 0,0', '0.00').canonical).toBe('');
    });

    it('aceita colar valores em vários formatos pt-BR e en-US', () => {
        expect(parseMoneyPaste('1234,56')).toBe('1234.56');
        expect(parseMoneyPaste('1.234,56')).toBe('1234.56');
        expect(parseMoneyPaste('R$ 1.234,56')).toBe('1234.56');
        expect(parseMoneyPaste('1234,5')).toBe('1234.50');
        expect(parseMoneyPaste('1234')).toBe('1234.00');
        expect(parseMoneyPaste('1234.56')).toBe('1234.56');
        expect(parseMoneyPaste('1.234')).toBe('1234.00');
        expect(parseMoneyPaste('0,00')).toBe('0.00');
        expect(parseMoneyPaste('')).toBe('');
    });

    it('aceita valores negativos apenas quando allowNegative está ativo', () => {
        expect(parseMoneyPaste('-50,25', false)).toBe('50.25');
        expect(parseMoneyPaste('-50,25', true)).toBe('-50.25');
        expect(formatMoneyDisplay('-50.25')).toBe('−R$ 50,25');

        const toggled = toggleMoneySign('50.25', false);
        expect(toggled.canonical).toBe('-50.25');
        expect(toggleMoneySign(toggled.canonical, false).canonical).toBe('50.25');

        const pending = toggleMoneySign('', false);
        expect(pending.pendingNegative).toBe(true);
        expect(formatMoneyDisplay(pending.canonical, 'BRL', pending.pendingNegative)).toBe('−R$ 0,00');
    });

    it('formata outras moedas com prefixo adequado', () => {
        expect(formatMoneyDisplay('1234.56', 'USD')).toBe('US$ 1.234,56');
        expect(formatMoneyDisplay('99.90', 'EUR')).toBe('€ 99,90');
        expect(formatMoneyDisplay('10.00', 'CHF')).toBe('CHF 10,00');
    });
});

describe('máscara decimal pt-BR (quantidade e fator)', () => {
    it('suporta até 8 casas decimais para cripto e formata milhares', () => {
        expect(parseDecimalInput('0,00012345', { maxDecimals: 8 })).toEqual({
            canonical: '0.00012345',
            display: '0,00012345',
        });
        expect(parseDecimalInput('0,0001234599', { maxDecimals: 8 })).toEqual({
            canonical: '0.00012345',
            display: '0,00012345',
        });
        expect(parseDecimalInput('1234,5', { maxDecimals: 8 })).toEqual({
            canonical: '1234.5',
            display: '1.234,5',
        });
        expect(parseDecimalInput('1.234,56', { maxDecimals: 8 })).toEqual({
            canonical: '1234.56',
            display: '1.234,56',
        });
    });

    it('mantém vírgula ao digitar e aceita ponto como decimal', () => {
        expect(parseDecimalInput('10,', { maxDecimals: 8 })).toEqual({
            canonical: '10',
            display: '10,',
        });
        expect(parseDecimalInput('0.001', { maxDecimals: 8 })).toEqual({
            canonical: '0.001',
            display: '0,001',
        });
        expect(parseDecimalInput('2.5', { maxDecimals: 6 })).toEqual({
            canonical: '2.5',
            display: '2,5',
        });
        expect(parseDecimalInput('1.000', { maxDecimals: 8 })).toEqual({
            canonical: '1000',
            display: '1.000',
        });
        expect(formatDecimalDisplay('1234.5678')).toBe('1.234,5678');
    });
});

describe('máscaras de ticker e códigos', () => {
    it('força maiúsculas e remove espaços ou caracteres inválidos', () => {
        expect(formatTickerMask(' itsa4 ')).toBe('ITSA4');
        expect(formatTickerMask('hglg 11')).toBe('HGLG11');
        expect(formatAlphaCodeMask('brl9', 3)).toBe('BRL');
        expect(formatAlphaCodeMask('us1', 2)).toBe('US');
    });
});
