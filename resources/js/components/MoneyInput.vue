<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue';

import {
    applyMoneyInput,
    backspaceMoney,
    formatMoneyDisplay,
    moneyPrefix,
    parseMoneyPaste,
    toggleMoneySign,
} from '@/lib/masks';

const props = withDefaults(
    defineProps<{
        modelValue: string;
        currency?: string;
        allowNegative?: boolean;
        masked?: boolean;
        required?: boolean;
        disabled?: boolean;
        placeholder?: string;
        ariaInvalid?: boolean;
        ariaLabel?: string;
        id?: string;
        name?: string;
    }>(),
    {
        currency: 'BRL',
        allowNegative: false,
        masked: false,
        required: false,
        disabled: false,
        ariaInvalid: false,
    },
);

const emit = defineEmits<{ 'update:modelValue': [value: string] }>();

const inputRef = ref<HTMLInputElement>();
const pendingNegative = ref(false);

watch(
    () => props.allowNegative,
    (allowed) => {
        if (!allowed) {
            pendingNegative.value = false;
            if (props.modelValue.startsWith('-')) {
                emit('update:modelValue', props.modelValue.slice(1));
            }
        }
    },
);

watch(
    () => props.modelValue,
    (value) => {
        if (value === '') pendingNegative.value = false;
    },
);

const displayValue = computed(() => formatMoneyDisplay(props.modelValue, props.currency, pendingNegative.value));

const computedPlaceholder = computed(() => props.placeholder ?? `${moneyPrefix(props.currency)} 0,00`);

const inputMode = computed(() => (props.allowNegative ? 'decimal' : 'numeric'));

function syncDom(el: HTMLInputElement | undefined) {
    void nextTick(() => {
        if (!el) return;
        const formatted = displayValue.value;
        if (el.value !== formatted) el.value = formatted;
        const end = formatted.length;
        try {
            el.setSelectionRange(end, end);
        } catch {
            // Inputs type="password" ou sem suporte a selectionRange ignoram.
        }
    });
}

function updateState(next: { canonical: string; pendingNegative: boolean }, el?: HTMLInputElement) {
    pendingNegative.value = next.pendingNegative;
    emit('update:modelValue', next.canonical);
    syncDom(el ?? inputRef.value);
}

function onKeydown(event: KeyboardEvent) {
    const el = event.target as HTMLInputElement;
    if (props.allowNegative && event.key === '-') {
        event.preventDefault();
        updateState(toggleMoneySign(props.modelValue, pendingNegative.value), el);
        return;
    }
    if (props.allowNegative && event.key === '+') {
        event.preventDefault();
        updateState({ canonical: props.modelValue.replace(/^-/, ''), pendingNegative: false }, el);
        return;
    }
    if (event.key === 'Backspace') {
        const allSelected = el.selectionStart === 0 && el.selectionEnd === el.value.length && el.value.length > 0;
        event.preventDefault();
        if (allSelected) {
            updateState({ canonical: '', pendingNegative: false }, el);
        } else {
            updateState(backspaceMoney(props.modelValue, pendingNegative.value), el);
        }
    }
}

function onInput(event: Event) {
    const el = event.target as HTMLInputElement;
    const raw = el.value;
    const prev = pendingNegative.value && !props.modelValue ? '-0.00' : props.modelValue;
    const next = applyMoneyInput(raw, prev, props.allowNegative);
    updateState(next, el);
}

function onPaste(event: ClipboardEvent) {
    const pasted = event.clipboardData?.getData('text') ?? '';
    if (!pasted) return;
    event.preventDefault();
    const canonical = parseMoneyPaste(pasted, props.allowNegative);
    updateState({ canonical, pendingNegative: false }, event.target as HTMLInputElement);
}
</script>

<template>
    <input
        :id="id"
        ref="inputRef"
        :name="name"
        :type="masked ? 'password' : 'text'"
        :value="displayValue"
        :inputmode="inputMode"
        :placeholder="computedPlaceholder"
        :required="required"
        :disabled="disabled"
        :aria-invalid="ariaInvalid || undefined"
        :aria-label="ariaLabel"
        autocomplete="off"
        class="field tabular-nums"
        @keydown="onKeydown"
        @input="onInput"
        @paste="onPaste"
    />
</template>
