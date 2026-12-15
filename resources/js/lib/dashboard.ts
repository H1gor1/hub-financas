import { investmentKinds, transactionKinds } from './labels';

export interface Holding {
    asset_id: number;
    symbol: string;
    name: string;
    class: string;
    logo_url: string | null;
    accounts: string;
    quantity: string;
    avg_price: string;
    total_cost: string;
    last_price: string | null;
    price_on: string | null;
    market_value: string | null;
    result: string | null;
    result_pct: string | null;
}
export interface AssetOption {
    id: number;
    symbol: string;
    name?: string;
    class?: string;
    logo_url?: string | null;
}
export interface Options {
    accounts: { id: number; name: string }[];
    assets: AssetOption[];
    today: string;
}
export interface Entry {
    id: number;
    account_id: number;
    asset_id: number | null;
    kind: string;
    trade_date: string;
    quantity: string | null;
    unit_price: string | null;
    gross_amount: string | null;
    fees: string;
    ratio: string | null;
    notes: string | null;
    origin: string;
}

export type Prices = Record<number, string[]>;

export function transactionLabels(entry: Pick<Entry, 'kind' | 'asset_id' | 'notes'>, account: string, symbol?: string) {
    const kinds = entry.asset_id == null ? transactionKinds : investmentKinds;
    const category = kinds[entry.kind];
    const description = entry.notes?.trim();
    const title = description || (symbol ? `${category} · ${symbol}` : category);
    const subtitle = description && description !== category ? `${category} · ${account}` : account;
    return { category, title, subtitle };
}

export function relativeDate(date: string, today: string) {
    const days = (Date.parse(today) - Date.parse(date)) / 86400000;
    if (days === 0) return 'Hoje';
    if (days === 1) return 'Ontem';
    return new Intl.DateTimeFormat('pt-BR', {
        day: '2-digit',
        month: 'short',
        year: date.slice(0, 4) !== today.slice(0, 4) ? 'numeric' : undefined,
        timeZone: 'UTC',
    }).format(new Date(date));
}

export function amount(entry: Entry): number | null {
    const { kind, gross_amount, quantity, unit_price, fees } = entry;
    if (kind === 'buy' || kind === 'sell') {
        const gross =
            quantity != null && unit_price != null
                ? Number(quantity) * Number(unit_price)
                : gross_amount == null
                  ? null
                  : Number(gross_amount);
        if (gross == null) return null;
        return (kind === 'buy' ? -gross : gross) - Number(fees);
    }
    if (gross_amount == null) return null;
    return ['withdrawal', 'transfer_out', 'fee'].includes(kind)
        ? -Math.abs(Number(gross_amount))
        : Number(gross_amount);
}

export function change(prices: string[]) {
    if (prices.length < 2) return null;
    const previous = Number(prices.at(-2));
    return previous > 0 ? String(Number(prices.at(-1)) / previous - 1) : null;
}
