import { describe, expect, it } from 'vite-plus/test';

import { activeHref, navigation, portalLinks } from './navigation';

describe('activeHref', () => {
    it('marca a Visão geral só na raiz', () => {
        expect(activeHref('/')).toBe('/');
        expect(activeHref('/portfolio')).toBe('/portfolio');
    });

    it('escolhe o item mais específico entre caminhos aninhados', () => {
        expect(activeHref('/statements/imports')).toBe('/statements/imports');
        expect(activeHref('/statements/12')).toBe('/statements');
        expect(activeHref('/imports/review?batch=3')).toBe('/imports/review');
        expect(activeHref('/imports/42')).toBe('/imports');
    });

    it('ignora query string e caminhos fora do menu', () => {
        expect(activeHref('/transactions?page=2')).toBe('/transactions');
        expect(activeHref('/desconhecido')).toBeNull();
    });
});

describe('navigation', () => {
    it('reúne as páginas principais e as antigas "Mais opções" sem repetir destino', () => {
        const hrefs = navigation.flatMap((group) => group.items.map((item) => item.href));
        expect(new Set(hrefs).size).toBe(hrefs.length);
        for (const href of [
            '/',
            '/portfolio',
            '/transactions',
            '/accounts',
            '/connections',
            '/imports/review',
            '/news',
            '/integrations/mcp',
            '/status',
        ]) {
            expect(hrefs).toContain(href);
        }
    });
});

describe('portalLinks', () => {
    it('monta sair e segurança a partir do portal do Authelia', () => {
        expect(portalLinks('https://auth.example.test')).toEqual({
            logout: 'https://auth.example.test/logout',
            security: 'https://auth.example.test/settings/two-factor-authentication',
        });
        expect(portalLinks(null)).toBeNull();
    });
});
