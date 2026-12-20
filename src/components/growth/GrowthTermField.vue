<script setup lang="ts">
import { computed } from "vue";
import { NButton } from "naive-ui";
import { CalendarCheck, CircleAlert } from "lucide-vue-next";

import { useAuthStore } from "../../stores/auth";
import { useGrowthStore } from "../../stores/growth";

// 写入目标学期：显示 growth_context 返回的真实学期；加载失败或未标记当前学期时给出警告并可重试。

const auth = useAuthStore();
const growth = useGrowthStore();

const label = computed(() => {
  const ctx = growth.context;
  if (growth.contextLoading) return "学期加载中…";
  if (ctx) return ctx.term_name || "（学期名称为空）";
  if (growth.contextError) return "学期信息获取失败";
  return "学期加载中…";
});

const warning = computed(() => {
  if (auth.demo || growth.contextLoading) return "";
  if (growth.contextError) return `学期信息获取失败，暂无法提交：${growth.contextError}`;
  if (growth.context && !growth.context.is_current) {
    return "未找到当前学期，暂无法提交";
  }
  return "";
});

function retry(): void {
  void growth.loadContext();
}
</script>

<template>
  <div class="growth-field">
    <span class="growth-field-label">提交学期</span>
    <div class="growth-term" :aria-busy="growth.contextLoading">
      <CalendarCheck :size="16" :stroke-width="1.7" />
      <span>{{ label }}</span>
    </div>
    <div v-if="warning" class="term-warning" role="alert">
      <CircleAlert :size="16" :stroke-width="1.8" />
      <span class="grow">{{ warning }}</span>
      <NButton size="small" :loading="growth.contextLoading" @click="retry">
        重试
      </NButton>
    </div>
  </div>
</template>

<style scoped>
.term-warning {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 10px 8px 12px;
  border-radius: 10px;
  background: var(--amber-soft);
  font-size: 13px;
  color: var(--text);
  line-height: 1.5;
}

.term-warning svg {
  color: var(--amber);
  flex-shrink: 0;
}
</style>
