// Notícias coletadas pelo Firecrawl e rótulos da tela de Status.

export interface NewsCard {
    id: number;
    asset_id: number | null;
    kind: 'search' | 'source';
    title: string;
    url: string;
    host: string;
    summary: string;
    published_at: string | null;
    fetched_at: string;
}

export interface NewsRun {
    id: number;
    status: 'running' | 'succeeded' | 'failed';
    started_at: string;
    finished_at: string | null;
    firecrawl: 'online' | 'offline' | 'disabled' | null;
    created: number;
    failures: number;
    notice: string | null;
}

const day = new Intl.DateTimeFormat('pt-BR', { dateStyle: 'short', timeZone: 'America/Sao_Paulo' });
const moment = new Intl.DateTimeFormat('pt-BR', {
    dateStyle: 'short',
    timeStyle: 'short',
    timeZone: 'America/Sao_Paulo',
});

/** "Publicada em 15/12/2026" quando a página informa a data; senão, quando foi coletada. */
export function newsDate(card: Pick<NewsCard, 'published_at' | 'fetched_at'>): string {
    return card.published_at
        ? `Publicada em ${day.format(new Date(card.published_at))}`
        : `Coletada em ${day.format(new Date(card.fetched_at))}`;
}

export function dateTime(iso: string | null | undefined): string {
    return iso ? moment.format(new Date(iso)) : '—';
}

const jobs: Record<string, string> = {
    sync_brapi_quotes: 'Cotações B3 (brapi)',
    sync_coingecko_quotes: 'Cotações cripto (CoinGecko)',
    sync_coingecko_logos: 'Logos de cripto',
    sync_ptax_rates: 'Dólar PTAX',
    sync_okx: 'OKX',
    sync_pluggy: 'Open Finance (Pluggy)',
    sync_news: 'Notícias (Firecrawl)',
    recalculate_positions: 'Recálculo de posições',
};

export function jobLabel(job: string): string {
    return jobs[job] ?? job.replaceAll('_', ' ');
}

/** Duração legível de uma execução: "8 s", "3 min". */
export function duration(started: string, finished: string | null): string {
    if (!finished) return 'em andamento';
    const seconds = Math.max(0, Math.round((Date.parse(finished) - Date.parse(started)) / 1000));
    return seconds < 60 ? `${seconds} s` : `${Math.round(seconds / 60)} min`;
}

export type Health = 'online' | 'offline' | 'disabled' | 'unknown';

/** Estado do notebook segundo a última rodada de notícias. */
export function firecrawlHealth(configured: boolean, run: NewsRun | null): Health {
    if (!configured) return 'disabled';
    if (!run?.firecrawl || run.firecrawl === 'disabled') return 'unknown';
    return run.firecrawl;
}
