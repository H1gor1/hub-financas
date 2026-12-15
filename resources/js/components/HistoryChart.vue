<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { axis, coordinates, periods, tooltip, type Period, type Point } from '@/lib/chart';
import { valuesHidden } from '@/lib/privacy';
const props = defineProps<{ points: Point[] }>();
const period = defineModel<Period>({ required: true });
const data = computed(() => coordinates(props.points));
const labels = computed(() => axis(props.points));
const line = computed(() => data.value.map(({ x, y }, i) => (i === 0 ? `M${x} ${y}` : `L${x} ${y}`)).join(' '));
const last = computed(() => data.value.at(-1));
const cursor = ref<number | null>(null);
const selected = computed(() => (cursor.value == null ? null : data.value[cursor.value]));
watch([period, valuesHidden], () => (cursor.value = null));
function inspect(event: PointerEvent) {
    if (valuesHidden.value) return;
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const x = ((event.clientX - box.left) * 640) / box.width;
    cursor.value = data.value.reduce(
        (nearest, p, i) => (Math.abs(p.x - x) < Math.abs(data.value[nearest].x - x) ? i : nearest),
        0,
    );
}
function step(delta: number) {
    cursor.value = Math.max(0, Math.min(data.value.length - 1, (cursor.value ?? data.value.length - 1) + delta));
}
</script>
<template>
    <section class="history" aria-label="Evolução do patrimônio">
        <div
            class="periods segments snap-strip"
            :style="{ '--count': Object.keys(periods).length, '--index': Object.keys(periods).indexOf(period) }"
            role="group"
            aria-label="Período do gráfico"
        >
            <span class="selection" aria-hidden="true"><span :key="period" /></span>
            <button v-for="(_, key) in periods" :key="key" :aria-pressed="key === period" @click="period = key">
                {{ key }}
            </button>
        </div>
        <div
            v-if="!valuesHidden && last"
            class="plot"
            role="slider"
            tabindex="0"
            aria-label="Histórico do patrimônio"
            aria-valuemin="1"
            :aria-valuemax="data.length"
            :aria-valuenow="(cursor ?? data.length - 1) + 1"
            :aria-valuetext="tooltip(selected ?? last)"
            @pointermove="inspect"
            @pointerdown="inspect"
            @pointerleave="cursor = null"
            @focus="cursor = data.length - 1"
            @blur="cursor = null"
            @keydown.left.prevent="step(-1)"
            @keydown.right.prevent="step(1)"
            @keydown.home.prevent="cursor = 0"
            @keydown.end.prevent="cursor = data.length - 1"
            @keydown.esc="cursor = null"
        >
            <svg viewBox="0 0 640 200" preserveAspectRatio="none" class="size-full" aria-hidden="true">
                <defs>
                    <linearGradient id="wealth-fill" x1="0" x2="0" y1="0" y2="1">
                        <stop stop-color="var(--chart-top)" stop-opacity=".52" />
                        <stop offset="1" stop-color="var(--chart-bottom)" stop-opacity=".01" />
                    </linearGradient>
                </defs>
                <path
                    v-for="y in [18, 73, 128, 183]"
                    :key="y"
                    :d="`M0 ${y}H640`"
                    stroke="var(--chart-grid)"
                    stroke-dasharray="3 5"
                    vector-effect="non-scaling-stroke"
                />
                <path :d="line + ' V200 H14 Z'" fill="url(#wealth-fill)" v-if="data.length > 1" />
                <path
                    :d="line"
                    fill="none"
                    stroke="var(--chart-line)"
                    stroke-linejoin="round"
                    stroke-linecap="round"
                    stroke-width="3"
                    vector-effect="non-scaling-stroke"
                />
                <path
                    v-if="selected"
                    :d="`M${selected.x} 0V200`"
                    stroke="white"
                    stroke-dasharray="4 5"
                    vector-effect="non-scaling-stroke"
                />
            </svg>
            <span class="dot" :style="{ top: last.y / 2 + '%', left: last.x / 6.4 + '%' }" />
            <output
                v-if="selected"
                class="tip"
                :style="{
                    left: `clamp(0px, calc(${selected.x / 6.4}% - 105px), 100% - 230px)`,
                    top: selected.y < 90 ? '65%' : '0',
                }"
                >{{ tooltip(selected) }}</output
            >
        </div>
        <div v-else class="plot grid place-items-center text-center text-sm text-hero-muted">
            {{ valuesHidden ? 'Gráfico oculto no modo privado' : 'Registre uma transação para acompanhar a evolução.' }}
        </div>
        <div class="axis">
            <template v-if="!valuesHidden"><span v-for="(label, i) in labels" :key="i">{{ label }}</span></template>
        </div>
    </section>
</template>
<style scoped>
.history {
    min-width: 0;
}
.periods,
.axis {
    display: flex;
    justify-content: space-between;
}
.periods {
    max-width: 370px;
    margin-left: auto;
    --selected-bg: var(--hero-control);
}
.periods button {
    height: 44px;
    padding: 0 4px;
    border-radius: 99px;
    font-size: 14px;
    font-weight: 510;
    color: var(--hero-nav);
}
.periods button[aria-pressed='true'] {
    color: white;
}
.plot {
    position: relative;
    height: 198px;
    margin: 25px 8px 0;
    touch-action: pan-y;
    cursor: crosshair;
}
.axis {
    margin: 12px 8px 0;
    color: var(--chart-axis);
    font-size: 13px;
    min-height: 20px;
    text-transform: capitalize;
}
.dot {
    position: absolute;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--chart-point);
    box-shadow: 0 0 0 8px var(--chart-halo);
    transform: translate(-50%, -50%);
}
.tip {
    position: absolute;
    background: white;
    color: black;
    border-radius: 12px;
    font-size: 14px;
    padding: 9px 13px;
    pointer-events: none;
    max-width: 230px;
}
@media (max-width: 800px) {
    .periods {
        justify-content: space-between;
        gap: 0;
    }
    .periods button {
        padding: 0 4px;
    }
    .plot {
        height: 155px;
    }
    .axis {
        font-size: 12px;
    }
}
</style>
