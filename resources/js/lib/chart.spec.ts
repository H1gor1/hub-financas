import { afterEach, describe, expect, it } from 'vite-plus/test';
import { axis, coordinates, tooltip, windowed } from './chart';
import { valuesHidden } from './privacy';
import { amount, relativeDate, type Entry } from './dashboard';

const history = [
    { date: '2026-01-01', value: '1000', estimated: true },
    { date: '2026-03-15', value: '1250.25', estimated: false },
];
describe('evolução do patrimônio', () => {
    afterEach(() => {
        valuesHidden.value = false;
    });
    it('usa a última posição anterior no início e preserva o valor até hoje', () => {
        const points = windowed(history, '1M', '2026-03-31');
        expect(points.map((p) => p.date)).toEqual(['2026-02-28', '2026-03-15', '2026-03-31']);
        expect(points.map((p) => p.value)).toEqual(['1000', '1250.25', '1250.25']);
        expect(axis(points)[0]).toBe('28/02');
    });
    it('não inventa um saldo antes do primeiro registro', () => {
        expect(windowed(history, 'Tudo', '2026-03-15')).toEqual(history);
        expect(windowed([], '6M', '2026-03-15')).toEqual([]);
    });
    it('mostra cada mês no semestre mesmo quando começa no último dia do mês', () => {
        expect(axis(windowed(history, '6M', '2026-08-31'))).toEqual(['fev', 'mar', 'abr', 'mai', 'jun', 'jul', 'ago']);
    });
    it('mantém a linha horizontal nos dias sem alteração', () => {
        const points = windowed(history, '1D', '2026-03-31');
        expect(coordinates(points).map((p) => p.y)).toEqual([100, 100]);
    });
    it('formata o valor e mascara a consulta no modo privado', () => {
        expect(tooltip(history[1])).toBe('15/03/2026 · R$ 1.250,25');
        valuesHidden.value = true;
        expect(tooltip(history[1])).toBe('15/03/2026 · R$ •••••');
    });
    it('mostra datas relativas e considera os custos das negociações', () => {
        expect(relativeDate('2026-02-28', '2026-03-01')).toBe('Ontem');
        expect(relativeDate('2026-03-01', '2026-03-01')).toBe('Hoje');
        const entry = { quantity: '10', unit_price: '2.50', fees: '1', kind: 'buy' } as Entry;
        expect(amount(entry)).toBe(-26);
        expect(amount({ ...entry, kind: 'sell' })).toBe(24);
    });
});
