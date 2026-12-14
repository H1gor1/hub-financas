// Formatação pt-BR. Valores chegam do backend como string decimal ("1234.50"), nunca number,
// para não perder centavos; o Intl aceita string e formata sem converter para float.

const MINUS = '−'; // sinal de menos tipográfico (−), mais legível que o hífen

type Decimal = string;

function tidy(text: string): string {
    // O Intl usa espaço não separável depois de "R$" e hífen como menos...
    return text.replace(/ /g, ' ').replace(/-/g, MINUS);
}

const brl = new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'BRL' });
const brlSigned = new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'BRL', signDisplay: 'exceptZero' });

function percent(digits: number, signed: boolean): Intl.NumberFormat {
    return new Intl.NumberFormat('pt-BR', {
        style: 'percent',
        minimumFractionDigits: digits,
        maximumFractionDigits: digits,
        signDisplay: signed ? 'exceptZero' : 'auto',
    });
}

/** "1234.5" → "R$ 1.234,50" */
export function formatBRL(value: Decimal): string {
    return tidy(brl.format(value as unknown as number));
}

/** Fração → percentual: "0.123" → "12,3%" */
export function formatPct(value: Decimal, digits = 1): string {
    return tidy(percent(digits, false).format(value as unknown as number));
}

/** Variação com sinal explícito: "-0.05" → "−5,0%"; em dinheiro, "12.5" → "+R$ 12,50". */
export function formatSigned(value: Decimal, as: 'percent' | 'money' = 'percent', digits = 1): string {
    const formatter = as === 'money' ? brlSigned : percent(digits, true);
    return tidy(formatter.format(value as unknown as number));
}

/** "2026-03-02" (ou ISO com hora) → "02/03/2026", lendo só a parte da data. */
export function formatDate(iso: string | null | undefined): string {
    if (!iso) return '';
    const [year, month, day] = iso.slice(0, 10).split('-');
    return `${day}/${month}/${year}`;
}

const quantity = new Intl.NumberFormat('pt-BR', { maximumFractionDigits: 10 });

/** Quantidade sem zeros à direita: "50.0000000000" → "50"; "1234.5" → "1.234,5". */
export function formatQuantity(value: Decimal): string {
    return tidy(quantity.format(value as unknown as number));
}
