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

// Deixa o check visível antes da desmontagem. Escape e o botão Fechar continuam disponíveis.
export async function showSaved() {
    if (!reducedMotion()) await new Promise<void>((resolve) => setTimeout(resolve, 220));
}

export function shake(target: EventTarget | null) {
    if (!(target instanceof HTMLElement) || reducedMotion()) return;
    target.animate?.(
        [0, -5, 4, -3, 2, 0].map((x) => ({ transform: `translateX(${x}px)` })),
        { duration: 230, easing: 'ease-out' },
    );
}
