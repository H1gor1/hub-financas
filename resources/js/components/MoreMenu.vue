<script setup lang="ts">
import { Link } from '@inertiajs/vue3';
import { ref } from 'vue';
import PanelDialog from './PanelDialog.vue';

const links = [
    { href: '/accounts', label: 'Contas e instituições' },
    { href: '/connections', label: 'Conexões' },
    { href: '/assets', label: 'Ativos' },
    { href: '/statements/imports', label: 'Importar extratos e faturas' },
    { href: '/imports', label: 'Importar planilhas da B3' },
    { href: '/imports/review', label: 'Revisar importações' },
];
const open = ref(false);
</script>
<template>
    <button class="more" type="button" aria-label="Mais opções" aria-haspopup="dialog" @click="open = true">
        <svg width="24" height="24" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
            <circle v-for="x in [5, 12, 19]" :key="x" :cx="x" cy="12" r="2" />
        </svg>
    </button>
    <PanelDialog v-if="open" title="Mais opções" @close="open = false">
        <nav aria-label="Mais opções">
            <Link
                prefetch
                :cache-for="3000"
                v-for="item in links"
                :key="item.href"
                :href="item.href"
                class="row flex items-center justify-between py-4 font-medium"
                @click="open = false"
                >{{ item.label }}<span aria-hidden="true">→</span></Link
            >
        </nav>
    </PanelDialog>
</template>
