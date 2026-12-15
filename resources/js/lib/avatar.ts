export type GenericAssetIcon = 'fixed_income' | 'cdi_box';

export type AvatarMode =
    | { kind: 'logo'; src: string; alt: string }
    | { kind: 'icon'; icon: GenericAssetIcon }
    | { kind: 'initials'; name: string };

export interface AvatarInput {
    name: string;
    logoUrl?: string | null;
    assetClass?: string | null;
    alt?: string;
    failed?: boolean;
}

const genericClassIcons: Record<string, GenericAssetIcon> = {
    fixed_income: 'fixed_income',
    cdi_box: 'cdi_box',
};

/**
 * Resolve como o avatar do ativo deve ser exibido:
 * 1. Renda fixa e caixinha CDI usam sempre ícone genérico por classe (nunca logo externa).
 * 2. Se houver URL local (`/assets/...`) e a imagem não falhou, renderiza `<img>`.
 * 3. Caso contrário, cai nas iniciais com cor estável.
 */
export function resolveAvatar(input: AvatarInput): AvatarMode {
    const icon = input.assetClass ? genericClassIcons[input.assetClass] : undefined;
    if (icon) {
        return { kind: 'icon', icon };
    }

    const src = input.logoUrl?.trim();
    if (!input.failed && src && isLocalPath(src)) {
        const alt = input.alt?.trim() || `Logo de ${input.name}`;
        return { kind: 'logo', src, alt };
    }

    return { kind: 'initials', name: input.name };
}

function isLocalPath(url: string): boolean {
    return url.startsWith('/') && !url.startsWith('//');
}
