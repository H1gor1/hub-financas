<script setup lang="ts">
import { places } from '@/lib/motion';
import { valuesHidden } from '@/lib/privacy';

defineProps<{ text: string; splitCents?: boolean }>();
</script>

<template>
    <span aria-live="polite" aria-atomic="true" class="tabular-nums">
        <span v-if="valuesHidden">{{ text }}</span>
        <template v-else>
            <span class="sr-only">{{ text }}</span>
            <span aria-hidden="true"
                ><span
                    v-for="{ char, place, digit } in places(text)"
                    :key="place"
                    :class="{ 'text-hero-cents': splitCents && place <= 3 }"
                    ><span v-if="digit" class="wheel"
                        ><Transition name="roll"><span :key="char">{{ char }}</span></Transition></span
                    ><template v-else>{{ char }}</template></span
                ></span
            >
        </template>
    </span>
</template>

<style scoped>
.wheel {
    display: inline-grid;
    overflow: clip;
    vertical-align: baseline;
}
.wheel > span {
    grid-area: 1/1;
}
.roll-enter-active,
.roll-leave-active {
    transition:
        transform var(--dur-base) var(--ease-out),
        opacity var(--dur-base);
}
.roll-enter-from {
    transform: translateY(100%);
    opacity: 0;
}
.roll-leave-to {
    transform: translateY(-100%);
    opacity: 0;
}
</style>
