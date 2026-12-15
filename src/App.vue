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
import { toApiError } from "./api/ipc";
import { useAiStore } from "./stores/ai";
import { useAppStore } from "./stores/app";
import { useAuthStore } from "./stores/auth";
import { useLogsStore } from "./stores/logs";
import { useRecordsStore } from "./stores/records";
import { useStudioStore } from "./stores/studio";

const app = useAppStore();
const auth = useAuthStore();
const ai = useAiStore();
const logs = useLogsStore();
const records = useRecordsStore();
const studio = useStudioStore();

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
      // 输入框统一到暖灰纸面令牌：底色略沉于卡片面，聚焦升到卡片面并描墨边；
      // 取代 Naive 原版灰底同色边（与卡片融成一片、看不清边界）。
      color: dark ? "#171716" : "#faf8f5",
      colorHover: dark ? "#171716" : "#faf8f5",
      colorFocus: dark ? "#1f1e1d" : "#ffffff",
      colorDisabled: dark ? "#201f1f" : "#f0eeea",
      border: dark ? "1px solid #3a3735" : "1px solid #e2ded8",
      borderHover: dark ? "1px solid #57524e" : "1px solid #c9c2b8",
      borderFocus: dark ? "1px solid #f2efe9" : "1px solid #242220",
      borderDisabled: dark ? "1px solid #302e2d" : "1px solid #e6e3de",
      boxShadowFocus: dark
        ? "0 0 0 2px rgba(242,239,233,0.16)"
        : "0 0 0 2px rgba(36,34,32,0.14)",
      textColor: dark ? "#f4f2ee" : "#211f1d",
      textColorDisabled: dark ? "#6f6a64" : "#a39d94",
      caretColor: dark ? "#f2efe9" : "#242220",
      placeholderColor: dark ? "#8a857e" : "#a39d94",
      placeholderColorDisabled: dark ? "#6f6a64" : "#b3ada4",
      borderRadius: "10px",
    },
    InternalSelection: {
      placeholderColor: dark ? "#8a857e" : "#9a958c",
    },
    Dialog: {
      borderRadius: "17px",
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
let monitorTimer: ReturnType<typeof setInterval> | null = null;

/** 每 300 秒静默探活；由「有效」变「明确过期」时提醒（对齐原版 _session_monitor）。 */
async function sessionMonitorTick(): Promise<void> {
  if (auth.demo || !auth.session.stored) return;
  const wasValid = auth.sessionValid;
  const result = await auth.checkSilent();
  if (!result) return; // 网络等未知结果不改状态
  if (!result.valid && result.detail.startsWith("已过期") && wasValid !== false) {
    studio.showToast("error", "登录凭据已过期，请重新连接");
  }
}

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
        onStudio: (event) => studio.handleEvent(event),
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

  // 启动探活：不阻塞界面；网络类错误给一次轻提示，随后进入 300s 监控。
  if (auth.session.stored && !auth.demo) {
    void (async () => {
      try {
        await auth.check();
      } catch (error) {
        const api = toApiError(error);
        if (api.code === "NETWORK" || api.code === "TIMEOUT") {
          studio.showToast("info", "校园网暂时连不上，稍后再试");
        }
      }
    })();
  } else if (auth.demo) {
    auth.sessionValid = true;
  }
  if (auth.session.stored) {
    // 已有凭据时后台加载学期信息；失败只记录日志，不阻塞界面。
    void auth.loadSnapshot().catch(() => undefined);
  }

  if (!monitorTimer) {
    monitorTimer = setInterval(() => {
      void sessionMonitorTick();
    }, 300_000);
  }
}

onMounted(() => {
  void start();
});

onUnmounted(() => {
  dispose?.();
  if (monitorTimer) clearInterval(monitorTimer);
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
