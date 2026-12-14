import { ref } from "vue";
import { defineStore } from "pinia";

import { ipc } from "../api/ipc";
import type { LogEvent } from "../types";

const MAX_ENTRIES = 2000;

export const useLogsStore = defineStore("logs", () => {
  const entries = ref<LogEvent[]>([]);
  const loading = ref(false);

  function add(event: LogEvent): void {
    const next = entries.value.length >= MAX_ENTRIES
      ? entries.value.slice(entries.value.length - MAX_ENTRIES + 1)
      : entries.value.slice();
    next.push(event);
    entries.value = next;
  }

  async function load(): Promise<void> {
    loading.value = true;
    try {
      entries.value = await ipc.getLogs(MAX_ENTRIES);
    } finally {
      loading.value = false;
    }
  }

  async function clear(): Promise<void> {
    await ipc.clearLogs();
    entries.value = [];
  }

  async function exportToFile(): Promise<string> {
    return ipc.exportLogs();
  }

  return { entries, loading, add, load, clear, exportToFile };
});
