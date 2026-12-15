import { describe, expect, it } from 'vite-plus/test';
import { resolveAvatar } from './avatar';

describe('AssetAvatar fallback e seleção por classe', () => {
    it('usa logo local com alt acessível quando disponível', () => {
        expect(
            resolveAvatar({
                name: 'PETR4',
                logoUrl: '/assets/12/logo?v=abcdef123456',
                assetClass: 'stock',
            }),
        ).toEqual({
            kind: 'logo',
            src: '/assets/12/logo?v=abcdef123456',
            alt: 'Logo de PETR4',
        });
    });

    it('permite sobrescrever o texto alternativo da logo', () => {
        expect(
            resolveAvatar({
                name: 'PETR4',
                logoUrl: '/assets/12/logo',
                alt: 'Logo da Petrobras',
            }),
        ).toEqual({
            kind: 'logo',
            src: '/assets/12/logo',
            alt: 'Logo da Petrobras',
        });
    });

    it('cai para iniciais quando a imagem falha ou falta URL', () => {
        expect(
            resolveAvatar({
                name: 'ITUB4',
                logoUrl: '/assets/7/logo',
                failed: true,
            }),
        ).toEqual({ kind: 'initials', name: 'ITUB4' });

        expect(resolveAvatar({ name: 'ITUB4', logoUrl: null })).toEqual({ kind: 'initials', name: 'ITUB4' });
        expect(resolveAvatar({ name: 'ITUB4', logoUrl: '   ' })).toEqual({ kind: 'initials', name: 'ITUB4' });
    });

    it('recusa URLs externas ou protocol-relative para proteger privacidade e CSP', () => {
        expect(
            resolveAvatar({
                name: 'BTC',
                logoUrl: 'https://coin-images.coingecko.com/coins/images/1/large/bitcoin.png',
                assetClass: 'crypto',
            }),
        ).toEqual({ kind: 'initials', name: 'BTC' });

        expect(
            resolveAvatar({
                name: 'PETR4',
                logoUrl: '//icons.brapi.dev/icons/PETR4.svg',
                assetClass: 'stock',
            }),
        ).toEqual({ kind: 'initials', name: 'PETR4' });
    });

    it('usa ícone genérico local para renda fixa e caixinha CDI mesmo se houver logoUrl', () => {
        expect(
            resolveAvatar({
                name: 'TESOURO SELIC 2029',
                logoUrl: '/assets/99/logo',
                assetClass: 'fixed_income',
            }),
        ).toEqual({ kind: 'icon', icon: 'fixed_income' });

        expect(
            resolveAvatar({
                name: 'Caixinha CDI',
                logoUrl: '/assets/100/logo',
                assetClass: 'cdi_box',
            }),
        ).toEqual({ kind: 'icon', icon: 'cdi_box' });
    });
});
