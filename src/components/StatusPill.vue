<script setup lang="ts">
withDefaults(
  defineProps<{
    tone?: "idle" | "ok" | "warn" | "err";
    text: string;
  }>(),
  { tone: "idle" },
);
</script>

<template>
  <span class="status-line">
    <span class="dot" :class="tone === 'idle' ? '' : tone" />
    <span>{{ text }}</span>
  </span>
</template>
