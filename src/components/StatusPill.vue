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
  <span class="status-text" :data-tone="tone">{{ text }}</span>
</template>

<style scoped>
.status-text {
  color: var(--muted);
  white-space: nowrap;
}

.status-text[data-tone="ok"] {
  color: var(--text);
  font-weight: 500;
}

.status-text[data-tone="warn"] {
  color: var(--warn);
}

.status-text[data-tone="err"] {
  color: var(--err);
}
</style>
