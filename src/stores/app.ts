import { computed, ref, watch } from "vue";
import { defineStore } from "pinia";

import { ipc, toApiError } from "../api/ipc";
import type {
  AiKeyStatus,
  ApiError,
  AppSettings,
  BootstrapInfo,
  SessionStatus,
  ThemeMode,
  UpdateProgressEvent,
} from "../types";
import { defaultSettings } from "../types";

export const useAppStore = defineStore("app", () => {
  const boot = ref<BootstrapInfo | null>(null);
  const settings = ref<AppSettings>(defaultSettings());
  const loading = ref(true);
  const loadError = ref<ApiError | null>(null);
  const updateProgress = ref<UpdateProgressEvent | null>(null);

  const media = window.matchMedia("(prefers-color-scheme: dark)");
  const systemDark = ref(media.matches);
  media.addEventListener("change", (event) => {
    systemDark.value = event.matches;
  });

  const reduceMotion = computed(() => settings.value.reduce_motion);
  watch(
    reduceMotion,
    (value) => {
      document.documentElement.dataset.reduceMotion = value ? "1" : "";
    },
    { immediate: true },
  );

  const themeMode = computed<ThemeMode>(() => settings.value.theme_mode);
  const resolvedTheme = computed<"light" | "dark">(() =>
    themeMode.value === "system"
      ? systemDark.value
        ? "dark"
        : "light"
      : themeMode.value,
  );

  async function load(): Promise<void> {
    loading.value = true;
    try {
      const info = await ipc.bootstrap();
      boot.value = info;
      settings.value = info.settings;
      loadError.value = null;
    } catch (error) {
      loadError.value = toApiError(error);
    } finally {
      loading.value = false;
    }
  }

  async function saveSettings(patch: Partial<AppSettings>): Promise<AppSettings> {
    const saved = await ipc.saveSettings({ ...settings.value, ...patch });
    settings.value = saved;
    if (boot.value) {
      boot.value.settings = saved;
    }
    return saved;
  }

  async function setTheme(mode: ThemeMode): Promise<void> {
    await saveSettings({ theme_mode: mode });
  }

  function updateSession(status: SessionStatus): void {
    if (boot.value) {
      boot.value.session = status;
    }
  }

  function updateAiKey(status: AiKeyStatus): void {
    if (boot.value) {
      boot.value.ai_key = status;
    }
  }

  function setUpdateProgress(event: UpdateProgressEvent): void {
    updateProgress.value = event;
  }

  const version = computed(() => boot.value?.version ?? "2.0.0");
  const platformLabel = computed(() =>
    boot.value ? `${boot.value.os} / ${boot.value.arch}` : "",
  );

  return {
    boot,
    settings,
    loading,
    loadError,
    themeMode,
    resolvedTheme,
    reduceMotion,
    systemDark,
    version,
    platformLabel,
    updateProgress,
    load,
    saveSettings,
    setTheme,
    updateSession,
    updateAiKey,
    setUpdateProgress,
  };
});
