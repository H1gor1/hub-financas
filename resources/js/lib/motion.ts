export function reducedMotion() {
    return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

// As casas mantêm a identidade quando aparece um novo milhar.
export function places(text: string) {
    return Array.from(text, (char, index) => ({
        char,
        place: text.length - index,
        digit: /[0-9]/.test(char),
    }));
}

export function staggerDelay(index: number) {
    return index < 9 ? index * 34 : null;
}
