<script setup lang="ts">
import { Link } from '@inertiajs/vue3';
import HeroSummary from '@/components/HeroSummary.vue';
import NewTransaction from '@/components/NewTransaction.vue';
import TransactionsList from '@/components/TransactionsList.vue';
import AppLayout from '@/layouts/AppLayout.vue';
import type { Entry, Options } from '@/lib/dashboard';
defineProps<Options & { transactions: Entry[]; cash: string }>();
</script>
<template>
    <AppLayout title="Transações">
        <template #summary>
            <HeroSummary label="Saldo disponível" :value="cash">
                <small>Dinheiro em {{ accounts.length === 1 ? '1 conta' : accounts.length + ' contas' }}</small>
                <template #actions><NewTransaction :accounts="accounts" :assets="assets" :today="today" /></template>
            </HeroSummary>
        </template>
        <section class="single-list">
            <div class="list-title">
                <h2 class="section-title">Transações</h2>
                <Link href="/accounts" class="btn btn-control">Ver contas</Link>
            </div>
            <TransactionsList
                :transactions="transactions"
                :accounts="accounts"
                :assets="assets"
                :today="today"
                filters
            />
            <p v-if="transactions.length === 500" class="mt-4 text-secondary">Busca nas últimas 500 transações.</p>
        </section>
    </AppLayout>
</template>
