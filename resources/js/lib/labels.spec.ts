import { describe, expect, it } from 'vite-plus/test';
import { transactionLabels } from './dashboard';
import { openingBalanceTitle } from './labels';

describe('rótulos da lista de transações', () => {
    it.each([
        ['withdrawal', 'Café da tarde', 'Saída'],
        ['withdrawal', 'Supermercado', 'Saída'],
        ['contribution', 'Pagamento recebido', 'Entrada'],
        ['transfer_in', 'Pix recebido', 'Transferência recebida'],
        ['transfer_out', 'Pix enviado', 'Transferência enviada'],
    ])('exibe %s de conta com a descrição %s', (kind, notes, category) => {
        expect(transactionLabels({ kind, asset_id: null, notes }, 'Conta principal')).toEqual({
            title: notes,
            category,
            subtitle: `${category} · Conta principal`,
        });
    });

    it.each([
        ['withdrawal', 'Resgate'],
        ['contribution', 'Aporte'],
        ['sell', 'Venda'],
    ])('identifica %s pelo vínculo com o ativo mesmo sem símbolo disponível', (kind, category) => {
        expect(transactionLabels({ kind, asset_id: 7, notes: 'Reserva' }, 'Corretora').subtitle).toBe(
            `${category} · Corretora`,
        );
    });

    it('evita repetir a categoria quando ela já está no título', () => {
        const entry = { kind: 'withdrawal', asset_id: null, notes: null };
        expect(transactionLabels(entry, 'Conta')).toMatchObject({ title: 'Saída', subtitle: 'Conta' });
        expect(transactionLabels({ ...entry, asset_id: 7 }, 'Corretora', 'CDB')).toMatchObject({
            title: 'Resgate · CDB',
            subtitle: 'Corretora',
        });
    });
});

describe('saldo de abertura nas movimentações', () => {
    it('mostra caixinha como saldo e conta como saldo anterior ao histórico', () => {
        const pluggy = 'Saldo inicial (anterior ao histórico)';
        expect(openingBalanceTitle(pluggy, 'savings')).toBe('Saldo da caixinha');
        expect(openingBalanceTitle(pluggy, 'checking')).toBe('Saldo anterior ao histórico');
        expect(openingBalanceTitle('Meu ajuste', 'savings')).toBe('Meu ajuste');
    });
});
