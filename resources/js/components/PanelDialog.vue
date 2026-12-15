<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue';
import { dismissSheet, dragOffset, reducedMotion } from '@/lib/motion';
defineProps<{ title: string }>();
const emit = defineEmits<{ close: [] }>();
const dialog = ref<HTMLDialogElement>();
onMounted(() => {
    const panel = dialog.value!;
    const trigger = document.activeElement;
    const source = trigger instanceof HTMLButtonElement ? trigger.getBoundingClientRect() : null;
    panel.showModal();
    if (reducedMotion()) return;
    if (source?.width) {
        const target = panel.getBoundingClientRect();
        const x = source.left + source.width / 2 - target.left - target.width / 2;
        const y = source.top + source.height / 2 - target.top - target.height / 2;
        const scale = trigger?.matches('.record')
            ? `scale(${source.width / target.width},${source.height / target.height})`
            : 'scale(.68)';
        panel.style.setProperty('--from', `translate(${x}px,${y}px) ${scale}`);
    }
    panel.classList.add('opening');
    void panel.offsetWidth;
    panel.classList.remove('opening');
});

let drag: { id: number; start: number; y: number; time: number; velocity: number } | undefined;
function start(event: PointerEvent) {
    if (!event.isPrimary || event.button !== 0 || !window.matchMedia('(max-width: 800px)').matches) return;
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    drag = { id: event.pointerId, start: event.clientY, y: event.clientY, time: event.timeStamp, velocity: 0 };
}
function move(event: PointerEvent) {
    if (!drag || event.pointerId !== drag.id) return;
    const elapsed = event.timeStamp - drag.time;
    if (elapsed > 0) drag.velocity = (event.clientY - drag.y) / elapsed;
    drag.y = event.clientY;
    drag.time = event.timeStamp;
    if (reducedMotion()) return;
    const panel = dialog.value!;
    panel.classList.add('dragging');
    panel.style.transform = `translateY(${dragOffset(drag.y - drag.start)}px)`;
}
function release(event: PointerEvent) {
    if (!drag || drag.id !== event.pointerId) return;
    const panel = dialog.value!;
    const velocity = event.timeStamp - drag.time < 80 ? drag.velocity : 0;
    const dismiss =
        event.type === 'pointerup' && dismissSheet(event.clientY - drag.start, velocity, panel.offsetHeight);
    drag = undefined;
    panel.classList.remove('dragging');
    panel.style.removeProperty('transform');
    if (dismiss) {
        panel.style.setProperty('--from', 'translateY(110%)');
        panel.close();
    }
}
onBeforeUnmount(() => dialog.value?.close());
</script>
<template>
    <Transition name="sheet">
        <dialog ref="dialog" :aria-label="title" class="panel" @close="emit('close')" @click.self="dialog?.close()">
            <div
                class="sheet-grip"
                aria-hidden="true"
                @pointerdown="start"
                @pointermove="move"
                @pointerup="release"
                @pointercancel="release"
                @lostpointercapture="release"
            ></div>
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
            </div></dialog
    ></Transition>
</template>
