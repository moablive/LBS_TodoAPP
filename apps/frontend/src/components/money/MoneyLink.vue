<script setup lang="ts">
import { computed } from 'vue';
import { useRoute, useRouter } from '@/composables/money/useMoneyNav';

const props = defineProps<{ to: string; exactActiveClass?: string; activeClass?: string }>();
const route = useRoute();
const router = useRouter();

const targetPath = computed(() => props.to.split('?')[0]);
const exact = computed(() => route.path === targetPath.value);
const active = computed(() => exact.value || (targetPath.value !== '/' && route.path.startsWith(targetPath.value + '/')));
</script>

<template>
  <a
    :href="'#' + to"
    :class="[exact ? exactActiveClass : '', active ? activeClass : '']"
    @click.prevent="router.push(to)"
  >
    <slot />
  </a>
</template>
