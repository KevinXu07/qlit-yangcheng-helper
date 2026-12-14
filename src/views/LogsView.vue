<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import { NButton, NInput, NSelect, NSwitch, useDialog, useMessage } from "naive-ui";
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
    <PageHeader title="日志">
      <template #actions>
        <n-button size="small" @click="copyLogs">复制</n-button>
        <n-button size="small" :loading="exporting" @click="exportLogs">导出</n-button>
        <n-button size="small" @click="clear">清空</n-button>
      </template>
    </PageHeader>

    <div class="toolbar">
      <n-select
        v-model:value="level"
        :options="levelOptions"
        size="small"
        style="width: 128px"
      />
      <n-input v-model:value="query" size="small" placeholder="搜索" style="width: 220px" />
      <div class="row">
        <n-switch v-model:value="autoScroll" size="small" />
        <span class="muted">自动滚动</span>
      </div>
      <div class="grow" />
      <span class="muted nums">{{ filtered.length }} / {{ logs.entries.length }}</span>
    </div>

    <div ref="listEl" class="log-panel">
      <div v-if="logs.loading" class="empty">加载中…</div>
      <div v-else-if="!filtered.length" class="empty">无日志。</div>
      <div v-for="(entry, index) in filtered" :key="index" class="log-row">
        <span class="ts">{{ entry.ts.slice(11, 23) }}</span>
        <span class="lv" :class="`lv-${entry.level.toLowerCase()}`">{{ entry.level }}</span>
        <span class="target">{{ entry.target }}</span>
        <span class="msg">{{ entry.message }}</span>
      </div>
    </div>

    <p class="muted mt-12" style="font-size: 12px">
      内存保留最近 2000 条；磁盘按天写入日志目录。
    </p>
  </div>
</template>

<style scoped>
.toolbar {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 0;
}

.log-panel {
  height: calc(100vh - 228px);
  min-height: 320px;
  overflow: auto;
  font-family: var(--mono);
  font-size: 12px;
  line-height: 1.65;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: var(--radius);
  padding: 6px 12px;
}

.log-row {
  display: grid;
  grid-template-columns: 92px 52px 118px minmax(0, 1fr);
  gap: 10px;
  padding: 2px 0;
}

.log-row:hover {
  background: var(--hover);
}

.ts {
  color: var(--muted);
  white-space: nowrap;
}

.lv {
  color: var(--muted);
  font-size: 11px;
}

.lv-warn {
  color: var(--warn);
}

.lv-error {
  color: var(--err);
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
