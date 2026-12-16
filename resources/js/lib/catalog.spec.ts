import { describe, expect, it } from 'vite-plus/test';

import {
    defaultAccountKind,
    diffFields,
    filterAssets,
    groupAccountsByInstitution,
    groupAssetsByClass,
    sumDecimals,
    summarizeAccounts,
    takesReportedCoins,
    type Account,
    type Asset,
    type Institution,
    withHoldings,
} from './catalog';

const makeInstitution = (overrides: Partial<Institution> = {}): Institution => ({
    id: 1,
    name: 'Banco Inter',
    kind: 'bank',
    country: 'BR',
    notes: null,
    ...overrides,
});

const makeAccount = (overrides: Partial<Account> = {}): Account => ({
    id: 10,
    institution_id: 1,
    name: 'Conta corrente',
    currency: 'BRL',
    kind: 'checking',
    notes: null,
    ...overrides,
});

const makeAsset = (overrides: Partial<Asset> = {}): Asset => ({
    id: 1,
    symbol: 'ITSA4',
    name: 'Itaúsa PN',
    class: 'stock',
    currency: 'BRL',
    sector: 'Bancos',
    is_financial: true,
    price_source: 'brapi',
    ledger_error: null,
    ...overrides,
});

describe('sumDecimals', () => {
    it('soma strings decimais sem perder centavos nem precisão', () => {
        expect(sumDecimals(['0.1', '0.2'])).toBe('0.3');
        expect(sumDecimals(['1234.50', '0.50', '-235.00'])).toBe('1000');
        expect(sumDecimals(['9999999999.99', '0.01'])).toBe('10000000000');
        expect(sumDecimals(['-10.25', '-5.75'])).toBe('-16');
        expect(sumDecimals([])).toBe('0');
    });
});

describe('groupAccountsByInstitution', () => {
    it('agrupa contas por instituição, mantém instituições vazias e preserva saldo nulo', () => {
        const institutions = [
            makeInstitution({ id: 2, name: 'XP Investimentos', kind: 'br_broker' }),
            makeInstitution({ id: 1, name: 'Banco Inter', kind: 'bank' }),
            makeInstitution({ id: 3, name: 'Avenue', kind: 'foreign_broker', country: 'US' }),
        ];
        const accounts = [
            makeAccount({ id: 11, institution_id: 1, name: 'Poupança', kind: 'savings' }),
            makeAccount({ id: 10, institution_id: 1, name: 'Corrente', kind: 'checking' }),
            makeAccount({ id: 12, institution_id: 2, name: 'Renda variável', kind: 'brokerage' }),
        ];
        const balances = { '10': '1500.50', '12': '0' };

        const { groups, orphans } = groupAccountsByInstitution(institutions, accounts, balances);

        expect(orphans).toEqual([]);
        expect(groups.map((g) => g.institution.name)).toEqual(['Avenue', 'Banco Inter', 'XP Investimentos']);
        expect(groups[0].accounts).toEqual([]);
        expect(groups[1].accounts.map((a) => [a.name, a.balance])).toEqual([
            ['Corrente', '1500.50'],
            ['Poupança', null],
        ]);
        expect(groups[2].accounts.map((a) => [a.name, a.balance])).toEqual([['Renda variável', '0']]);
    });

    it('separa contas órfãs quando a instituição não está na lista ativa', () => {
        const accounts = [makeAccount({ id: 20, institution_id: 99, name: 'Antiga' })];
        const { groups, orphans } = groupAccountsByInstitution([], accounts, { '20': '50' });
        expect(groups).toEqual([]);
        expect(orphans).toHaveLength(1);
        expect(orphans[0].balance).toBe('50');
    });
});

describe('summarizeAccounts', () => {
    it('soma apenas contas em BRL e conta contas em outras moedas separadamente', () => {
        const accounts = [
            makeAccount({ id: 1, currency: 'BRL' }),
            makeAccount({ id: 2, currency: 'BRL' }),
            makeAccount({ id: 3, currency: 'BRL' }),
            makeAccount({ id: 4, currency: 'USD' }),
            makeAccount({ id: 5, currency: 'EUR' }),
        ];
        const balances = { '1': '1000.10', '2': '250.20', '4': '500.00' };

        expect(summarizeAccounts(accounts, balances)).toEqual({
            brlTotal: '1250.3',
            totalCount: 5,
            brlCount: 3,
            otherCurrencyCount: 2,
            otherCurrencyWithBalanceCount: 1,
            excludedCount: 0,
            excludedTotal: '0',
        });
    });

    it('mostra a conta fora do patrimônio à parte, sem somar no total', () => {
        const accounts = [
            makeAccount({ id: 1 }),
            makeAccount({ id: 2, kind: 'savings', excluded_from_net_worth: true }),
        ];
        const balances = { '1': '100', '2': '3742.19' };

        expect(summarizeAccounts(accounts, balances)).toMatchObject({
            brlTotal: '100',
            totalCount: 2,
            excludedCount: 1,
            excludedTotal: '3742.19',
        });
    });
});

describe('groupAssetsByClass', () => {
    it('agrupa ativos na ordem canônica das classes e ordena tickers em cada grupo', () => {
        const assets = [
            makeAsset({ id: 1, symbol: 'BTC', name: 'Bitcoin', class: 'crypto' }),
            makeAsset({ id: 2, symbol: 'WEGE3', name: 'WEG ON', class: 'stock' }),
            makeAsset({ id: 3, symbol: 'ITSA4', name: 'Itaúsa PN', class: 'stock' }),
            makeAsset({ id: 4, symbol: 'HGLG11', name: 'CSHG Logística', class: 'fii' }),
            makeAsset({ id: 5, symbol: 'TESOURO', name: 'Tesouro Selic', class: 'fixed_income' }),
        ];

        const groups = groupAssetsByClass(assets);

        expect(groups.map((g) => [g.key, g.label, g.assets.map((a) => a.symbol)])).toEqual([
            ['stock', 'Ações', ['ITSA4', 'WEGE3']],
            ['fii', 'FIIs', ['HGLG11']],
            ['fixed_income', 'Renda fixa', ['TESOURO']],
            ['crypto', 'Cripto', ['BTC']],
        ]);
    });
});

describe('filterAssets', () => {
    const assets = [
        makeAsset({ id: 1, symbol: 'ITSA4', name: 'Itaúsa PN', class: 'stock', sector: 'Bancos', currency: 'BRL' }),
        makeAsset({ id: 2, symbol: 'BTC', name: 'Bitcoin', class: 'crypto', sector: null, currency: 'USD' }),
        makeAsset({ id: 3, symbol: 'TESOURO', name: 'Tesouro IPCA+', class: 'fixed_income', sector: null }),
    ];

    it('filtra por ticker, nome, setor, moeda ou classe ignorando acentos e maiúsculas', () => {
        expect(filterAssets(assets, '')).toHaveLength(3);
        expect(filterAssets(assets, 'itausa').map((a) => a.symbol)).toEqual(['ITSA4']);
        expect(filterAssets(assets, 'acao').map((a) => a.symbol)).toEqual(['ITSA4']);
        expect(filterAssets(assets, 'usd').map((a) => a.symbol)).toEqual(['BTC']);
        expect(filterAssets(assets, 'renda fixa').map((a) => a.symbol)).toEqual(['TESOURO']);
        expect(filterAssets(assets, 'bancos').map((a) => a.symbol)).toEqual(['ITSA4']);
    });
});

describe('diffFields', () => {
    it('retorna apenas os campos realmente modificados', () => {
        expect(
            diffFields({ name: 'Inter', kind: 'bank', notes: null }, { name: 'Inter', kind: 'bank', notes: null }),
        ).toEqual({});
        expect(
            diffFields(
                { name: 'Inter', kind: 'bank', notes: null },
                { name: 'Banco Inter', kind: 'bank', notes: 'Principal' },
            ),
        ).toEqual({
            name: 'Banco Inter',
            notes: 'Principal',
        });
    });
});

describe('withHoldings', () => {
    const holding = (account_id: number, market_value: string | null) => ({
        account_id,
        asset_id: 1,
        symbol: 'BTC',
        name: 'Bitcoin',
        class: 'crypto',
        logo_url: null,
        quantity: '0.01',
        market_value,
    });

    const account = (id: number, kind: string, currency = 'BRL') => ({
        id,
        institution_id: 1,
        name: `Conta ${id}`,
        currency,
        kind,
        notes: null,
    });
    const wallets = [account(1, 'crypto'), account(2, 'crypto'), account(3, 'crypto')];

    it('soma o valor das moedas ao dinheiro da conta e cria saldo para carteira só com cripto', () => {
        expect(
            withHoldings({ '1': '0.55' }, [holding(1, '100.45'), holding(2, '3000'), holding(2, '50.5')], wallets),
        ).toEqual({
            '1': '101',
            '2': '3050.5',
        });
    });

    it('ignora moeda ainda sem cotação', () => {
        expect(withHoldings({}, [holding(3, null)], wallets)).toEqual({});
    });

    it('não soma ações da corretora nem valor em reais em conta de outra moeda', () => {
        const accounts = [account(4, 'brokerage'), account(5, 'crypto', 'USD')];
        expect(withHoldings({ '4': '10', '5': '2' }, [holding(4, '5000'), holding(5, '300')], accounts)).toEqual({
            '4': '10',
            '5': '2',
        });
    });
});

describe('takesReportedCoins', () => {
    it('aceita carteira cripto manual e deixa a conta da API da OKX para a sincronização', () => {
        const base = { id: 1, institution_id: 1, name: 'OKX', currency: 'BRL', kind: 'crypto', notes: null };
        expect(takesReportedCoins({ ...base, origin: 'manual' })).toBe(true);
        expect(takesReportedCoins({ ...base, origin: 'import_okx' })).toBe(false);
        expect(takesReportedCoins({ ...base, kind: 'checking', origin: 'manual' })).toBe(false);
    });
});

describe('defaultAccountKind', () => {
    it('sugere carteira cripto em exchange e carteira digital', () => {
        expect(defaultAccountKind('exchange')).toBe('crypto');
        expect(defaultAccountKind('wallet')).toBe('crypto');
        expect(defaultAccountKind('bank')).toBe('checking');
        expect(defaultAccountKind(undefined)).toBe('checking');
    });
});
