<script setup lang="ts">
import { computed } from "vue";

export interface SegmentedOption {
  value: string;
  label: string;
}

const props = withDefaults(
  defineProps<{
    options: SegmentedOption[];
    modelValue: string;
    height?: number;
    dimValues?: string[];
    width?: string;
  }>(),
  { height: 36, dimValues: () => [], width: undefined },
);

const emit = defineEmits<{ "update:modelValue": [value: string] }>();

const cellRadius = computed(() => `${(props.height - 6) / 2}px`);
</script>

<template>
  <div
    class="segmented"
    :style="{ height: `${height}px`, width }"
    role="tablist"
  >
    <button
      v-for="option in options"
      :key="option.value"
      type="button"
      role="tab"
      class="seg-cell"
      :class="{
        selected: option.value === modelValue,
        dim: dimValues.includes(option.value) && option.value !== modelValue,
      }"
      :style="{ borderRadius: cellRadius }"
      :aria-selected="option.value === modelValue"
      @click="emit('update:modelValue', option.value)"
    >
      {{ option.label }}
    </button>
  </div>
</template>

<style scoped>
.segmented {
  display: inline-flex;
  align-items: stretch;
  gap: 2px;
  padding: 3px;
  border-radius: 999px;
  background: var(--accent-soft);
  min-width: 0;
}

.seg-cell {
  flex: 1;
  border: none;
  background: transparent;
  color: var(--text-soft);
  font-size: 13px;
  padding: 0 14px;
  cursor: pointer;
  white-space: nowrap;
  transition:
    background-color 160ms ease-out,
    color 160ms ease-out;
}

.seg-cell:hover {
  color: var(--text);
}

.seg-cell.selected {
  background: var(--surface);
  color: var(--text);
  font-weight: 500;
  box-shadow: 0 1px 5px rgba(0, 0, 0, 0.1);
}

[data-theme="dark"] .seg-cell.selected {
  box-shadow: none;
}

.seg-cell.dim {
  color: var(--muted);
}
</style>
