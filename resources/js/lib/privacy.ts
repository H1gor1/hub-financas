// Modo privacidade (botão de olho): troca valores em dinheiro por "R$ •••••".
// Fica salvo no navegador para não reaparecer ao trocar de página ou recarregar.
import { ref, watch } from 'vue';

const STORAGE_KEY = 'patrimonio-hide-values';

export const valuesHidden = ref(typeof localStorage !== 'undefined' && localStorage.getItem(STORAGE_KEY) === '1');

watch(valuesHidden, (hidden) => {
    if (typeof localStorage !== 'undefined') localStorage.setItem(STORAGE_KEY, hidden ? '1' : '0');
});

export const MASKED_MONEY = 'R$ •••••';

/** Aplica a máscara a um valor já formatado em reais. */
export function money(formatted: string): string {
    return valuesHidden.value ? MASKED_MONEY : formatted;
}
