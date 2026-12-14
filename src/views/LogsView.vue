<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import { NButton, NInput, NSelect, NSwitch, NTag, useDialog, useMessage } from "naive-ui";
import { revealItemInDir } from "@tauri-apps/plugin-opener";

import PageHeader from "../components/PageHeader.vue";
import { errorText } from "../api/ipc";
import { useLogsStore } from "../stores/logs";
import type { LogEvent } from "../types";

const logs = useLogsStore();
const message = useMessage();
const dialog = useDialog();

const level = ref<"ALL" | LogEvent["level"]>("ALL");
const query = ref("");
const autoScroll = ref(true);
const listEl = ref<HTMLElement | null>(null);
const exporting = ref(false);

const levelOptions = [
  { label: "全部级别", value: "ALL" },
  { label: "DEBUG", value: "DEBUG" },
  { label: "INFO", value: "INFO" },
  { label: "WARN", value: "WARN" },
  { label: "ERROR", value: "ERROR" },
];

const filtered = computed(() => {
  const q = query.value.trim().toLowerCase();
  return logs.entries.filter((entry) => {
    if (level.value !== "ALL" && entry.level !== level.value) return false;
    if (!q) return true;
    return (
      entry.message.toLowerCase().includes(q) ||
      entry.target.toLowerCase().includes(q) ||
      entry.level.toLowerCase().includes(q)
    );
  });
});

const levelTone: Record<string, "default" | "info" | "warning" | "error"> = {
  TRACE: "default",
  DEBUG: "default",
  INFO: "info",
  WARN: "warning",
  ERROR: "error",
};

watch(
  () => filtered.value.length,
  async () => {
    if (!autoScroll.value) return;
    await nextTick();
    const el = listEl.value;
    if (el) el.scrollTop = el.scrollHeight;
  },
);

async function clear(): Promise<void> {
  dialog.warning({
    title: "清空日志",
    content: "只清除界面中的日志缓冲，已写入磁盘的日志文件不受影响。",
    positiveText: "清空",
    negativeText: "取消",
    onPositiveClick: async () => {
      try {
        await logs.clear();
        message.success("日志已清空");
      } catch (error) {
        message.error(errorText(error));
      }
    },
  });
}

async function copyLogs(): Promise<void> {
  const text = filtered.value
    .map((entry) => `${entry.ts} [${entry.level}] [${entry.target}] ${entry.message}`)
    .join("\n");
  if (!text) {
    message.warning("没有可复制的日志");
    return;
  }
  try {
    await navigator.clipboard.writeText(text);
    message.success(`已复制 ${filtered.value.length} 条日志`);
  } catch {
    message.error("无法访问剪贴板，请改用导出");
  }
}

async function exportLogs(): Promise<void> {
  exporting.value = true;
  try {
    const path = await logs.exportToFile();
    message.success(`已导出到 ${path}`);
    try {
      await revealItemInDir(path);
    } catch {
      // 打开文件管理器失败不影响导出结果。
    }
  } catch (error) {
    message.error(errorText(error));
  } finally {
    exporting.value = false;
  }
}
</script>

<template>
  <div class="page">
    <PageHeader title="运行日志" description="日志写入前会自动脱敏 Cookie、JWT 与 API Key。">
      <template #actions>
        <n-button size="small" @click="copyLogs">复制</n-button>
        <n-button size="small" :loading="exporting" @click="exportLogs">导出</n-button>
        <n-button size="small" @click="clear">清空</n-button>
      </template>
    </PageHeader>

    <div class="toolbar">
      <n-select v-model:value="level" :options="levelOptions" size="small" style="width: 140px" />
      <n-input v-model:value="query" size="small" placeholder="搜索日志" style="width: 240px" />
      <div class="row">
        <n-switch v-model:value="autoScroll" size="small" />
        <span class="muted">自动滚动</span>
      </div>
      <div class="grow" />
      <span class="muted nums">{{ filtered.length }} / {{ logs.entries.length }} 条</span>
    </div>

    <div ref="listEl" class="log-panel">
      <div v-if="logs.loading" class="empty">正在加载…</div>
      <div v-else-if="!filtered.length" class="empty">暂无日志</div>
      <div v-for="(entry, index) in filtered" :key="index" class="log-row">
        <span class="ts mono">{{ entry.ts }}</span>
        <n-tag size="tiny" :bordered="false" :type="levelTone[entry.level]">
          {{ entry.level }}
        </n-tag>
        <span class="target mono">{{ entry.target }}</span>
        <span class="msg">{{ entry.message }}</span>
      </div>
    </div>

    <div class="muted mt-12" style="font-size: 12px">
      内存缓冲最多保留 2000 条；磁盘日志按天写入应用日志目录。
    </div>
  </div>
</template>

<style scoped>
.toolbar {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 14px 0;
  border-bottom: 1px solid var(--border);
}

.log-panel {
  height: calc(100vh - 240px);
  min-height: 320px;
  overflow: auto;
  font-size: 12px;
  padding: 6px 0;
}

.log-row {
  display: grid;
  grid-template-columns: 176px 64px 150px minmax(0, 1fr);
  align-items: start;
  gap: 10px;
  padding: 6px 2px;
  border-bottom: 1px solid var(--border);
}

.log-row:hover {
  background: var(--hover);
}

.ts {
  color: var(--muted);
  white-space: nowrap;
}

.target {
  color: var(--muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.msg {
  white-space: pre-wrap;
  word-break: break-word;
  color: var(--text-soft);
}
</style>
