<script setup lang="ts">
import LoadingSpinner from './LoadingSpinner.vue';

defineProps<{ label: string; description?: string; busy?: boolean }>();
const on = defineModel<boolean>({ required: true });
</script>
<template>
    <button
        type="button"
        role="switch"
        :aria-checked="on"
        :aria-busy="busy || undefined"
        :disabled="busy"
        class="flex min-h-12 w-full items-center gap-4 rounded-xl px-1 py-2 text-left transition-[background-color,transform] duration-[160ms] hover:bg-row-hover active:scale-[0.99] disabled:cursor-progress motion-reduce:transform-none"
        @click="on = !on"
    >
        <span class="min-w-0 flex-1">
            <strong class="block text-[15px] font-semibold tracking-[-0.2px]">{{ label }}</strong>
            <small v-if="description" class="mt-0.5 block text-[13px] leading-snug text-secondary">
                {{ description }}
            </small>
        </span>
        <span
            class="relative inline-flex h-[30px] w-[50px] shrink-0 items-center rounded-full transition-colors duration-[200ms]"
            :class="on ? 'bg-positive' : 'bg-field-border'"
            aria-hidden="true"
        >
            <span
                class="grid size-[24px] place-items-center rounded-full bg-white text-secondary shadow-sm transition-transform duration-[200ms] motion-reduce:transition-none"
                :class="on ? 'translate-x-[23px]' : 'translate-x-[3px]'"
            >
                <LoadingSpinner v-if="busy" :size="14" />
            </span>
        </span>
    </button>
</template>
