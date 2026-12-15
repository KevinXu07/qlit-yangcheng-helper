<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useRouter } from "vue-router";
import {
  NButton,
  NInput,
  NInputNumber,
  NProgress,
  NSlider,
  NSwitch,
  useDialog,
} from "naive-ui";
import { openPath } from "@tauri-apps/plugin-opener";
import {
  Bookmark,
  BookOpen,
  Cable,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Circle,
  CircleAlert,
  FolderOpen,
  Info,
  Link2,
  NotebookPen,
  Palette,
  Send,
  Shield,
  SlidersHorizontal,
  Sparkles,
} from "lucide-vue-next";

import Segmented from "../components/Segmented.vue";
import { errorText, ipc } from "../api/ipc";
import { useAiStore } from "../stores/ai";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import { useStudioStore } from "../stores/studio";
import type { AppSettings, UpdateCheckResult } from "../types";
import { formatBytes } from "../utils/date";

const app = useAppStore();
const auth = useAuthStore();
const ai = useAiStore();
const studio = useStudioStore();
const router = useRouter();
const dialog = useDialog();

const PRESETS: Record<string, { url: string; model: string }> = {
  "智谱 GLM": { url: "https://open.bigmodel.cn/api/paas/v4", model: "glm-4-flash" },
  DeepSeek: { url: "https://api.deepseek.com", model: "deepseek-chat" },
  OpenAI: { url: "https://api.openai.com/v1", model: "gpt-4o-mini" },
  通义千问: {
    url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    model: "qwen-plus",
  },
  月之暗面: { url: "https://api.moonshot.cn/v1", model: "moonshot-v1-8k" },
  自定义: { url: "", model: "" },
};

type GroupKey = "ai" | "writing" | "connect" | "submit" | "appearance" | "privacy" | "about";

const GROUP_DEFS: { key: GroupKey; title: string; icon: unknown }[] = [
  { key: "ai", title: "模型接口", icon: Sparkles },
  { key: "writing", title: "写作偏好", icon: NotebookPen },
  { key: "connect", title: "校园连接", icon: Link2 },
  { key: "submit", title: "提交设置", icon: Send },
  { key: "appearance", title: "外观", icon: Palette },
  { key: "privacy", title: "数据与隐私", icon: Shield },
  { key: "about", title: "关于", icon: Info },
];

const groups = computed(() =>
  GROUP_DEFS.filter((g) => {
    if (auth.demo && ["ai", "connect", "privacy"].includes(g.key)) return false;
    return true;
  }),
);

const active = ref<GroupKey>(auth.demo ? "writing" : "ai");

watch(
  groups,
  (list) => {
    if (!list.some((g) => g.key === active.value)) {
      active.value = list[0]?.key ?? "writing";
    }
  },
  { immediate: true },
);

const activeTitle = computed(
  () => GROUP_DEFS.find((g) => g.key === active.value)?.title ?? "",
);

const GROUP_DESCS: Record<GroupKey, string> = {
  ai: "选择服务商预设可自动填写接口地址和模型名，也可以自定义。",
  writing: "写下自己的校园生活和表达习惯，让生成的内容更贴近你。",
  connect: "管理校园账号的登录凭据和连接后的操作。",
  submit: "调整连续提交的间隔和失败后的重试次数。",
  appearance: "选择界面配色，调整切换页面时的动态效果。",
  privacy: "设置和凭据保存在本机。使用模型生成内容时，写作信息会发送给所选服务商。",
  about: "应用版本与使用说明。",
};

/* ---------- 本地镜像与自动保存 ---------- */
const locals = ref({
  ai_preset: app.settings.ai_preset,
  ai_base: app.settings.ai_base,
  ai_model: app.settings.ai_model,
  persona: app.settings.persona,
  extra_rules: app.settings.extra_rules,
  xwjl_range: [app.settings.xwjl_min, app.settings.xwjl_max] as [number, number],
  zjfs_range: [app.settings.zjfs_min, app.settings.zjfs_max] as [number, number],
  creativity: app.settings.creativity,
  batch_size: String(app.settings.batch_size),
  workers: String(app.settings.workers),
  sim_threshold: String(app.settings.sim_threshold),
  auto_goto_studio: app.settings.auto_goto_studio,
  interval: Math.round(app.settings.interval),
  retry: app.settings.retry,
  theme_mode: app.settings.theme_mode,
  reduce_motion: app.settings.reduce_motion,
  remember_ai_key: app.settings.remember_ai_key,
});

const savedMark = ref<"idle" | "saved">("idle");
let saveTimer: ReturnType<typeof setTimeout> | null = null;
let markTimer: ReturnType<typeof setTimeout> | null = null;

function scheduleSave(): void {
  if (saveTimer) clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    void flushSave();
  }, 600);
}

async function flushSave(): Promise<void> {
  const patch: Partial<AppSettings> = {
    ai_preset: locals.value.ai_preset,
    ai_base: locals.value.ai_base.trim(),
    ai_model: locals.value.ai_model.trim(),
    persona: locals.value.persona,
    extra_rules: locals.value.extra_rules,
    xwjl_min: locals.value.xwjl_range[0],
    xwjl_max: locals.value.xwjl_range[1],
    zjfs_min: locals.value.zjfs_range[0],
    zjfs_max: locals.value.zjfs_range[1],
    creativity: locals.value.creativity,
    auto_goto_studio: locals.value.auto_goto_studio,
    interval: locals.value.interval,
    retry: locals.value.retry,
    theme_mode: locals.value.theme_mode,
    reduce_motion: locals.value.reduce_motion,
    remember_ai_key: locals.value.remember_ai_key,
  };
  const batch = parseInt(locals.value.batch_size, 10);
  if (Number.isInteger(batch) && batch >= 1 && batch <= 6) patch.batch_size = batch;
  const workers = parseInt(locals.value.workers, 10);
  if (Number.isInteger(workers) && workers >= 1 && workers <= 4) patch.workers = workers;
  const sim = parseFloat(locals.value.sim_threshold);
  if (Number.isFinite(sim) && sim >= 0.1 && sim <= 0.9) patch.sim_threshold = sim;

  try {
    await app.saveSettings(patch);
    markTimer = setTimeout(() => {
      savedMark.value = "saved";
      markTimer = setTimeout(() => {
        savedMark.value = "idle";
      }, 1500);
    }, 350);
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

/* ---------- AI ---------- */
const keyInput = ref("");
const keyVisible = ref(false);
const lastSavedKey = ref("");
let keyTimer: ReturnType<typeof setTimeout> | null = null;

function onKeyInput(): void {
  testResult.value = null;
  if (keyTimer) clearTimeout(keyTimer);
  keyTimer = setTimeout(() => {
    void saveKeyNow();
  }, 800);
}

async function saveKeyNow(): Promise<void> {
  const key = keyInput.value.trim();
  if (!key || key === lastSavedKey.value) return;
  try {
    await ai.saveKey(key, locals.value.remember_ai_key);
    lastSavedKey.value = key;
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

watch(
  () => locals.value.remember_ai_key,
  (remember) => {
    scheduleSave();
    if (!remember && lastSavedKey.value) {
      void ai
        .saveKey(lastSavedKey.value, false)
        .catch(() => undefined);
    }
  },
);

function pickPreset(name: string): void {
  locals.value.ai_preset = name;
  const preset = PRESETS[name];
  if (preset?.url) {
    locals.value.ai_base = preset.url;
    locals.value.ai_model = preset.model;
  }
  testResult.value = null;
  scheduleSave();
}

const testBusy = ref(false);
const testResult = ref<{ ok: boolean; text: string } | null>(null);

async function testConnection(): Promise<void> {
  testBusy.value = true;
  testResult.value = null;
  await flushSave();
  await saveKeyNow();
  const t0 = performance.now();
  try {
    const result = await ai.test(keyInput.value.trim() || undefined);
    const ms = Math.round(performance.now() - t0);
    let text = `${result.connected ? "连接正常" : "连接失败"} · ${ms} ms`;
    if (!result.connected && result.detail) {
      text += ` · ${result.detail.split("\n")[0].slice(0, 100)}`;
    }
    testResult.value = { ok: result.connected, text };
  } catch (error) {
    const ms = Math.round(performance.now() - t0);
    const first = errorText(error).split("\n")[0].slice(0, 100);
    testResult.value = { ok: false, text: `连接失败 · ${ms} ms · ${first}` };
  } finally {
    testBusy.value = false;
  }
}

function onAiFieldEdit(): void {
  testResult.value = null;
  scheduleSave();
}

/* ---------- 写作偏好 ---------- */
const advancedOpen = ref(false);

const numErrors = ref<Record<string, string>>({});

function validateNumber(
  key: "batch_size" | "workers" | "sim_threshold",
  lo: number,
  hi: number,
  isFloat = false,
): void {
  const raw = locals.value[key];
  const value = isFloat ? parseFloat(raw) : parseInt(raw, 10);
  const ok =
    Number.isFinite(value) &&
    (!isFloat ? Number.isInteger(value) : true) &&
    value >= lo &&
    value <= hi;
  numErrors.value = {
    ...numErrors.value,
    [key]: ok ? "" : `请输入 ${lo}–${hi} 之间的数值`,
  };
  if (ok) scheduleSave();
}

function creativityText(): string {
  return locals.value.creativity.toFixed(2);
}

const intervalMax = computed(() => Math.max(10, locals.value.interval));
const retryMax = computed(() => Math.max(5, locals.value.retry));

/* ---------- 外观 ---------- */
async function setThemeMode(value: string): Promise<void> {
  locals.value.theme_mode = value as AppSettings["theme_mode"];
  try {
    await app.setTheme(value as AppSettings["theme_mode"]);
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

function setReduceMotion(value: boolean): void {
  locals.value.reduce_motion = value;
  scheduleSave();
}

/* ---------- 数据与隐私 ---------- */
async function openFolder(path: string): Promise<void> {
  try {
    await openPath(path);
  } catch {
    studio.showToast("error", "无法打开文件夹，请复制路径手动打开");
  }
}

function confirmClearSession(): void {
  dialog.warning({
    title: "清除登录凭据？",
    content: "下次使用需要重新连接校园账号。",
    positiveText: "清除",
    negativeText: "取消",
    onPositiveClick: async () => {
      try {
        await auth.clear();
        studio.view = null;
        studio.showToast("info", "登录凭据已清除");
      } catch (error) {
        studio.showToast("error", errorText(error));
      }
    },
  });
}

function confirmClearKey(): void {
  dialog.warning({
    title: "清除 API Key？",
    content: "重新填写密钥后才能使用模型生成内容。",
    positiveText: "清除",
    negativeText: "取消",
    onPositiveClick: async () => {
      try {
        await ai.clearKey();
        keyInput.value = "";
        lastSavedKey.value = "";
        studio.showToast("info", "API Key 已清除");
      } catch (error) {
        studio.showToast("error", errorText(error));
      }
    },
  });
}

async function removeCaptureCa(): Promise<void> {
  try {
    const detail = await ipc.removeCaptureCa();
    studio.showToast("success", detail);
    await app.load().catch(() => undefined);
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

/* ---------- 更新（保留既有能力） ---------- */
const updateEndpoint = ref(app.settings.update_endpoint);
const updaterReady = ref<boolean | null>(null);
const checkingUpdate = ref(false);
const installingUpdate = ref(false);
const updateInfo = ref<UpdateCheckResult | null>(null);

const updateProgressPct = computed(() => {
  const event = app.updateProgress;
  if (!event) return 0;
  if (event.phase === "done" || event.phase === "installing") return 100;
  if (!event.total) return 0;
  return Math.min(100, Math.round((event.downloaded / event.total) * 100));
});

const updateProgressText = computed(() => {
  const event = app.updateProgress;
  if (!event) return "";
  if (event.phase === "installing") return "正在安装…";
  if (event.phase === "done") return "安装完成，请重启应用";
  if (event.total) {
    return `${formatBytes(event.downloaded)} / ${formatBytes(event.total)}`;
  }
  return formatBytes(event.downloaded);
});

onMounted(async () => {
  lastSavedKey.value = "";
  try {
    updaterReady.value = await ipc.updaterReady();
  } catch {
    updaterReady.value = false;
  }
});

async function saveEndpoint(): Promise<void> {
  try {
    await app.saveSettings({ update_endpoint: updateEndpoint.value.trim() });
    studio.showToast("success", "更新地址已保存");
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

async function checkUpdate(): Promise<void> {
  checkingUpdate.value = true;
  try {
    const result = await ipc.updateCheck();
    updateInfo.value = result;
    if (result.status === "available") studio.showToast("info", result.message);
    else if (result.status === "up_to_date") studio.showToast("success", result.message);
    else studio.showToast("warning", result.message);
  } catch (error) {
    studio.showToast("error", errorText(error));
  } finally {
    checkingUpdate.value = false;
  }
}

async function installUpdate(): Promise<void> {
  installingUpdate.value = true;
  try {
    const result = await ipc.updateInstall();
    updateInfo.value = result;
    studio.showToast("success", result.message);
  } catch (error) {
    studio.showToast("error", errorText(error));
  } finally {
    installingUpdate.value = false;
  }
}
</script>

<template>
  <div class="settings-root">
    <!-- 左侧目录 -->
    <aside class="card sidebar">
      <div class="sidebar-head">
        <span class="serif sidebar-title grow">设置</span>
        <Bookmark :size="24" :stroke-width="1.6" class="muted-icon" />
      </div>
      <nav class="sidebar-nav">
        <button
          v-for="group in groups"
          :key="group.key"
          type="button"
          class="nav-item"
          :class="{ active: group.key === active }"
          @click="active = group.key"
        >
          <span class="nav-bar" :class="{ on: group.key === active }" />
          <component
            :is="group.icon"
            :size="20"
            :stroke-width="1.7"
            :class="group.key === active ? 'nav-icon-on' : 'nav-icon-off'"
          />
          <span>{{ group.title }}</span>
        </button>
      </nav>
      <div class="rule" />
      <div class="saved-mark">
        <CheckCircle2 :size="16" :stroke-width="1.8" class="saved-icon" />
        <span :class="{ saved: savedMark === 'saved' }">
          {{ savedMark === "saved" ? "已保存" : "更改自动保存" }}
        </span>
      </div>
    </aside>

    <!-- 右侧面板 -->
    <div class="panel">
      <div class="panel-heading">
        <h1 class="serif panel-title">{{ activeTitle }}</h1>
        <p class="panel-desc">{{ GROUP_DESCS[active] }}</p>
      </div>

      <div class="panel-scroll">
        <!-- 模型接口 -->
        <template v-if="active === 'ai'">
          <section class="card set-card">
            <h2 class="section-title">服务商预设</h2>
            <div class="preset-grid">
              <button
                v-for="name in Object.keys(PRESETS)"
                :key="name"
                type="button"
                class="preset-item"
                :class="{ selected: locals.ai_preset === name }"
                @click="pickPreset(name)"
              >
                <CheckCircle2
                  v-if="locals.ai_preset === name"
                  :size="17"
                  :stroke-width="1.8"
                  class="preset-on"
                />
                <Circle
                  v-else
                  :size="17"
                  :stroke-width="1.8"
                  class="preset-off"
                />
                <span class="preset-name">{{ name }}</span>
              </button>
            </div>
          </section>

          <section class="card set-card">
            <h2 class="section-title">接口参数</h2>
            <div class="field-row">
              <label class="field grow-3">
                <span>接口地址 · Base URL</span>
                <n-input
                  v-model:value="locals.ai_base"
                  placeholder="https://api.openai.com/v1"
                  @update:value="onAiFieldEdit"
                />
              </label>
              <label class="field grow-2">
                <span>模型名</span>
                <n-input
                  v-model:value="locals.ai_model"
                  placeholder="glm-4-flash"
                  @update:value="onAiFieldEdit"
                />
              </label>
            </div>
            <label class="field">
              <span>API Key</span>
              <n-input
                v-model:value="keyInput"
                :type="keyVisible ? 'text' : 'password'"
                :placeholder="
                  ai.keyStatus.stored
                    ? `已保存（${ai.keyStatus.masked ?? ''}），输入可替换`
                    : 'sk-…'
                "
                @update:value="onKeyInput"
              >
                <template #suffix>
                  <button
                    type="button"
                    class="reveal-btn"
                    @click="keyVisible = !keyVisible"
                  >
                    {{ keyVisible ? "隐藏" : "显示" }}
                  </button>
                </template>
              </n-input>
            </label>
            <div class="remember-row">
              <span class="remember-label">记住密钥</span>
              <span class="remember-desc">关闭后仅本次运行保留，不写入系统安全存储。</span>
              <n-switch v-model:value="locals.remember_ai_key" />
            </div>
            <div class="row">
              <n-button
                :loading="testBusy"
                class="test-btn"
                @click="testConnection"
              >
                <template #icon><Cable :size="17" :stroke-width="1.8" /></template>
                {{ testBusy ? "测试中" : "测试连接" }}
              </n-button>
              <span v-if="testResult" class="test-result" :class="testResult.ok ? 'ok' : 'err'">
                <component
                  :is="testResult.ok ? CheckCircle2 : CircleAlert"
                  :size="17"
                  :stroke-width="1.8"
                />
                <span class="grow">{{ testResult.text }}</span>
              </span>
            </div>
          </section>
        </template>

        <!-- 写作偏好 -->
        <template v-else-if="active === 'writing'">
          <section class="card set-card">
            <h2 class="section-title">个人背景与要求</h2>
            <div class="field-row">
              <label class="field grow">
                <span>关于我</span>
                <n-input
                  v-model:value="locals.persona"
                  type="textarea"
                  :autosize="{ minRows: 3, maxRows: 5 }"
                  placeholder="大二，计算机专业，住四人间，参加了篮球社。"
                  maxlength="2000"
                  show-count
                  @update:value="scheduleSave"
                />
              </label>
              <label class="field grow">
                <span>额外要求</span>
                <n-input
                  v-model:value="locals.extra_rules"
                  type="textarea"
                  :autosize="{ minRows: 3, maxRows: 5 }"
                  placeholder="多写图书馆自习的细节，少写打游戏。"
                  maxlength="2000"
                  show-count
                  @update:value="scheduleSave"
                />
              </label>
            </div>
          </section>

          <section class="card set-card">
            <h2 class="section-title">篇幅与风格</h2>
            <div class="field-row wide-gap">
              <div class="field grow">
                <div class="readout-row">
                  <span class="readout-title">行为记录</span>
                  <span class="readout-value nums">
                    {{ locals.xwjl_range[0] }}–{{ locals.xwjl_range[1] }} 字
                  </span>
                </div>
                <n-slider
                  v-model:value="locals.xwjl_range"
                  range
                  :min="60"
                  :max="400"
                  :step="1"
                  @update:value="scheduleSave"
                />
              </div>
              <div class="field grow">
                <div class="readout-row">
                  <span class="readout-title">总结反思</span>
                  <span class="readout-value nums">
                    {{ locals.zjfs_range[0] }}–{{ locals.zjfs_range[1] }} 字
                  </span>
                </div>
                <n-slider
                  v-model:value="locals.zjfs_range"
                  range
                  :min="40"
                  :max="300"
                  :step="1"
                  @update:value="scheduleSave"
                />
              </div>
            </div>
            <div class="field">
              <div class="readout-row">
                <span class="readout-title">内容灵活度</span>
                <span class="readout-value nums">{{ creativityText() }}</span>
              </div>
              <div class="slider-row">
                <span class="slider-side">稳妥</span>
                <n-slider
                  v-model:value="locals.creativity"
                  :min="0"
                  :max="1"
                  :step="0.01"
                  class="grow"
                  @update:value="scheduleSave"
                />
                <span class="slider-side">多变</span>
              </div>
            </div>
          </section>

          <section class="card set-card">
            <button
              type="button"
              class="disclosure-row"
              @click="advancedOpen = !advancedOpen"
            >
              <SlidersHorizontal :size="18" :stroke-width="1.7" class="heading-icon" />
              <span class="disclosure-title grow">高级设置</span>
              <component
                :is="advancedOpen ? ChevronUp : ChevronDown"
                :size="20"
                :stroke-width="1.7"
                class="muted-icon"
              />
            </button>
            <div v-if="advancedOpen" class="field-row">
              <label class="field grow">
                <span>每批天数</span>
                <n-input
                  v-model:value="locals.batch_size"
                  placeholder="4"
                  inputmode="numeric"
                  @update:value="validateNumber('batch_size', 1, 6)"
                />
                <span v-if="numErrors.batch_size" class="field-error">
                  {{ numErrors.batch_size }}
                </span>
              </label>
              <label class="field grow">
                <span>并发数</span>
                <n-input
                  v-model:value="locals.workers"
                  placeholder="2"
                  inputmode="numeric"
                  @update:value="validateNumber('workers', 1, 4)"
                />
                <span v-if="numErrors.workers" class="field-error">
                  {{ numErrors.workers }}
                </span>
              </label>
              <label class="field grow">
                <span>相似度阈值</span>
                <n-input
                  v-model:value="locals.sim_threshold"
                  placeholder="0.34"
                  inputmode="decimal"
                  @update:value="validateNumber('sim_threshold', 0.1, 0.9, true)"
                />
                <span v-if="numErrors.sim_threshold" class="field-error">
                  {{ numErrors.sim_threshold }}
                </span>
              </label>
            </div>
          </section>
        </template>

        <!-- 校园连接 -->
        <template v-else-if="active === 'connect'">
          <section class="card set-card">
            <div class="setting-row">
              <div class="row-texts grow">
                <p class="row-title">连接成功后前往工作台</p>
                <p class="row-desc">关闭后，连接成功时会停留在当前页。</p>
              </div>
              <n-switch
                v-model:value="locals.auto_goto_studio"
                @update:value="scheduleSave"
              />
            </div>
            <div class="rule" />
            <div class="setting-row">
              <div class="row-texts grow">
                <p class="row-title">登录凭据</p>
                <p class="row-desc">凭据已过期或更换账号时，请重新连接。</p>
              </div>
              <n-button @click="router.push('/connect')">重新连接</n-button>
            </div>
          </section>
        </template>

        <!-- 提交设置 -->
        <template v-else-if="active === 'submit'">
          <section class="card set-card">
            <div class="field">
              <div class="readout-row">
                <span class="readout-title">提交间隔</span>
                <span class="readout-value nums">{{ locals.interval }} 秒</span>
              </div>
              <div class="slider-row">
                <span class="slider-side">无间隔</span>
                <n-slider
                  v-model:value="locals.interval"
                  :min="0"
                  :max="intervalMax"
                  :step="1"
                  class="grow"
                  @update:value="scheduleSave"
                />
                <span class="slider-side nums">{{ intervalMax }} 秒</span>
              </div>
            </div>
            <div class="rule" />
            <div class="field">
              <div class="readout-row">
                <span class="readout-title">失败重试</span>
                <span class="readout-value nums">{{ locals.retry }} 次</span>
              </div>
              <div class="slider-row">
                <span class="slider-side">不重试</span>
                <n-slider
                  v-model:value="locals.retry"
                  :min="0"
                  :max="retryMax"
                  :step="1"
                  class="grow"
                  @update:value="scheduleSave"
                />
                <span class="slider-side nums">{{ retryMax }} 次</span>
              </div>
            </div>
          </section>
        </template>

        <!-- 外观 -->
        <template v-else-if="active === 'appearance'">
          <section class="card set-card">
            <h2 class="section-title">主题模式</h2>
            <Segmented
              :options="[
                { value: 'system', label: '跟随系统' },
                { value: 'light', label: '浅色' },
                { value: 'dark', label: '深色' },
              ]"
              :model-value="locals.theme_mode"
              :height="40"
              width="320px"
              @update:model-value="setThemeMode"
            />
            <div class="rule" />
            <div class="setting-row">
              <div class="row-texts grow">
                <p class="row-title">减少动态效果</p>
                <p class="row-desc">停用页面滑动、封面缩放与纸飞机动画。</p>
              </div>
              <n-switch
                :value="locals.reduce_motion"
                @update:value="setReduceMotion"
              />
            </div>
          </section>
        </template>

        <!-- 数据与隐私 -->
        <template v-else-if="active === 'privacy'">
          <section class="card set-card">
            <h2 class="section-title">本地配置目录</h2>
            <div class="folder-row">
              <FolderOpen :size="21" :stroke-width="1.6" class="amber-icon folder-icon" />
              <span class="folder-path mono grow" title="应用数据目录">
                {{ app.boot?.data_dir }}
              </span>
              <n-button @click="openFolder(app.boot?.data_dir ?? '')">
                打开文件夹
              </n-button>
            </div>
            <div class="folder-row">
              <FolderOpen :size="21" :stroke-width="1.6" class="amber-icon folder-icon" />
              <span class="folder-path mono grow" title="日志目录">
                {{ app.boot?.log_dir }}
              </span>
              <n-button @click="openFolder(app.boot?.log_dir ?? '')">
                打开文件夹
              </n-button>
            </div>
            <p class="row-desc">
              安全存储：{{ app.boot?.secure_store }} ·
              凭据不写入 settings.json 与日志。
            </p>
          </section>

          <section class="card set-card">
            <div class="setting-row">
              <div class="row-texts grow">
                <p class="row-title">校园账号</p>
                <p class="row-desc">清除后需要重新连接校园账号。</p>
              </div>
              <n-button
                :disabled="!auth.session.stored"
                class="danger-btn"
                @click="confirmClearSession"
              >
                清除登录凭据
              </n-button>
            </div>
            <div class="rule" />
            <div class="setting-row">
              <div class="row-texts grow">
                <p class="row-title">模型密钥</p>
                <p class="row-desc">清除后会保留接口地址和模型名。</p>
              </div>
              <n-button
                :disabled="!ai.keyStatus.stored"
                class="danger-btn"
                @click="confirmClearKey"
              >
                清除 API Key
              </n-button>
            </div>
            <div class="rule" />
            <div class="setting-row">
              <div class="row-texts grow">
                <p class="row-title">抓取证书</p>
                <p class="row-desc">自动抓取结束后若证书残留，可在此清除。</p>
              </div>
              <n-button
                :disabled="!app.boot?.auth_capture.ca_installed"
                class="danger-btn"
                @click="removeCaptureCa"
              >
                清除抓取证书
              </n-button>
            </div>
          </section>
        </template>

        <!-- 关于 -->
        <template v-else-if="active === 'about'">
          <section class="card set-card">
            <div class="about-row">
              <span class="about-icon">
                <BookOpen :size="26" :stroke-width="1.6" class="heading-icon" />
              </span>
              <div class="grow">
                <h2 class="section-title">养成教育助手</h2>
                <p class="row-desc">GPL-3.0 · 济南校区试用版</p>
              </div>
              <span class="about-version nums">v{{ app.version }}</span>
            </div>
            <div class="rule" />
            <p class="about-disclaimer">
              本工具与齐鲁理工学院无关联，仅供个人研究。请只使用自己的账号，并遵守学校规定。
            </p>
            <p class="row-desc">
              平台 {{ app.platformLabel }} · 个人学习项目，仅使用本人账号。
            </p>
          </section>

          <section class="card set-card">
            <h2 class="section-title">应用更新</h2>
            <p class="row-desc">
              更新器：{{
                updaterReady ? "已配置签名公钥" : "未配置（开发版）"
              }}
            </p>
            <label class="field">
              <span>清单地址</span>
              <div class="row">
                <n-input
                  v-model:value="updateEndpoint"
                  placeholder="https://…/latest.json（留空用内置地址）"
                  class="grow"
                />
                <n-button @click="saveEndpoint">保存</n-button>
              </div>
            </label>
            <div class="row">
              <n-button :loading="checkingUpdate" @click="checkUpdate">
                检查更新
              </n-button>
              <n-button
                v-if="updateInfo?.status === 'available'"
                type="primary"
                :loading="installingUpdate"
                @click="installUpdate"
              >
                下载并安装 {{ updateInfo.version }}
              </n-button>
              <span v-if="updateInfo" class="row-desc grow">
                {{ updateInfo.message }}
              </span>
            </div>
            <div v-if="app.updateProgress" class="update-progress">
              <n-progress
                type="line"
                :percentage="updateProgressPct"
                :height="5"
                :show-indicator="false"
              />
              <p class="row-desc">{{ updateProgressText }}</p>
            </div>
            <div v-if="updateInfo?.notes" class="update-notes">
              <p class="row-desc">更新日志</p>
              <p class="notes-text">{{ updateInfo.notes }}</p>
            </div>
          </section>
        </template>
      </div>
    </div>
  </div>
</template>

<style scoped>
.settings-root {
  display: flex;
  gap: 24px;
  padding: 24px 36px;
  max-width: 1280px;
  margin: 0 auto;
  width: 100%;
  min-height: calc(100vh - 76px);
  align-items: flex-start;
}

.card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 17px;
  box-shadow: var(--card-shadow);
}

/* 左侧目录 */
.sidebar {
  width: 208px;
  flex-shrink: 0;
  padding: 12px;
  display: flex;
  flex-direction: column;
  position: sticky;
  top: 24px;
}

.sidebar-head {
  display: flex;
  align-items: center;
  padding: 6px 10px 16px 12px;
}

.sidebar-title {
  font-size: 30px;
  font-weight: 600;
  color: var(--text);
}

.sidebar-nav {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin-bottom: 12px;
}

.nav-item {
  display: flex;
  align-items: center;
  gap: 12px;
  height: 46px;
  padding: 0 12px 0 8px;
  border: none;
  border-radius: 10px;
  background: transparent;
  color: var(--text);
  font-size: 14px;
  cursor: pointer;
  text-align: left;
}

.nav-item:hover {
  background: var(--hover);
}

.nav-item.active {
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.nav-bar {
  width: 4px;
  height: 20px;
  border-radius: 999px;
  background: transparent;
  flex-shrink: 0;
}

.nav-bar.on {
  background: var(--accent);
}

.nav-icon-on {
  color: var(--accent);
}

.nav-icon-off {
  color: var(--text-soft);
}

.saved-mark {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 15px 4px 4px 12px;
  font-size: 13px;
  color: var(--text-soft);
}

.saved-mark .saved {
  color: var(--accent);
}

.saved-icon {
  color: var(--accent);
  flex-shrink: 0;
}

.rule {
  height: 1px;
  background: var(--border);
  flex-shrink: 0;
}

.muted-icon {
  color: var(--text-soft);
}

.amber-icon {
  color: var(--amber);
}

.heading-icon {
  color: var(--accent);
  flex-shrink: 0;
}

/* 右侧面板 */
.panel {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.panel-heading {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.panel-title {
  font-size: 30px;
  font-weight: 600;
  color: var(--text);
}

.panel-desc {
  font-size: 13px;
  color: var(--text-soft);
}

.panel-scroll {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.set-card {
  padding: 18px 22px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.section-title {
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
}

.field-row {
  display: flex;
  gap: 14px;
}

.field-row.wide-gap {
  gap: 28px;
}

.field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 13px;
  color: var(--text-soft);
  min-width: 0;
}

.grow {
  flex: 1;
  min-width: 0;
}

.grow-3 {
  flex: 3;
}

.grow-2 {
  flex: 2;
}

.field-error {
  font-size: 12px;
  color: var(--err);
}

.row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.reveal-btn {
  border: none;
  background: transparent;
  color: var(--muted);
  font-size: 12px;
  cursor: pointer;
  padding: 2px 4px;
}

.reveal-btn:hover {
  color: var(--text);
}

.remember-row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.remember-label {
  font-size: 13px;
  color: var(--text);
}

.remember-desc {
  flex: 1;
  font-size: 12px;
  color: var(--muted);
}

.test-btn {
  height: 40px;
  flex-shrink: 0;
}

.test-result {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  flex: 1;
  min-width: 0;
}

.test-result.ok {
  color: var(--accent);
}

.test-result.err {
  color: var(--err);
}

.readout-row {
  display: flex;
  align-items: center;
}

.readout-title {
  flex: 1;
  font-size: 14px;
  color: var(--text);
}

.readout-value {
  font-size: 13px;
  font-weight: 600;
  color: var(--accent);
}

.slider-row {
  display: flex;
  align-items: center;
  gap: 4px;
}

.slider-side {
  font-size: 13px;
  color: var(--text-soft);
  white-space: nowrap;
}

.disclosure-row {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 4px 0;
  border: none;
  border-radius: 10px;
  background: transparent;
  cursor: pointer;
  text-align: left;
}

.disclosure-title {
  font-size: 14px;
  font-weight: 500;
  color: var(--text);
}

.setting-row {
  display: flex;
  align-items: center;
  gap: 20px;
}

.row-texts {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
}

.row-title {
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
}

.row-desc {
  font-size: 13px;
  color: var(--text-soft);
  line-height: 1.55;
}

.danger-btn {
  color: var(--err);
  border-color: var(--border);
  flex-shrink: 0;
}

.danger-btn:hover {
  color: var(--err);
  border-color: var(--err);
}

/* 预设 */
.preset-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 10px;
}

.preset-item {
  display: flex;
  align-items: center;
  gap: 9px;
  height: 40px;
  padding: 0 14px;
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--surface);
  cursor: pointer;
  text-align: left;
}

.preset-item.selected {
  background: var(--accent-soft);
  border-color: var(--accent);
}

.preset-on {
  color: var(--accent);
  flex-shrink: 0;
}

.preset-off {
  color: var(--muted);
  flex-shrink: 0;
}

.preset-name {
  font-size: 14px;
  font-weight: 500;
  color: var(--text-soft);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.preset-item.selected .preset-name {
  color: var(--accent);
}

/* 数据目录 */
.folder-row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.folder-icon {
  flex-shrink: 0;
}

.folder-path {
  font-size: 13px;
  color: var(--text-soft);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

/* 关于 */
.about-row {
  display: flex;
  align-items: center;
  gap: 14px;
}

.about-icon {
  width: 48px;
  height: 48px;
  border-radius: 10px;
  background: var(--accent-soft);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.about-version {
  font-size: 14px;
  color: var(--accent);
  user-select: text;
}

.about-disclaimer {
  font-size: 14px;
  color: var(--text-soft);
  line-height: 1.6;
}

.update-progress {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.notes-text {
  white-space: pre-wrap;
  font-size: 13px;
  color: var(--text-soft);
  line-height: 1.65;
  margin-top: 4px;
}

@media (max-width: 900px) {
  .settings-root {
    flex-direction: column;
    padding: 18px;
  }

  .sidebar {
    width: 100%;
    position: static;
  }

  .preset-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  .field-row {
    flex-direction: column;
  }
}
</style>
