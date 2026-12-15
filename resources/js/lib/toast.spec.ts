import { afterEach, describe, expect, it, vi } from 'vite-plus/test';

import { clearToasts, dismissToast, notify, toasts } from './toast';

describe('toast', () => {
    afterEach(() => {
        clearToasts();
        vi.useRealTimers();
    });

    it('adiciona aviso, remove após o tempo e permite dispensar manualmente', () => {
        vi.useFakeTimers();
        const id = notify('Conta salva');
        expect(toasts.value).toHaveLength(1);
        expect(toasts.value[0]).toMatchObject({ id, message: 'Conta salva', tone: 'success' });

        vi.advanceTimersByTime(3500);
        expect(toasts.value).toHaveLength(0);

        const manualId = notify('Ativo excluído', 'info', 5000);
        dismissToast(manualId);
        expect(toasts.value).toHaveLength(0);
    });

    it('substitui o aviso anterior ao disparar um novo', () => {
        notify('Um');
        notify('Dois');
        expect(toasts.value.map((t) => t.message)).toEqual(['Dois']);
    });
});
