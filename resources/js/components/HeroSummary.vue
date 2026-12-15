<script setup lang="ts">
import HeroAmount from './HeroAmount.vue';
import MoreMenu from './MoreMenu.vue';
import PrivacyToggle from './PrivacyToggle.vue';

defineProps<{ label: string; value: string }>();
</script>
<template>
    <div class="hero-summary">
        <section class="min-w-0">
            <div class="flex items-center gap-3 text-[20px] tracking-[-0.5px] text-hero-label max-[800px]:text-[18px]">
                {{ label }}<PrivacyToggle />
            </div>
            <HeroAmount :value="value" />
            <div class="hero-change"><slot /></div>
            <div class="mt-[43px] flex flex-wrap items-center gap-3 max-[800px]:mt-7 max-[440px]:gap-2">
                <slot name="actions" /><MoreMenu />
            </div>
        </section>
        <slot name="visual" />
    </div>
</template>
