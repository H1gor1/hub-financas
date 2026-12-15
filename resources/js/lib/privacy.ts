// Modo privacidade (botão de olho): oculta montantes e quantidades.
// Fica salvo no navegador para não reaparecer ao trocar de página ou recarregar.
import { ref, watch } from 'vue';

const STORAGE_KEY = 'patrimonio-hide-values';

export const valuesHidden = ref(typeof localStorage !== 'undefined' && localStorage.getItem(STORAGE_KEY) === '1');

watch(valuesHidden, (hidden) => {
    if (typeof localStorage !== 'undefined') localStorage.setItem(STORAGE_KEY, hidden ? '1' : '0');
});

export const MASKED_QUANTITY = '•••••';
export const MASKED_MONEY = `R$ ${MASKED_QUANTITY}`;

/** Aplica a máscara a um valor já formatado em reais. */
export function money(formatted: string): string {
    return valuesHidden.value ? MASKED_MONEY : formatted;
}

/** Aplica a máscara respeitando moedas diferentes de BRL. */
export function moneyForCurrency(formatted: string, currency = 'BRL'): string {
    if (!valuesHidden.value) return formatted;
    const code = currency.toUpperCase();
    return code === 'BRL' ? MASKED_MONEY : `${code} ${MASKED_QUANTITY}`;
}
