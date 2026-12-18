// Toda a navegação do app (menu lateral no computador, gaveta no celular).

export interface NavItem {
    href: string;
    label: string;
    /** Caminho SVG em viewBox 24×24, traço de 1,8. */
    icon: string;
}

export interface NavGroup {
    title: string;
    items: NavItem[];
}

export const navigation: NavGroup[] = [
    {
        title: 'Acompanhar',
        items: [
            {
                href: '/',
                label: 'Visão geral',
                icon: 'M4 10.5 12 4l8 6.5V19a1 1 0 0 1-1 1h-4.5v-5.5h-5V20H5a1 1 0 0 1-1-1Z',
            },
            { href: '/portfolio', label: 'Investimentos', icon: 'm3.5 16.5 5.5-5.5 4 4 7.5-7.5M15 7.5h5.5V13' },
            {
                href: '/transactions',
                label: 'Transações',
                icon: 'M7.5 4v16M4 7.5 7.5 4 11 7.5M16.5 20V4M13 16.5l3.5 3.5 3.5-3.5',
            },
            {
                href: '/statements',
                label: 'Extratos',
                icon: 'M7 3.5h7l4.5 4.5v12.5H7ZM14 3.5V8h4.5M10 12.5h5.5M10 16h5.5',
            },
            { href: '/meal-cards', label: 'Cartão alimentação', icon: 'M3.5 6.5h17v11h-17ZM3.5 10.5h17M7 14.5h4' },
            {
                href: '/news',
                label: 'Notícias',
                icon: 'M5 5.5h11.5v13a1.5 1.5 0 0 0 1.5 1.5H6.5A1.5 1.5 0 0 1 5 18.5ZM16.5 9.5H20v9a1.5 1.5 0 0 1-3 0M8 9h5.5M8 12.5h5.5M8 16h3.5',
            },
        ],
    },
    {
        title: 'Organizar',
        items: [
            {
                href: '/accounts',
                label: 'Contas e instituições',
                icon: 'M12 3.5 20.5 8h-17ZM5.5 10.5v6.5M10 10.5v6.5M14 10.5v6.5M18.5 10.5v6.5M3.5 20h17',
            },
            {
                href: '/assets',
                label: 'Ativos',
                icon: 'm12 4 8.5 4.5L12 13 3.5 8.5ZM3.5 12.5 12 17l8.5-4.5M3.5 16.5 12 21l8.5-4.5',
            },
            {
                href: '/connections',
                label: 'Conexões',
                icon: 'M10 14a4 4 0 0 0 5.7 0l3-3A4 4 0 0 0 13 5.3l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1',
            },
            {
                href: '/integrations/mcp',
                label: 'MCP',
                icon: 'M9 3.5v4M15 3.5v4M6.5 7.5h11v3.5a5.5 5.5 0 0 1-11 0ZM12 16.5v4',
            },
            { href: '/status', label: 'Status', icon: 'M3.5 12.5h4l2.5-6 4 11 2.5-5h4' },
        ],
    },
    {
        title: 'Importar',
        items: [
            {
                href: '/statements/imports',
                label: 'Extratos e faturas',
                icon: 'M12 15V4M7.5 8.5 12 4l4.5 4.5M4.5 15v3.5a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2V15',
            },
            { href: '/imports', label: 'Planilhas da B3', icon: 'M4.5 4.5h15v15h-15ZM4.5 10h15M4.5 14.5h15M10 4.5v15' },
            {
                href: '/imports/review',
                label: 'Revisar importações',
                icon: 'M10 6.5h10M10 12h10M10 17.5h10M4 6.5l1.2 1.2L7.5 5.3M4 12l1.2 1.2 2.3-2.4M4 17.5l1.2 1.2 2.3-2.4',
            },
        ],
    },
];

const matches = (path: string, href: string) =>
    href === '/' ? path === '/' : path === href || path.startsWith(`${href}/`);

/** Item ativo para o caminho atual: o mais específico (`/imports/review` vence `/imports`). */
export function activeHref(url: string): string | null {
    const path = url.split(/[?#]/)[0] || '/';
    let best: string | null = null;
    for (const group of navigation) {
        for (const { href } of group.items) {
            if (matches(path, href) && (best === null || href.length > best.length)) best = href;
        }
    }
    return best;
}

export interface Profile {
    login: string;
    name: string;
    email: string | null;
}

/** Links do portal do Authelia: sair e gerenciar a verificação em duas etapas. */
export function portalLinks(portal: string | null | undefined) {
    if (!portal) return null;
    return {
        logout: `${portal}/logout`,
        security: `${portal}/settings/two-factor-authentication`,
    };
}
