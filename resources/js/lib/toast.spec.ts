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

    it('evita duplicar mensagens idênticas e limita a pilha', () => {
        notify('Salvo');
        notify('Salvo');
        expect(toasts.value).toHaveLength(1);

        notify('Um');
        notify('Dois');
        notify('Três');
        expect(toasts.value.map((t) => t.message)).toEqual(['Um', 'Dois', 'Três']);
    });
});
