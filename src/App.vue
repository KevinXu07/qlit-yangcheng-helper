<script setup lang="ts">
import { computed, onMounted, onUnmounted, watch } from "vue";
import {
  NAlert,
  NButton,
  NConfigProvider,
  NDialogProvider,
  NMessageProvider,
  NSpin,
  darkTheme,
  dateZhCN,
  zhCN,
  type GlobalThemeOverrides,
} from "naive-ui";

import AppShell from "./layouts/AppShell.vue";
import { bindBackendEvents } from "./api/events";
import { useAiStore } from "./stores/ai";
import { useAppStore } from "./stores/app";
import { useAuthStore } from "./stores/auth";
import { useLogsStore } from "./stores/logs";
import { useRecordsStore } from "./stores/records";

const app = useAppStore();
const auth = useAuthStore();
const ai = useAiStore();
const logs = useLogsStore();
const records = useRecordsStore();

const theme = computed(() => (app.resolvedTheme === "dark" ? darkTheme : null));

const themeOverrides = computed<GlobalThemeOverrides>(() => ({
  common: {
    primaryColor: "#2456d6",
    primaryColorHover: "#3b6ae8",
    primaryColorPressed: "#1e49b8",
    primaryColorSuppl: "#2456d6",
    borderRadius: "8px",
    borderRadiusSmall: "6px",
    fontSize: "13px",
    fontSizeMedium: "13px",
    fontFamily:
      'Inter, "SF Pro Text", "PingFang SC", "Microsoft YaHei", "Noto Sans SC", system-ui, sans-serif',
  },
  Button: {
    fontWeight: "500",
  },
  Input: {
    placeholderColor: app.resolvedTheme === "dark" ? "#8b93a1" : "#7c828d",
  },
  InternalSelection: {
    placeholderColor: app.resolvedTheme === "dark" ? "#8b93a1" : "#7c828d",
  },
}));

watch(
  () => app.resolvedTheme,
  (value) => {
    document.documentElement.dataset.theme = value;
  },
  { immediate: true },
);

let dispose: (() => void) | null = null;

onMounted(async () => {
  await app.load();
  if (!app.boot) return;
  auth.hydrate();
  auth.hydrateMigration();
  ai.hydrate();
  await logs.load();
  await records.hydrate().catch(() => undefined);
  if (app.boot.session.stored) {
    // 已有凭据时后台加载学期信息；失败只记录日志，不阻塞界面。
    void auth.loadSnapshot().catch(() => undefined);
  }
  dispose = await bindBackendEvents({
    onLog: (event) => logs.add(event),
    onTask: (event) => records.applyTask(event),
    onFillPreview: (event) => records.enqueuePreview(event),
    onFillResult: (summary) => {
      records.setSummary(summary);
      void auth.loadSnapshot().catch(() => undefined);
    },
    onUpdateProgress: (event) => app.setUpdateProgress(event),
  });
});

onUnmounted(() => {
  dispose?.();
});

async function retry(): Promise<void> {
  await app.load();
  if (app.boot) {
    auth.hydrate();
    ai.hydrate();
  }
}
</script>

<template>
  <n-config-provider
    :theme="theme"
    :theme-overrides="themeOverrides"
    :locale="zhCN"
    :date-locale="dateZhCN"
  >
    <n-message-provider>
      <n-dialog-provider>
        <AppShell v-if="app.boot" />
        <div v-else-if="app.loading" class="boot">
          <n-spin size="large" />
          <span>正在启动…</span>
        </div>
        <div v-else class="boot-error">
          <div class="box">
            <h2>应用初始化失败</h2>
            <p class="muted">{{ app.loadError?.message ?? "未知错误" }}</p>
            <n-alert v-if="app.loadError?.detail" type="default" class="detail">
              {{ app.loadError.detail }}
            </n-alert>
            <n-button type="primary" class="mt-16" @click="retry">重试</n-button>
          </div>
        </div>
      </n-dialog-provider>
    </n-message-provider>
  </n-config-provider>
</template>

<style>
.boot-error {
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 32px;
}

.boot-error .box {
  max-width: 520px;
  width: 100%;
}

.boot-error h2 {
  font-size: 17px;
  font-weight: 600;
  margin-bottom: 8px;
}

.detail {
  margin-top: 12px;
}
</style>
