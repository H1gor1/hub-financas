<script setup lang="ts">
import { onBeforeUnmount, ref } from 'vue';
import { notify } from '@/lib/toast';

const props = defineProps<{ label: string; value: string; multiline?: boolean; toast?: string }>();
const copied = ref(false);
const box = ref<HTMLElement>();
let timer: ReturnType<typeof setTimeout> | undefined;

async function copy() {
    try {
        await navigator.clipboard.writeText(props.value);
        copied.value = true;
        notify(props.toast ?? `${props.label} copiado`);
        clearTimeout(timer);
        timer = setTimeout(() => (copied.value = false), 2000);
    } catch {
        // Sem permissão de área de transferência (HTTP, navegador antigo): seleciona para copiar à mão.
        const selection = window.getSelection();
        if (box.value && selection) selection.selectAllChildren(box.value);
        notify('Selecionado. Copie com Ctrl+C ou o menu do celular.', 'info');
    }
}
onBeforeUnmount(() => clearTimeout(timer));
</script>
<template>
    <div class="grid gap-1.5">
        <div class="flex items-center justify-between gap-3">
            <span class="text-sm font-medium">{{ label }}</span>
            <button
                type="button"
                class="btn btn-control min-h-11 shrink-0"
                :aria-label="`Copiar ${label.toLowerCase()}`"
                @click="copy"
            >
                <svg
                    width="16"
                    height="16"
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.8"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                    aria-hidden="true"
                >
                    <path v-if="copied" d="m5 12.5 4.5 4.5L19 7.5" />
                    <path v-else d="M8.5 8.5h11v11h-11ZM15.5 8.5v-4h-11v11h4" />
                </svg>
                <span aria-live="polite">{{ copied ? 'Copiado' : 'Copiar' }}</span>
            </button>
        </div>
        <pre
            ref="box"
            class="field overflow-x-auto font-mono text-[13px] leading-relaxed"
            :class="multiline ? 'whitespace-pre' : 'whitespace-pre-wrap break-all'"
        ><code>{{ value }}</code></pre>
    </div>
</template>
