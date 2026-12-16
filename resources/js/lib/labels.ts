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
    credit_card: 'Cartão de crédito',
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
    bank_statement: 'Extrato / Fatura',
};

export const movementSources: Record<string, string> = {
    file: 'Arquivo',
    pluggy: 'Pluggy',
    manual: 'Manual',
};

export const movementKinds: Record<string, string> = {
    income: 'Entrada',
    expense: 'Saída',
    transfer_in: 'Transf. recebida',
    transfer_out: 'Transf. enviada',
    card_purchase: 'Compra no cartão',
    card_payment: 'Pagamento de fatura',
    card_refund: 'Estorno / crédito',
    iof: 'IOF',
    fee: 'Tarifa',
    interest: 'Rendimento',
    adjustment: 'Ajuste',
};

export const movementCategories: Record<string, string> = {
    transport: 'Transporte',
    food: 'Alimentação',
    shopping: 'Compras',
    services: 'Serviços',
    subscriptions: 'Assinaturas',
    health: 'Saúde',
    housing: 'Moradia',
    education: 'Educação',
    leisure: 'Lazer',
    taxes_fees: 'Impostos e taxas',
    yield: 'Rendimentos',
    investments: 'Investimentos',
    internal_transfer: 'Transferência interna',
    bill_payment: 'Pagamento de fatura',
    reserve: 'Reserva / caixinha',
    opening_balance: 'Saldo inicial',
    other: 'Outros',
};

const PLUGGY_OPENING_LABEL = 'Saldo inicial (anterior ao histórico)';

/**
 * Saldo de abertura (categoria `opening_balance`): é o que já havia antes do histórico, não dinheiro
 * entrando hoje. Em cofrinho/caixinha é o próprio saldo. Descrição editada à mão é respeitada.
 */
export function openingBalanceTitle(description: string, accountKind: string | undefined): string {
    if (description !== PLUGGY_OPENING_LABEL) return description;
    return accountKind === 'savings' ? 'Saldo da caixinha' : 'Saldo anterior ao histórico';
}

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
