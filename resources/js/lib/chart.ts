import { formatBRL, formatDate } from './format';
import { money } from './privacy';

export interface Point {
    date: string;
    value: string;
    estimated: boolean;
}
export const periods = {
    '1D': 'em 1 dia',
    '1S': 'em 1 semana',
    '1M': 'em 1 mês',
    '6M': 'em 6 meses',
    '1A': 'em 1 ano',
    Tudo: 'desde o início',
};
export type Period = keyof typeof periods;

export function windowed(history: Point[], period: Period, today: string): Point[] {
    if (!history.length) return [];
    const end = history.at(-1)!.date > today ? history.at(-1)!.date : today;
    const start = new Date(end);
    if (period === '1D' || period === '1S') start.setUTCDate(start.getUTCDate() - (period === '1D' ? 1 : 7));
    else if (period !== 'Tudo') {
        const day = start.getUTCDate();
        start.setUTCMonth(start.getUTCMonth() - { '1M': 1, '6M': 6, '1A': 12 }[period], 1);
        const last = new Date(Date.UTC(start.getUTCFullYear(), start.getUTCMonth() + 1, 0));
        start.setUTCDate(Math.min(day, last.getUTCDate()));
    }
    const from = period === 'Tudo' ? history[0].date : start.toISOString().slice(0, 10);
    const points = history.filter((p) => p.date >= from);
    const previous = history.findLast((p) => p.date < from);
    if (previous && points[0]?.date !== from) points.unshift({ ...previous, date: from });
    if (points.at(-1)!.date !== end) points.push({ ...points.at(-1)!, date: end });
    return points;
}

export function coordinates(points: Point[]) {
    const values = points.map((p) => Number(p.value));
    const low = Math.min(...values);
    const range = Math.max(...values) - low;
    const start = Date.parse(points[0]?.date);
    const duration = Date.parse(points.at(-1)?.date ?? '') - start;
    return points.map((p, i) => ({
        ...p,
        x: duration ? 14 + ((Date.parse(p.date) - start) / duration) * 612 : 626,
        y: range ? 182 - (164 * (values[i] - low)) / range : 100,
    }));
}

export function tooltip(point: Point) {
    return `${formatDate(point.date)} · ${money(formatBRL(point.value))}`;
}

export function axis(points: Point[]) {
    if (points.length < 2) return [];
    const first = Date.parse(points[0].date);
    const span = Date.parse(points.at(-1)!.date) - first;
    const days = span / 86400000;
    const count = days > 366 ? 4 : days >= 180 ? 7 : Math.min(days + 1, 6);
    const fmt = new Intl.DateTimeFormat('pt-BR', {
        timeZone: 'UTC',
        ...(days < 160
            ? { day: '2-digit', month: '2-digit' }
            : days > 366
              ? { month: 'short', year: '2-digit' }
              : { month: 'short' }),
    });
    const start = new Date(first);
    const end = new Date(first + span);
    const months = (end.getUTCFullYear() - start.getUTCFullYear()) * 12 + end.getUTCMonth() - start.getUTCMonth();
    return Array.from({ length: count }, (_, i) => {
        const fraction = i / (count - 1);
        const date =
            days < 160
                ? first + span * fraction
                : Date.UTC(start.getUTCFullYear(), start.getUTCMonth() + Math.round(months * fraction), 1);
        return fmt.format(date).replaceAll('.', '');
    });
}
