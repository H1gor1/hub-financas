import { assetClassGroups, assetClasses } from './labels';

export interface Institution {
    id: number;
    name: string;
    kind: string;
    country: string;
    notes: string | null;
}

export interface Account {
    id: number;
    institution_id: number;
    name: string;
    currency: string;
    kind: string;
    notes: string | null;
    origin?: string;
    /** Visível, mas fora do patrimônio (ex.: dinheiro guardado para outra pessoa). */
    excluded_from_net_worth?: boolean;
}

export interface AccountWithBalance extends Account {
    balance: string | null;
}

export interface InstitutionGroup {
    institution: Institution;
    accounts: AccountWithBalance[];
}

export interface AccountsSummary {
    brlTotal: string;
    totalCount: number;
    brlCount: number;
    otherCurrencyCount: number;
    otherCurrencyWithBalanceCount: number;
    /** Contas fora do patrimônio: aparecem na lista, mas não somam no total. */
    excludedCount: number;
    excludedTotal: string;
}

export interface Asset {
    id: number;
    symbol: string;
    name: string;
    class: string;
    currency: string;
    sector: string | null;
    is_financial: boolean;
    price_source: string;
    ledger_error: string | null;
    logo_url?: string | null;
    last_price?: string | null;
    price_on?: string | null;
}

export interface AssetGroup {
    key: string;
    label: string;
    assets: Asset[];
}

const ptBR = new Intl.Collator('pt-BR', { sensitivity: 'base' });
const CLASS_ORDER = Object.keys(assetClasses);

function parseScaled(value: string): { sign: bigint; whole: string; frac: string } | null {
    const trimmed = value.trim();
    const match = /^([+-])?(\d+)(?:\.(\d+))?$/.exec(trimmed);
    if (!match) return null;
    const sign = match[1] === '-' ? -1n : 1n;
    return { sign, whole: match[2], frac: match[3] ?? '' };
}

/** Soma strings decimais sem converter para ponto flutuante. */
export function sumDecimals(values: string[]): string {
    const parsed = values.map(parseScaled).filter((item): item is NonNullable<typeof item> => item !== null);
    if (!parsed.length) return '0';

    const scale = parsed.reduce((max, item) => Math.max(max, item.frac.length), 0);
    let total = 0n;
    for (const item of parsed) {
        const digits = `${item.whole}${item.frac.padEnd(scale, '0')}`;
        total += item.sign * BigInt(digits);
    }

    if (total === 0n) return '0';
    const negative = total < 0n;
    const abs = (negative ? -total : total).toString();
    if (scale === 0) return `${negative ? '-' : ''}${abs}`;

    const padded = abs.padStart(scale + 1, '0');
    const whole = padded.slice(0, -scale);
    const frac = padded.slice(-scale).replace(/0+$/, '');
    return `${negative ? '-' : ''}${frac ? `${whole}.${frac}` : whole}`;
}

/** Um ativo dentro de uma conta (ex.: BTC na OKX Pay), avaliado pela última cotação. */
export interface AccountHolding {
    account_id: number;
    asset_id: number;
    symbol: string;
    name: string;
    class: string;
    logo_url: string | null;
    quantity: string;
    market_value: string | null;
}

/**
 * Saldo exibido por conta: o dinheiro mais o valor de mercado das moedas da carteira cripto em reais.
 * Carteira só com cripto (ex.: OKX Pay) passa a ter saldo em vez de "Sem saldo". Corretora fica só
 * com o dinheiro (ações são investimento, não saldo) e conta em outra moeda não recebe valor em reais.
 */
export function withHoldings(
    balances: Record<string, string>,
    holdings: AccountHolding[],
    accounts: Account[],
): Record<string, string> {
    const wallets = new Set(
        accounts
            .filter((account) => account.kind === 'crypto' && account.currency.toUpperCase() === 'BRL')
            .map((account) => account.id),
    );
    const merged: Record<string, string> = { ...balances };
    for (const holding of holdings) {
        if (holding.market_value === null || !wallets.has(holding.account_id)) continue;
        const key = String(holding.account_id);
        merged[key] = sumDecimals([merged[key] ?? '0', holding.market_value]);
    }
    return merged;
}

/** Carteira cripto cujo saldo de moedas o usuário informa (a conta da API da OKX é da sincronização). */
export function takesReportedCoins(account: Account): boolean {
    return account.kind === 'crypto' && account.origin !== 'import_okx';
}

/** Conta onde o saldo de moedas é informado à mão (carteira cripto sem integração). */
export function defaultAccountKind(institutionKind: string | undefined): string {
    return institutionKind === 'exchange' || institutionKind === 'wallet' ? 'crypto' : 'checking';
}

export function groupAccountsByInstitution(
    institutions: Institution[],
    accounts: Account[],
    balances: Record<string, string>,
): { groups: InstitutionGroup[]; orphans: AccountWithBalance[] } {
    const byInstitution = new Map<number, AccountWithBalance[]>();
    for (const institution of institutions) {
        byInstitution.set(institution.id, []);
    }

    const orphans: AccountWithBalance[] = [];
    for (const account of accounts) {
        const balance = Object.hasOwn(balances, String(account.id)) ? balances[String(account.id)] : null;
        const entry: AccountWithBalance = { ...account, balance };
        const bucket = byInstitution.get(account.institution_id);
        if (bucket) {
            bucket.push(entry);
        } else {
            orphans.push(entry);
        }
    }

    const groups = [...institutions]
        .sort((a, b) => ptBR.compare(a.name, b.name))
        .map((institution) => ({
            institution,
            accounts: (byInstitution.get(institution.id) ?? []).sort((a, b) => ptBR.compare(a.name, b.name)),
        }));

    orphans.sort((a, b) => ptBR.compare(a.name, b.name));
    return { groups, orphans };
}

export function summarizeAccounts(accounts: Account[], balances: Record<string, string>): AccountsSummary {
    const brlValues: string[] = [];
    let brlCount = 0;
    let otherCurrencyCount = 0;
    let otherCurrencyWithBalanceCount = 0;
    const excludedValues: string[] = [];

    for (const account of accounts) {
        const hasBalance = Object.hasOwn(balances, String(account.id));
        if (account.excluded_from_net_worth) {
            if (hasBalance && account.currency.toUpperCase() === 'BRL')
                excludedValues.push(balances[String(account.id)]);
            continue;
        }
        if (account.currency.toUpperCase() === 'BRL') {
            brlCount += 1;
            if (hasBalance) brlValues.push(balances[String(account.id)]);
        } else {
            otherCurrencyCount += 1;
            if (hasBalance) otherCurrencyWithBalanceCount += 1;
        }
    }

    return {
        brlTotal: sumDecimals(brlValues),
        totalCount: accounts.length,
        brlCount,
        otherCurrencyCount,
        otherCurrencyWithBalanceCount,
        excludedCount: accounts.filter((account) => account.excluded_from_net_worth).length,
        excludedTotal: sumDecimals(excludedValues),
    };
}

function fold(text: string): string {
    return text
        .normalize('NFD')
        .replace(/\p{Diacritic}/gu, '')
        .toLowerCase();
}

export function filterAssets(assets: Asset[], query: string): Asset[] {
    const term = fold(query.trim());
    if (!term) return assets;
    return assets.filter((asset) => {
        const haystack = [
            asset.symbol,
            asset.name,
            asset.sector ?? '',
            asset.currency,
            assetClasses[asset.class] ?? asset.class,
            assetClassGroups[asset.class] ?? '',
        ].join(' ');
        return fold(haystack).includes(term);
    });
}

export function groupAssetsByClass(assets: Asset[]): AssetGroup[] {
    const buckets = new Map<string, Asset[]>();
    for (const asset of assets) {
        const list = buckets.get(asset.class);
        if (list) list.push(asset);
        else buckets.set(asset.class, [asset]);
    }

    const keys = [...buckets.keys()].sort((a, b) => {
        const ia = CLASS_ORDER.indexOf(a);
        const ib = CLASS_ORDER.indexOf(b);
        if (ia === -1 && ib === -1) return ptBR.compare(a, b);
        if (ia === -1) return 1;
        if (ib === -1) return -1;
        return ia - ib;
    });

    return keys.map((key) => ({
        key,
        label: assetClassGroups[key] ?? assetClasses[key] ?? key,
        assets: (buckets.get(key) ?? []).sort((a, b) => ptBR.compare(a.symbol, b.symbol)),
    }));
}

/** Retorna só os campos alterados entre original e rascunho (preserva locked_fields no backend). */
export function diffFields<T extends Record<string, unknown>>(original: T, draft: T): Partial<T> {
    const changes: Partial<T> = {};
    for (const key of Object.keys(draft) as Array<keyof T>) {
        if (original[key] !== draft[key]) {
            changes[key] = draft[key];
        }
    }
    return changes;
}
