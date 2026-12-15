<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { CheckCircle2, Info, TriangleAlert } from "lucide-vue-next";

import { useStudioStore } from "../stores/studio";

/**
 * 顶部居中胶囊 Toast（对齐原版 Toaster）：success=primary 底、
 * error=#B33746 底（warning 归入 error 色）、info=卡片底深色字。
 * 3 秒自动消失，滑入滑出 240ms。
 */
const studio = useStudioStore();
const visible = ref(false);
let hideTimer: ReturnType<typeof setTimeout> | null = null;

watch(
  () => studio.toast,
  (toast) => {
    if (!toast) return;
    visible.value = true;
    if (hideTimer) clearTimeout(hideTimer);
    hideTimer = setTimeout(() => {
      visible.value = false;
    }, 3000);
  },
);

const icon = computed(() => {
  const kind = studio.toast?.kind ?? "info";
  if (kind === "success") return CheckCircle2;
  if (kind === "error" || kind === "warning") return TriangleAlert;
  return Info;
});
</script>

<template>
  <div class="toaster-wrap" :class="{ show: visible }" aria-live="polite">
    <div
      v-if="studio.toast"
      :key="studio.toast.id"
      class="toaster-capsule"
      :data-kind="studio.toast.kind"
    >
      <component :is="icon" :size="16" :stroke-width="1.8" />
      <span>{{ studio.toast.text }}</span>
    </div>
  </div>
</template>

<style scoped>
.toaster-wrap {
  position: fixed;
  top: 20px;
  left: 0;
  right: 0;
  display: flex;
  justify-content: center;
  pointer-events: none;
  z-index: 1000;
  opacity: 0;
  transform: translateY(-24px);
  transition:
    opacity 240ms ease-out,
    transform 240ms ease-out;
}

.toaster-wrap.show {
  opacity: 1;
  transform: translateY(0);
}

.toaster-capsule {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 10px 18px;
  border-radius: 999px;
  font-size: 13px;
  font-weight: 500;
  box-shadow: 0 6px 20px rgba(0, 0, 0, 0.18);
  max-width: min(560px, 86vw);
}

.toaster-capsule[data-kind="success"] {
  background: var(--accent);
  color: var(--on-accent, #fff);
}

.toaster-capsule[data-kind="error"],
.toaster-capsule[data-kind="warning"] {
  background: #b33746;
  color: #fff;
}

.toaster-capsule[data-kind="info"] {
  background: var(--text);
  color: var(--surface);
}
</style>
