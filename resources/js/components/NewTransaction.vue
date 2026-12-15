<script setup lang="ts">
import { ref } from 'vue';
import type { Options } from '@/lib/dashboard';
import TransactionForm from './TransactionForm.vue';
defineProps<Options>();
const open = ref(false);
</script>
<template>
    <button class="primary-action new-entry" type="button" aria-haspopup="dialog" @click="open = true">
        <svg
            width="20"
            height="20"
            viewBox="0 0 20 20"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            aria-hidden="true"
        >
            <path d="M10 3v14M3 10h14" /></svg
        >Nova transação
    </button>
    <TransactionForm v-if="open" :accounts="accounts" :assets="assets" :today="today" @close="open = false" />
</template>
