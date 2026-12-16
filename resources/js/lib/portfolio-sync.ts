import { router } from '@inertiajs/vue3';
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { notify } from './toast';

interface Run {
    id: number;
    status: 'running' | 'succeeded' | 'failed';
}
export interface SyncStatus {
    quotes:
        | (Run & {
              saved: number;
              failed: number;
              notice: string | null;
              progress: { current: number; total: number; asset: string } | null;
          })
        | null;
    okx: (Run & { changed: number; skipped: boolean; pending: number }) | null;
}

export function usePortfolioSync(initial: SyncStatus) {
    const status = ref(initial);
    const queued = ref(false);
    const okxQueued = ref(false);
    const message = ref('');
    const stopped = ref(false);
    const running = computed(() => !stopped.value && (queued.value || status.value.quotes?.status === 'running'));
    const syncing = computed(() => !stopped.value && (okxQueued.value || status.value.okx?.status === 'running'));
    let timer: ReturnType<typeof setTimeout>;
    const controller = new AbortController();
    let deadline = 0;

    function schedule() {
        clearTimeout(timer);
        if (!running.value && !syncing.value) return;
        timer = setTimeout(poll, 1200);
    }

    async function poll() {
        try {
            const response = await fetch('/portfolio/status', { cache: 'no-store', signal: controller.signal });
            if (!response.ok) throw new Error();
            const next: SyncStatus = await response.json();
            if (controller.signal.aborted) return;
            const { quotes, okx } = next;
            const finished =
                running.value &&
                quotes &&
                (!queued.value || quotes.id !== status.value.quotes?.id) &&
                quotes.status !== 'running';
            const synced =
                syncing.value &&
                okx &&
                (!okxQueued.value || okx.id !== status.value.okx?.id) &&
                okx.status !== 'running';
            if (quotes && quotes.id !== status.value.quotes?.id) queued.value = false;
            if (okx && okx.id !== status.value.okx?.id) okxQueued.value = false;
            status.value = next;
            if (finished && quotes) {
                const summary =
                    quotes.status === 'failed'
                        ? 'Falha ao atualizar cotações'
                        : quotes.notice
                          ? quotes.notice + (quotes.saved ? ` · ${quotes.saved} ativos atualizados` : '')
                          : quotes.failed
                            ? `Atualização parcial · ${quotes.saved} ativos atualizados · ${quotes.failed} falhas`
                            : quotes.saved
                              ? `Cotações atualizadas · ${quotes.saved} ${quotes.saved === 1 ? 'ativo' : 'ativos'}`
                              : 'Nenhuma cotação nova';
                message.value = summary;
                notify(
                    summary,
                    quotes.status === 'failed'
                        ? 'error'
                        : quotes.notice || quotes.failed || !quotes.saved
                          ? 'info'
                          : 'success',
                );
            }
            if (synced && okx) reportOkx(okx);
            if (finished || synced) reloadPortfolio();
            if (!running.value && !syncing.value) return;
            if (Date.now() < deadline) schedule();
            else stop();
        } catch {
            if (controller.signal.aborted) return;
            if (Date.now() < deadline) schedule();
            else stop();
        }
    }

    function reportOkx(okx: NonNullable<SyncStatus['okx']>) {
        if (okx.status === 'failed') notify('Falha ao sincronizar a OKX', 'error');
        else if (okx.skipped) notify('OKX não configurada', 'info');
        else notify(`OKX sincronizada · ${okx.changed} alterações`);
    }

    function reloadPortfolio() {
        router.flushAll();
        router.reload({ only: ['summary', 'holdings', 'prices', 'quote_budget'] });
    }

    function stop() {
        stopped.value = true;
        queued.value = false;
        okxQueued.value = false;
        message.value = 'Não foi possível acompanhar a execução. Reabra a carteira para conferir.';
    }
    function track() {
        stopped.value = false;
        deadline = Date.now() + 5 * 60_000;
        schedule();
    }
    onMounted(track);
    onBeforeUnmount(() => {
        clearTimeout(timer);
        controller.abort();
    });
    function requested() {
        message.value = '';
        queued.value = true;
        track();
    }
    function requestedOkx(previousId: number | undefined) {
        message.value = '';
        const okx = status.value.okx;
        okxQueued.value = !okx || okx.id === previousId;
        if (!okxQueued.value && okx && okx.status !== 'running') {
            reportOkx(okx);
            reloadPortfolio();
        } else {
            notify('Sincronização da OKX solicitada', 'info');
        }
        track();
    }
    return { status, running, syncing, queued, okxQueued, message, requested, requestedOkx };
}
