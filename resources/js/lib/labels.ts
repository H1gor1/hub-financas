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

export const priceSources: Record<string, string> = {
    brapi: 'brapi',
    coingecko: 'CoinGecko',
    cdi_calc: 'Cálculo CDI',
    manual: 'Manual',
    none: 'Sem cotação',
};
