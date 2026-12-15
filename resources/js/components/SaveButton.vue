<script setup lang="ts">
import LoadingSpinner from './LoadingSpinner.vue';
defineProps<{ form: { processing: boolean; wasSuccessful: boolean }; label: string; pending?: string }>();
</script>
<template>
    <button
        type="submit"
        :disabled="form.processing || form.wasSuccessful"
        :aria-busy="(form.processing && !form.wasSuccessful) || undefined"
        class="btn btn-action save-button"
    >
        <span aria-live="polite" class="grid place-items-center">
            <Transition name="state">
                <span v-if="form.wasSuccessful" key="saved" class="flex items-center gap-2">
                    <svg
                        width="20"
                        height="20"
                        viewBox="0 0 20 20"
                        aria-hidden="true"
                        class="success-mark"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="2"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                    >
                        <path d="m4 10 4 4 8-9" />
                    </svg>
                    Salvo
                </span>
                <span v-else-if="form.processing" key="saving" class="flex items-center gap-2"
                    ><LoadingSpinner />{{ pending ?? 'Salvando…' }}</span
                >
                <span v-else key="idle">{{ label }}</span>
            </Transition>
        </span>
    </button>
</template>
<style scoped>
.save-button:disabled {
    opacity: 1;
}
.save-button > span > span {
    grid-area: 1/1;
}
.state-enter-active,
.state-leave-active {
    transition:
        opacity var(--dur-fast),
        transform var(--dur-fast) var(--ease-out);
}
.state-enter-from {
    opacity: 0;
    transform: translateY(5px);
}
.state-leave-to {
    opacity: 0;
    transform: translateY(-5px);
}
</style>
