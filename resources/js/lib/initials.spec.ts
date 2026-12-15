import { describe, expect, it } from 'vite-plus/test';

import { computeInitials, initialsColor } from './initials';

describe('computeInitials', () => {
    it('ignora palavras genéricas como Banco, Corretora, de e do', () => {
        expect(computeInitials('Banco Inter')).toBe('IN');
        expect(computeInitials('Corretora Exemplo')).toBe('EX');
        expect(computeInitials('Banco do Brasil')).toBe('BR');
        expect(computeInitials('Banco BTG Pactual')).toBe('BP');
        expect(computeInitials('Café da tarde')).toBe('CT');
    });

    it('usa a primeira letra das duas primeiras palavras significativas', () => {
        expect(computeInitials('XP Investimentos')).toBe('XI');
        expect(computeInitials('Mercado Pago')).toBe('MP');
        expect(computeInitials('Itaú Unibanco')).toBe('IU');
    });

    it('usa as duas primeiras letras quando há apenas uma palavra significativa', () => {
        expect(computeInitials('Avenue')).toBe('AV');
        expect(computeInitials('Nubank')).toBe('NU');
        expect(computeInitials('ITSA4')).toBe('IT');
    });

    it('mantém fallback seguro para nomes compostos só de palavras genéricas ou vazios', () => {
        expect(computeInitials('Banco')).toBe('BA');
        expect(computeInitials('   ')).toBe('');
    });
});

describe('initialsColor', () => {
    it('gera cor estável para o mesmo nome', () => {
        expect(initialsColor('Banco Inter')).toEqual(initialsColor('Banco Inter'));
        expect(initialsColor('Banco Inter')).toHaveLength(2);
    });
});
