// Tokens do MCP e os textos prontos para conectar os clientes.

export interface McpToken {
    id: number;
    name: string;
    prefix: string;
    expires_at: string | null;
    revoked_at: string | null;
    created_at: string | null;
}

export type TokenStatus = 'active' | 'expired' | 'revoked';

export const PLACEHOLDER = 'SEU_TOKEN';
export const SERVER_NAME = 'patrimonio';

export function tokenStatus(token: McpToken, now = Date.now()): TokenStatus {
    if (token.revoked_at) return 'revoked';
    if (token.expires_at && Date.parse(token.expires_at) <= now) return 'expired';
    return 'active';
}

const day = new Intl.DateTimeFormat('pt-BR', { dateStyle: 'short', timeZone: 'America/Sao_Paulo' });

/** Data no fuso de São Paulo (o servidor grava em UTC; 22h de um dia já é o dia seguinte em UTC). */
export function tokenDate(iso: string | null | undefined): string {
    return iso ? day.format(new Date(iso)) : '';
}

export const statusLabels: Record<TokenStatus, string> = {
    active: 'Ativo',
    expired: 'Expirado',
    revoked: 'Revogado',
};

/** Comando do Claude Code (`claude mcp add`): opções antes do nome, URL por último. */
export function claudeCommand(url: string, token = PLACEHOLDER): string {
    return `claude mcp add --transport http --scope user ${SERVER_NAME} ${url} --header "Authorization: Bearer ${token}"`;
}

/** Bloco `mcpServers` com `url` e `headers` (`.mcp.json` do Claude Code e clientes parecidos). */
export function clientJson(url: string, token = PLACEHOLDER): string {
    const server = { type: 'http', url, headers: { Authorization: `Bearer ${token}` } };
    return JSON.stringify({ mcpServers: { [SERVER_NAME]: server } }, null, 2);
}

export const validityOptions = [
    { days: null, label: 'Sem validade' },
    { days: 30, label: '30 dias' },
    { days: 90, label: '90 dias' },
    { days: 365, label: '1 ano' },
] as const;

export const tools = [
    {
        name: 'portfolio_summary',
        description: 'Patrimônio total, investimentos por classe, saldo por conta e resultado.',
    },
    {
        name: 'portfolio_holdings',
        description: 'Posições por ativo: quantidade, preço médio, custo, cotação e resultado.',
    },
    { name: 'recent_transactions', description: 'Lançamentos por período, conta e ativo (até 100 por página).' },
    { name: 'recent_quotes', description: 'Cotações recentes em reais, com data e fonte.' },
    { name: 'asset_detail', description: 'Histórico de preços, lançamentos e notícias de um ativo.' },
    { name: 'recent_news', description: 'Notícias e comunicados de RI dos ativos em carteira.' },
    { name: 'system_status', description: 'Última execução de cada rotina e cota dos provedores.' },
] as const;
