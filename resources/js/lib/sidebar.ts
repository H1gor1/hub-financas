// Menu lateral recolhido ou não (só no computador). Fica salvo entre visitas.
import { ref } from 'vue';

const STORAGE_KEY = 'patrimonio-sidebar';

export const sidebarCollapsed = ref(
    typeof localStorage !== 'undefined' && localStorage.getItem(STORAGE_KEY) === 'collapsed',
);

export function toggleSidebar() {
    sidebarCollapsed.value = !sidebarCollapsed.value;
    localStorage.setItem(STORAGE_KEY, sidebarCollapsed.value ? 'collapsed' : 'expanded');
}
