<script setup lang="ts">
import { nextTick, ref, watch } from 'vue';

import { formatDecimalDisplay, parseDecimalInput } from '@/lib/masks';

const props = withDefaults(
    defineProps<{
        modelValue: string;
        maxDecimals?: number;
        allowNegative?: boolean;
        required?: boolean;
        disabled?: boolean;
        placeholder?: string;
        ariaInvalid?: boolean;
        ariaLabel?: string;
        id?: string;
        name?: string;
    }>(),
    {
        maxDecimals: 8,
        allowNegative: false,
        required: false,
        disabled: false,
        placeholder: '0',
        ariaInvalid: false,
    },
);

const emit = defineEmits<{ 'update:modelValue': [value: string] }>();

const inputRef = ref<HTMLInputElement>();
const display = ref(formatDecimalDisplay(props.modelValue));

watch(
    () => props.modelValue,
    (value) => {
        const currentCanonical = parseDecimalInput(display.value, {
            maxDecimals: props.maxDecimals,
            allowNegative: props.allowNegative,
        }).canonical;
        if (value !== currentCanonical) {
            display.value = formatDecimalDisplay(value);
        }
    },
);

function handleRaw(raw: string, el: HTMLInputElement) {
    const parsed = parseDecimalInput(raw, {
        maxDecimals: props.maxDecimals,
        allowNegative: props.allowNegative,
    });
    display.value = parsed.display;
    emit('update:modelValue', parsed.canonical);
    void nextTick(() => {
        if (el.value !== parsed.display) el.value = parsed.display;
    });
}

function onInput(event: Event) {
    const el = event.target as HTMLInputElement;
    handleRaw(el.value, el);
}

function onPaste(event: ClipboardEvent) {
    const pasted = event.clipboardData?.getData('text') ?? '';
    if (!pasted) return;
    event.preventDefault();
    handleRaw(pasted, event.target as HTMLInputElement);
}
</script>

<template>
    <input
        :id="id"
        ref="inputRef"
        :name="name"
        type="text"
        :value="display"
        inputmode="decimal"
        :placeholder="placeholder"
        :required="required"
        :disabled="disabled"
        :aria-invalid="ariaInvalid || undefined"
        :aria-label="ariaLabel"
        autocomplete="off"
        class="field tabular-nums"
        @input="onInput"
        @paste="onPaste"
    />
</template>
