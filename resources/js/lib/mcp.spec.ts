import { describe, expect, it } from 'vite-plus/test';
import { claudeCommand, clientJson, tokenDate, tokenStatus, tools, type McpToken } from './mcp';

const token = (patch: Partial<McpToken> = {}): McpToken => ({
    id: 1,
    name: 'Notebook',
    prefix: 'pmcp_abc123',
    expires_at: null,
    revoked_at: null,
    created_at: '2026-12-17T10:00:00Z',
    ...patch,
});

describe('mcp', () => {
    const now = Date.parse('2026-12-17T12:00:00Z');

    it('diz se o token está ativo, expirado ou revogado', () => {
        expect(tokenStatus(token(), now)).toBe('active');
        expect(tokenStatus(token({ expires_at: '2027-01-01T00:00:00Z' }), now)).toBe('active');
        expect(tokenStatus(token({ expires_at: '2026-12-17T11:59:00Z' }), now)).toBe('expired');
        expect(
            tokenStatus(token({ revoked_at: '2026-12-17T11:00:00Z', expires_at: '2026-12-01T00:00:00Z' }), now),
        ).toBe('revoked');
    });

    it('mostra a data no fuso de São Paulo', () => {
        expect(tokenDate('2026-12-18T00:16:00Z')).toBe('17/12/2026');
        expect(tokenDate(null)).toBe('');
    });

    it('monta o comando do Claude Code com o token ou o marcador', () => {
        const url = 'https://patrimonio.example/mcp';
        expect(claudeCommand(url)).toBe(
            'claude mcp add --transport http --scope user patrimonio https://patrimonio.example/mcp --header "Authorization: Bearer SEU_TOKEN"',
        );
        expect(claudeCommand(url, 'pmcp_x')).toContain('Bearer pmcp_x"');
    });

    it('gera o JSON com url e headers', () => {
        expect(JSON.parse(clientJson('https://p.example/mcp', 'pmcp_x'))).toEqual({
            mcpServers: {
                patrimonio: {
                    type: 'http',
                    url: 'https://p.example/mcp',
                    headers: { Authorization: 'Bearer pmcp_x' },
                },
            },
        });
    });

    it('lista as sete ferramentas do servidor', () => {
        expect(tools.map((tool) => tool.name)).toEqual([
            'portfolio_summary',
            'portfolio_holdings',
            'recent_transactions',
            'recent_quotes',
            'asset_detail',
            'recent_news',
            'system_status',
        ]);
    });
});
