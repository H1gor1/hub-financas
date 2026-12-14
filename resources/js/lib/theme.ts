// Tema claro/escuro (docs/design.md §1). O <script> em resources/views/app.html aplica o tema
// antes da primeira pintura; aqui ficam a troca manual e o acompanhamento do sistema.
import { ref } from 'vue';

const STORAGE_KEY = 'patrimonio-theme';
type Theme = 'light' | 'dark';

const current = () => (document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light') as Theme;

export const theme = ref<Theme>(typeof document === 'undefined' ? 'light' : current());

function apply(next: Theme) {
    document.documentElement.dataset.theme = next;
    theme.value = next;
}

export function toggleTheme() {
    const next = theme.value === 'dark' ? 'light' : 'dark';
    localStorage.setItem(STORAGE_KEY, next);
    apply(next);
}

/** Sem escolha manual, segue o sistema mesmo com a página aberta. */
export function followSystemTheme() {
    matchMedia('(prefers-color-scheme: dark)').addEventListener('change', (event) => {
        if (localStorage.getItem(STORAGE_KEY) === null) apply(event.matches ? 'dark' : 'light');
    });
}
