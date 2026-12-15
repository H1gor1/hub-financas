const INITIALS_COLORS: ReadonlyArray<readonly [string, string]> = [
    ['#dddfff', '#25236d'],
    ['#d4f6ec', '#005e47'],
    ['#ffe5cd', '#8a3906'],
    ['#f9ddec', '#8d2057'],
    ['#d8ecff', '#185299'],
    ['#f5efc6', '#695817'],
];

const STOPWORDS = new Set([
    'banco',
    'corretora',
    'exchange',
    'carteira',
    'instituicao',
    'de',
    'do',
    'da',
    'dos',
    'das',
    'e',
    'em',
    'para',
    'por',
    'a',
    'o',
    'os',
    'as',
]);

function fold(word: string): string {
    return word
        .normalize('NFD')
        .replace(/\p{Diacritic}/gu, '')
        .toLowerCase();
}

function firstChar(word: string): string {
    return Array.from(word)[0] ?? '';
}

/**
 * Calcula até duas iniciais a partir das palavras significativas do nome,
 * ignorando palavras genéricas (Banco, Corretora, de, do...).
 */
export function computeInitials(name: string): string {
    const words = name
        .trim()
        .split(/[\s/·–—-]+/)
        .map((part) => part.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, ''))
        .filter(Boolean);

    if (!words.length) return '';

    const significant = words.filter((word) => !STOPWORDS.has(fold(word)));
    const source = significant.length ? significant : words;

    if (source.length >= 2) {
        return `${firstChar(source[0])}${firstChar(source[1])}`.toUpperCase();
    }
    return Array.from(source[0]).slice(0, 2).join('').toUpperCase();
}

/** Cor de fundo e texto estáveis por nome completo. */
export function initialsColor(name: string): readonly [string, string] {
    const hash = Array.from(name).reduce((sum, c) => sum + c.charCodeAt(0), 0);
    return INITIALS_COLORS[hash % INITIALS_COLORS.length];
}
