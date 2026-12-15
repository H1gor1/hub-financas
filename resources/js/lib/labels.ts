// Rótulos pt-BR dos valores que o banco guarda em inglês (decisão em docs/decisions.md).

export const institutionKinds: Record<string, string> = {
    bank: 'Banco',
    br_broker: 'Corretora (Brasil)',
    foreign_broker: 'Corretora (exterior)',
    exchange: 'Exchange cripto',
    wallet: 'Carteira',
    other: 'Outro',
};

export const accountKinds: Record<string, string> = {
    brokerage: 'Investimentos',
    checking: 'Corrente',
    savings: 'Poupança / caixinha',
    crypto: 'Cripto',
    other: 'Outra',
};

export const assetClasses: Record<string, string> = {
    stock: 'Ação',
    fii: 'FII',
    etf: 'ETF',
    bdr: 'BDR',
    fixed_income: 'Renda fixa',
    cdi_box: 'Caixinha CDI',
    crypto: 'Cripto',
    currency: 'Moeda',
    other: 'Outros',
};

export const assetClassGroups: Record<string, string> = {
    stock: 'Ações',
    fii: 'FIIs',
    etf: 'ETFs',
    bdr: 'BDRs',
    fixed_income: 'Renda fixa',
    cdi_box: 'Caixinha CDI',
    crypto: 'Cripto',
    currency: 'Moedas',
    other: 'Outros',
};

export const balanceOperations = {
    deposit: 'Entrada',
    withdraw: 'Saída',
    set_balance: 'Ajustar saldo',
} as const;

export type BalanceOperation = keyof typeof balanceOperations;

export const priceSources: Record<string, string> = {
    brapi: 'brapi',
    coingecko: 'CoinGecko',
    cdi_calc: 'Cálculo CDI',
    manual: 'Manual',
    none: 'Sem cotação',
};

export const transactionKinds: Record<string, string> = {
    buy: 'Compra',
    sell: 'Venda',
    dividend: 'Dividendo',
    jcp: 'Juros sobre capital próprio',
    fii_income: 'Rendimento de FII',
    contribution: 'Entrada',
    withdrawal: 'Saída',
    transfer_out: 'Transferência enviada',
    transfer_in: 'Transferência recebida',
    fee: 'Taxa',
    split: 'Desdobramento',
    reverse_split: 'Grupamento',
    bonus: 'Bonificação',
    balance_adjustment: 'Ajuste de saldo',
    interest: 'Juros',
    initial_balance: 'Saldo inicial',
    position_adjustment: 'Ajuste de posição',
};

export const investmentKinds: Record<string, string> = {
    ...transactionKinds,
    contribution: 'Aporte',
    withdrawal: 'Resgate',
};

export const importKinds: Record<string, string> = {
    b3_movement: 'B3 — Movimentação',
    b3_position: 'B3 — Posição',
};

export const importStatuses: Record<string, string> = {
    preview: 'Prévia',
    confirmed: 'Confirmada',
    discarded: 'Descartada',
};

export const rowActions: Record<string, string> = {
    new: 'Nova',
    changed: 'Alterada',
    duplicate: 'Já importada',
    unrecognized: 'Revisar',
    error: 'Erro',
    manual_conflict: 'Editada à mão',
};
