import { expect, it } from 'vite-plus/test';
import { places, staggerDelay, dismissSheet, dragOffset } from './motion';

it('alinha os dígitos pelos centavos e deixa sinais e separadores fixos', () => {
    const next = places('−R$ 1.000,01');
    expect(next.filter((p) => p.digit).map((p) => p.place)).toEqual([8, 6, 5, 4, 2, 1]);
    expect(places('R$ •••••').some((p) => p.digit)).toBe(false);
});
it('limita a sequência à primeira tela e a menos de 300 ms', () => {
    expect([0, 1, 8, 9, 500].map(staggerDelay)).toEqual([0, 34, 272, null, null]);
});

it('fecha pelo percurso ou pela velocidade recente para baixo, nunca pelo toque', () => {
    expect(dismissSheet(180, 0, 600)).toBe(true);
    expect(dismissSheet(44, 0.9, 600)).toBe(true);
    expect(dismissSheet(44, -1, 600)).toBe(false);
    expect(dismissSheet(5, 3, 600)).toBe(false);
    expect(dragOffset(-100)).toBe(-20);
    expect(dragOffset(100)).toBe(100);
});
