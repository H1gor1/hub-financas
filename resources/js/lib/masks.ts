// Máscaras de entrada pt-BR: dinheiro (centavos à direita, estilo app de banco),
// decimal livre (quantidade / fator com separador de milhares e até N casas) e códigos em maiúsculas.

const MINUS = '−';
const MAX_MONEY_DIGITS = 14; // até 999.999.999.999,99

const CURRENCY_PREFIXES: Record<string, string> = {
    BRL: 'R$',
    USD: 'US$',
    EUR: '€',
    GBP: '£',
};

export function moneyPrefix(currency = 'BRL'): string {
    const code = currency.trim().toUpperCase() || 'BRL';
    return CURRENCY_PREFIXES[code] ?? code;
}

function groupThousands(digits: string): string {
    return digits.replace(/\B(?=(\d{3})+(?!\d))/g, '.');
}

function centsToCanonical(cents: bigint, negative: boolean): string {
    const abs = cents < 0n ? -cents : cents;
    const whole = (abs / 100n).toString();
    const frac = (abs % 100n).toString().padStart(2, '0');
    const sign = negative && abs > 0n ? '-' : '';
    return `${sign}${whole}.${frac}`;
}

function parseCanonicalCents(value: string): { cents: bigint; negative: boolean } | null {
    const trimmed = value.trim().replace(/−/g, '-');
    if (trimmed === '') return null;
    const match = /^([+-])?(\d+)(?:\.(\d+))?$/.exec(trimmed);
    if (!match) return null;
    const negative = match[1] === '-';
    const whole = BigInt(match[2]);
    const rawFrac = match[3] ?? '';
    const padded = rawFrac.slice(0, 2).padEnd(2, '0');
    const cents = whole * 100n + BigInt(padded);
    return { cents, negative: negative && cents > 0n };
}

/** Formata valor canônico ("1234.56", "-50.25", "0.00") para exibição ("R$ 1.234,56"). */
export function formatMoneyDisplay(canonical: string, currency = 'BRL', forceNegative = false): string {
    const parsed = parseCanonicalCents(canonical);
    const prefix = moneyPrefix(currency);
    if (!parsed) {
        return forceNegative ? `${MINUS}${prefix} 0,00` : '';
    }
    const negative = (parsed.negative || forceNegative) && (parsed.cents > 0n || forceNegative);
    const whole = groupThousands((parsed.cents / 100n).toString());
    const frac = (parsed.cents % 100n).toString().padStart(2, '0');
    return `${negative ? MINUS : ''}${prefix} ${whole},${frac}`;
}

/**
 * Converte texto colado ("1234,56", "1.234,56", "R$ 1.234,56", "1234,5", "1234", "1234.56", "-50,25")
 * para valor canônico com 2 casas decimais ("1234.56").
 */
export function parseMoneyPaste(raw: string, allowNegative = false): string {
    const cleaned = raw.trim().replace(/−/g, '-');
    if (!cleaned) return '';

    const negative = allowNegative && cleaned.includes('-');
    // Remove símbolos de moeda, espaços e sinais, deixando só dígitos, ponto e vírgula.
    const body = cleaned.replace(/[^0-9.,]/g, '');
    if (!body) return '';

    const lastComma = body.lastIndexOf(',');
    const lastDot = body.lastIndexOf('.');
    let wholeDigits = '';
    let fracDigits = '';

    if (lastComma !== -1 && (lastDot === -1 || lastComma > lastDot)) {
        // Vírgula é o separador decimal ("1.234,56" ou "1234,5").
        wholeDigits = body.slice(0, lastComma).replace(/\D/g, '');
        fracDigits = body.slice(lastComma + 1).replace(/\D/g, '');
    } else if (lastDot !== -1) {
        const afterDot = body.slice(lastDot + 1).replace(/\D/g, '');
        const dotCount = (body.match(/\./g) ?? []).length;
        // "1.234" ou "1.234.567" (milhares pt-BR) vs "1234.56" / "1234.5" (decimal en-US).
        if (dotCount === 1 && afterDot.length > 0 && afterDot.length <= 2) {
            wholeDigits = body.slice(0, lastDot).replace(/\D/g, '');
            fracDigits = afterDot;
        } else {
            wholeDigits = body.replace(/\D/g, '');
            fracDigits = '';
        }
    } else {
        wholeDigits = body.replace(/\D/g, '');
    }

    if (!wholeDigits && !fracDigits) return '';
    const trimmedWhole = (wholeDigits || '0').replace(/^0+(?=\d)/, '').slice(0, MAX_MONEY_DIGITS - 2);
    const twoFrac = fracDigits.slice(0, 2).padEnd(2, '0');
    const cents = BigInt(trimmedWhole || '0') * 100n + BigInt(twoFrac);
    return centsToCanonical(cents, negative);
}

/**
 * Processa digitação estilo app de banco (centavos à direita) a partir do valor bruto do <input>.
 * Também aceita colar/preencher um valor já formatado quando o campo estava vazio.
 */
export function applyMoneyInput(
    rawInput: string,
    previousCanonical: string,
    allowNegative = false,
): { canonical: string; pendingNegative: boolean } {
    const trimmed = rawInput.trim();
    if (!trimmed) return { canonical: '', pendingNegative: false };

    const hadNegative = previousCanonical.startsWith('-');

    // Se o usuário digitou só "-" com allowNegative, marca negativo pendente.
    if (allowNegative && (trimmed === '-' || trimmed === MINUS)) {
        return { canonical: previousCanonical.replace(/^-/, ''), pendingNegative: !hadNegative };
    }

    // Se o campo estava vazio e chegou algo com vírgula/ponto (colar ou autofill), interpreta como valor completo.
    if (previousCanonical === '' && /[,.]/.test(trimmed)) {
        const parsed = parseMoneyPaste(trimmed, allowNegative);
        return { canonical: parsed, pendingNegative: false };
    }

    let negative = hadNegative;
    if (allowNegative) {
        if (trimmed.includes('+')) {
            negative = false;
        } else {
            const minusCount = (trimmed.match(/[-−]/g) ?? []).length;
            if (hadNegative && minusCount === 0) negative = false;
            else if (!hadNegative && minusCount > 0) negative = true;
            else if (hadNegative && minusCount >= 2) negative = false;
        }
    } else {
        negative = false;
    }

    const digits = trimmed.replace(/\D/g, '');
    if (!digits) {
        return { canonical: '', pendingNegative: negative };
    }

    // Apagar a partir de "0.00" limpa o campo completamente.
    const prevParsed = parseCanonicalCents(previousCanonical);
    if (prevParsed && prevParsed.cents === 0n && digits.length < 3 && /^0+$/.test(digits)) {
        return { canonical: '', pendingNegative: false };
    }

    const limited = digits.replace(/^0+(?=\d)/, '').slice(0, MAX_MONEY_DIGITS);
    const cents = BigInt(limited || '0');
    return {
        canonical: centsToCanonical(cents, negative),
        pendingNegative: negative && cents === 0n,
    };
}

/** Aplica Backspace no valor monetário (centavos à direita). */
export function backspaceMoney(
    canonical: string,
    pendingNegative = false,
): { canonical: string; pendingNegative: boolean } {
    const parsed = parseCanonicalCents(canonical);
    if (!parsed) {
        return { canonical: '', pendingNegative: false };
    }
    if (parsed.cents === 0n) {
        return { canonical: '', pendingNegative: false };
    }
    const nextCents = parsed.cents / 10n;
    const negative = parsed.negative || pendingNegative;
    return {
        canonical: centsToCanonical(nextCents, negative),
        pendingNegative: negative && nextCents === 0n,
    };
}

/** Alterna o sinal negativo no valor monetário quando permitido. */
export function toggleMoneySign(
    canonical: string,
    pendingNegative: boolean,
): { canonical: string; pendingNegative: boolean } {
    const parsed = parseCanonicalCents(canonical);
    if (!parsed) {
        return { canonical: '', pendingNegative: !pendingNegative };
    }
    if (parsed.cents === 0n) {
        return { canonical: '0.00', pendingNegative: !pendingNegative };
    }
    return {
        canonical: centsToCanonical(parsed.cents, !parsed.negative),
        pendingNegative: false,
    };
}

/** Formata valor canônico ("1234.5678") para exibição decimal pt-BR ("1.234,5678"). */
export function formatDecimalDisplay(canonical: string, trailingComma = false): string {
    const trimmed = canonical.trim().replace(/−/g, '-');
    if (!trimmed) return '';
    const negative = trimmed.startsWith('-');
    const body = negative ? trimmed.slice(1) : trimmed;
    const [rawWhole, rawFrac] = body.split('.');
    const whole = groupThousands(rawWhole || '0');
    const sign = negative ? MINUS : '';
    if (rawFrac !== undefined) {
        return `${sign}${whole},${rawFrac}`;
    }
    return trailingComma ? `${sign}${whole},` : `${sign}${whole}`;
}

/**
 * Converte texto digitado ou colado num campo decimal pt-BR (quantidade, fator).
 * Aceita vírgula ou ponto como separador decimal e agrupa milhares na parte inteira.
 */
export function parseDecimalInput(
    rawInput: string,
    options: { maxDecimals?: number; allowNegative?: boolean } = {},
): { canonical: string; display: string } {
    const maxDecimals = options.maxDecimals ?? 8;
    const allowNegative = options.allowNegative ?? false;

    const cleaned = rawInput.trim().replace(/−/g, '-');
    if (!cleaned) return { canonical: '', display: '' };

    const negative = allowNegative && cleaned.startsWith('-');
    const unsigned = cleaned.replace(/[^0-9.,]/g, '');
    if (!unsigned) return { canonical: '', display: '' };

    const commaIndex = unsigned.indexOf(',');
    let rawWhole = '';
    let rawFrac = '';
    let hasDecimal = false;

    if (commaIndex !== -1) {
        hasDecimal = true;
        rawWhole = unsigned.slice(0, commaIndex).replace(/\D/g, '');
        rawFrac = unsigned.slice(commaIndex + 1).replace(/\D/g, '');
    } else {
        const dotCount = (unsigned.match(/\./g) ?? []).length;
        if (dotCount === 1) {
            const dotIndex = unsigned.indexOf('.');
            const beforeDot = unsigned.slice(0, dotIndex);
            const afterDot = unsigned.slice(dotIndex + 1);
            // Distingue milhar pt-BR ("1.000", "12.345") de decimal digitado com ponto ("0.001", "1.5", "2.50").
            const looksLikeThousands = /^[1-9]\d{0,2}$/.test(beforeDot) && afterDot.length === 3;
            if (looksLikeThousands) {
                rawWhole = `${beforeDot}${afterDot}`;
            } else {
                hasDecimal = true;
                rawWhole = beforeDot.replace(/\D/g, '');
                rawFrac = afterDot.replace(/\D/g, '');
            }
        } else {
            rawWhole = unsigned.replace(/\D/g, '');
        }
    }

    if (!rawWhole && !rawFrac) {
        if (hasDecimal) {
            const sign = negative ? MINUS : '';
            return { canonical: negative ? '-0' : '0', display: `${sign}0,` };
        }
        return { canonical: '', display: '' };
    }

    const whole = (rawWhole || '0').replace(/^0+(?=\d)/, '');
    const frac = maxDecimals > 0 ? rawFrac.slice(0, maxDecimals) : '';
    const signCanonical = negative ? '-' : '';
    const signDisplay = negative ? MINUS : '';

    if (hasDecimal && maxDecimals > 0) {
        const canonical = frac ? `${signCanonical}${whole}.${frac}` : `${signCanonical}${whole}`;
        const display = `${signDisplay}${groupThousands(whole)},${frac}`;
        return { canonical, display };
    }

    return {
        canonical: `${signCanonical}${whole}`,
        display: `${signDisplay}${groupThousands(whole)}`,
    };
}

/** Normaliza ticker (ex.: " itsa4 " → "ITSA4") durante a digitação. */
export function formatTickerMask(raw: string, maxLength = 40): string {
    return raw.toUpperCase().replace(/\s+/g, '').slice(0, maxLength);
}

/** Normaliza códigos de moeda/país (somente letras maiúsculas, ex.: "brl" → "BRL", "br" → "BR"). */
export function formatAlphaCodeMask(raw: string, maxLength: number): string {
    return raw
        .toUpperCase()
        .replace(/[^A-Z]/g, '')
        .slice(0, maxLength);
}
