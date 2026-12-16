import { describe, expect, it } from 'vite-plus/test';
import { duration, firecrawlHealth, jobLabel, newsDate, type NewsRun } from './news';

const run = (firecrawl: NewsRun['firecrawl']): NewsRun => ({
    id: 1,
    status: 'succeeded',
    started_at: '2026-12-16T10:00:00Z',
    finished_at: '2026-12-16T10:00:04Z',
    firecrawl,
    created: 0,
    failures: 0,
    notice: null,
});

describe('news', () => {
    it('prefere a data de publicação e cai para a da coleta', () => {
        expect(newsDate({ published_at: '2026-12-15T12:00:00Z', fetched_at: '2026-12-16T10:00:00Z' })).toBe(
            'Publicada em 15/12/2026',
        );
        expect(newsDate({ published_at: null, fetched_at: '2026-12-16T10:00:00Z' })).toBe('Coletada em 16/12/2026');
    });

    it('dá nome aos jobs e mede a duração', () => {
        expect(jobLabel('sync_news')).toBe('Notícias (Firecrawl)');
        expect(jobLabel('algo_novo')).toBe('algo novo');
        expect(duration('2026-12-16T10:00:00Z', '2026-12-16T10:00:04Z')).toBe('4 s');
        expect(duration('2026-12-16T10:00:00Z', '2026-12-16T10:03:00Z')).toBe('3 min');
        expect(duration('2026-12-16T10:00:00Z', null)).toBe('em andamento');
    });

    it('resume a saúde do notebook pela última rodada', () => {
        expect(firecrawlHealth(false, run('online'))).toBe('disabled');
        expect(firecrawlHealth(true, null)).toBe('unknown');
        expect(firecrawlHealth(true, run('offline'))).toBe('offline');
        expect(firecrawlHealth(true, run('online'))).toBe('online');
    });
});
