<script setup lang="ts">
defineProps<{
  title: string;
  hint?: string;
}>();
</script>

<template>
  <section class="section">
    <div class="section-head">
      <div>
        <h2>{{ title }}</h2>
        <p v-if="hint" class="hint">{{ hint }}</p>
      </div>
      <div class="actions">
        <slot name="actions" />
      </div>
    </div>
    <slot />
  </section>
</template>
