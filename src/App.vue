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

const themeOverrides = computed<GlobalThemeOverrides>(() => {
  const dark = app.resolvedTheme === "dark";
  return {
    common: {
      primaryColor: dark ? "#f2efe9" : "#242220",
      primaryColorHover: dark ? "#ffffff" : "#393633",
      primaryColorPressed: dark ? "#dcd8d1" : "#171514",
      primaryColorSuppl: dark ? "#f2efe9" : "#242220",
      infoColor: "#8f602d",
      borderRadius: "10px",
      borderRadiusSmall: "6px",
      fontSize: "13px",
      fontSizeMedium: "13px",
      fontFamily:
        '"Noto Sans SC", "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", system-ui, -apple-system, sans-serif',
    },
    Button: {
      fontWeight: "500",
      textColorPrimary: dark ? "#1d1b19" : "#f5f4f1",
    },
    Input: {
      placeholderColor: dark ? "#8a857e" : "#9a958c",
    },
    InternalSelection: {
      placeholderColor: dark ? "#8a857e" : "#9a958c",
    },
    Dialog: {
      borderRadius: "16px",
    },
    Card: {
      borderRadius: "17px",
    },
  };
});

watch(
  () => app.resolvedTheme,
  (value) => {
    document.documentElement.dataset.theme = value;
  },
  { immediate: true },
);

let dispose: (() => void) | null = null;
let started = false;

async function start(): Promise<void> {
  if (started) return;
  started = true;
  // 先绑定事件再拉历史数据，缩小日志/任务事件的丢失窗口。
  // 重试时若已绑定则不重复绑定，避免同一事件被处理多次（如日志重复）。
  if (!dispose) {
    try {
      dispose = await bindBackendEvents({
        onLog: (event) => logs.add(event),
        onTask: (event) => {
      if (event.kind === "capture") {
        auth.applyCaptureTask(event);
      }
      records.applyTask(event);
    },
        onFillPreview: (event) => records.enqueuePreview(event),
        onFillResult: (summary) => {
          records.setSummary(summary);
          void auth.loadSnapshot().catch(() => undefined);
        },
        onUpdateProgress: (event) => app.setUpdateProgress(event),
        onCaptureResult: (result) => auth.applyCaptureResult(result),
      });
    } catch {
      // 事件绑定失败只影响实时推送，历史数据仍可拉取；下次重试再尝试绑定。
      dispose = null;
    }
  }

  await app.load();
  if (!app.boot) {
    started = false;
    return;
  }
  auth.hydrate();
  auth.hydrateMigration();
  ai.hydrate();
  await logs.load();
  await records.hydrate().catch(() => undefined);
  if (app.boot.session.stored) {
    // 已有凭据时后台加载学期信息；失败只记录日志，不阻塞界面。
    void auth.loadSnapshot().catch(() => undefined);
  }
}

onMounted(() => {
  void start();
});

onUnmounted(() => {
  dispose?.();
});

async function retry(): Promise<void> {
  await start();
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
