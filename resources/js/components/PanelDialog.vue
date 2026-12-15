<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue';
defineProps<{ title: string }>();
const emit = defineEmits<{ close: [] }>();
const dialog = ref<HTMLDialogElement>();
onMounted(() => dialog.value?.showModal());
onBeforeUnmount(() => dialog.value?.close());
</script>
<template>
    <dialog ref="dialog" :aria-label="title" class="panel" @close="emit('close')" @click.self="dialog?.close()">
        <div class="p-[30px] max-[380px]:p-5">
            <div class="mb-6 flex items-center justify-between gap-3">
                <h2 class="section-title mb-0">{{ title }}</h2>
                <button type="button" class="close" aria-label="Fechar" @click="dialog?.close()">
                    <svg
                        width="18"
                        height="18"
                        viewBox="0 0 20 20"
                        stroke="currentColor"
                        stroke-width="1.8"
                        aria-hidden="true"
                    >
                        <path d="m4 4 12 12M16 4 4 16" />
                    </svg>
                </button>
            </div>
            <slot />
        </div>
    </dialog>
</template>
