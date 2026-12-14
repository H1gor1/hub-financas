<script setup lang="ts">
defineProps<{
    error: {
        status: number;
        message: string;
    };
}>();
</script>

<template>
    <div class="flex min-h-screen items-center justify-center px-6">
        <main class="flex items-center gap-4 text-secondary">
            <span class="border-r border-divider pr-4 text-lg font-[600] text-ink">
                {{ error.status }}
            </span>
            <p class="text-sm">{{ error.message }}</p>
        </main>
    </div>
</template>
