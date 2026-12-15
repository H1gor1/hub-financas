import { describe, expect, it } from 'vite-plus/test';
import { decimalInput, numericFields, transactionFields } from './transaction-form';

const split = {
    id: 1,
    kind: 'split',
    account_id: 1,
    asset_id: 2,
    trade_date: '2026-12-14',
    notes: null,
    origin: 'import_b3',
    gross_amount: null,
    quantity: '100.0000000000',
    unit_price: null,
    fees: '0.00000000',
    ratio: null,
};
const form = { ...split, notes: '', gross_amount: '', quantity: '100', unit_price: '', fees: '0', ratio: '' };

describe('edição de transações', () => {
    it('preserva o desdobramento da B3 por quantidade ao editar apenas a nota', () => {
        expect(numericFields(form, split)).toEqual(['quantity']);
        expect(transactionFields({ ...form, notes: 'B3' }, split)).toEqual({ notes: 'B3' });
        expect(transactionFields({ ...form, quantity: '120,50' }, split)).toEqual({ quantity: '120.5' });
    });
    it('usa fator para novos desdobramentos e para os já registrados por fator', () => {
        expect(numericFields(form)).toEqual(['ratio']);
        expect(transactionFields({ ...form, ratio: '1,25' }, { ...split, quantity: null, ratio: '1.5' })).toEqual({
            ratio: '1.25',
        });
    });
    it('pré-preenche com vírgula sem arredondar a quantidade', () => {
        expect(decimalInput(split.quantity)).toBe('100');
        expect(decimalInput('123456789012345678.1234567890')).toBe('123456789012345678,123456789');
        expect(decimalInput('-10.50000000')).toBe('-10,5');
    });
    it('não trava campos de mesmo valor ao editar compra', () => {
        const buy = { ...split, kind: 'buy', unit_price: '10.50000000', fees: '1.00000000' };
        expect(
            transactionFields({ ...form, kind: 'buy', quantity: '100,0', unit_price: '10,50', fees: '1,00' }, buy),
        ).toEqual({});
    });
    it('distingue milhares pt-BR de frações', () => {
        const entry = { ...split, kind: 'contribution', asset_id: null, gross_amount: '1000.00' };
        const cash = { ...form, kind: 'contribution', asset_id: '' };
        expect(transactionFields({ ...cash, gross_amount: '1.000' }, entry)).toEqual({});
        expect(transactionFields({ ...cash, gross_amount: '1.234,56' }, entry)).toEqual({ gross_amount: '1234.56' });
        expect(transactionFields({ ...form, quantity: '0.001' }, split)).toEqual({ quantity: '0.001' });
    });
});
