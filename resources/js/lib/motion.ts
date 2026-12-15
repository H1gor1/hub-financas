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

export function dismissSheet(distance: number, velocity: number, height: number) {
    return distance > Math.min(height * 0.32, 150) || (distance > 32 && velocity > 0.65);
}

export function dragOffset(distance: number) {
    return distance < 0 ? -Math.min(Math.sqrt(-distance) * 2, 32) : distance;
}
