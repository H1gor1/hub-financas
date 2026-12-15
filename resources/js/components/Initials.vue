<script setup lang="ts">
import { computed } from 'vue';
const props = defineProps<{ name: string }>();
const colors = [
    ['#dddfff', '#25236d'],
    ['#d4f6ec', '#005e47'],
    ['#ffe5cd', '#8a3906'],
    ['#f9ddec', '#8d2057'],
    ['#d8ecff', '#185299'],
    ['#f5efc6', '#695817'],
];
const color = computed(
    () => colors[Array.from(props.name).reduce((sum, c) => sum + c.charCodeAt(0), 0) % colors.length],
);
</script>
<template>
    <span class="initials" aria-hidden="true" :style="{ background: color[0], color: color[1] }">{{
        name.slice(0, 2).toUpperCase()
    }}</span>
</template>
