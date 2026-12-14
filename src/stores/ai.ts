import { ref } from "vue";
import { defineStore } from "pinia";

import { ipc } from "../api/ipc";
import type {
  AiKeyStatus,
  AiPreviewInput,
  AiTestResult,
  GeneratedContent,
} from "../types";
import { useAppStore } from "./app";

export const useAiStore = defineStore("ai", () => {
  const app = useAppStore();
  const keyStatus = ref<AiKeyStatus>({
    stored: false,
    masked: null,
    persisted: false,
    backend: "",
  });
  const models = ref<string[]>([]);
  const testResult = ref<AiTestResult | null>(null);
  const preview = ref<GeneratedContent | null>(null);
  const testing = ref(false);
  const loadingModels = ref(false);
  const previewing = ref(false);
  const saving = ref(false);

  function hydrate(): void {
    if (app.boot) {
      keyStatus.value = app.boot.ai_key;
    }
  }

  function applyStatus(status: AiKeyStatus): void {
    keyStatus.value = status;
    app.updateAiKey(status);
  }

  async function saveKey(key: string, remember: boolean): Promise<AiKeyStatus> {
    saving.value = true;
    try {
      const status = await ipc.setAiKey(key, remember);
      applyStatus(status);
      return status;
    } finally {
      saving.value = false;
    }
  }

  async function clearKey(): Promise<void> {
    applyStatus(await ipc.clearAiKey());
    models.value = [];
    preview.value = null;
  }

  async function test(key?: string): Promise<AiTestResult> {
    testing.value = true;
    try {
      const result = await ipc.testAiConnection(key);
      testResult.value = result;
      return result;
    } finally {
      testing.value = false;
    }
  }

  async function fetchModels(key?: string): Promise<void> {
    loadingModels.value = true;
    try {
      const result = await ipc.listAiModels(key);
      models.value = result.models;
      if (!result.models.length) {
        testResult.value = { connected: false, detail: result.detail };
      }
    } finally {
      loadingModels.value = false;
    }
  }

  async function generate(input: AiPreviewInput): Promise<GeneratedContent> {
    previewing.value = true;
    try {
      const result = await ipc.previewDraft(input);
      preview.value = result;
      return result;
    } finally {
      previewing.value = false;
    }
  }

  return {
    keyStatus,
    models,
    testResult,
    preview,
    testing,
    loadingModels,
    previewing,
    saving,
    hydrate,
    saveKey,
    clearKey,
    test,
    fetchModels,
    generate,
  };
});
