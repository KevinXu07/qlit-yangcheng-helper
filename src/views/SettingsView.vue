<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import {
  NButton,
  NInput,
  NProgress,
  NRadioButton,
  NRadioGroup,
  NTag,
  useDialog,
  useMessage,
} from "naive-ui";
import { openPath, openUrl } from "@tauri-apps/plugin-opener";

import PageHeader from "../components/PageHeader.vue";
import SectionBlock from "../components/SectionBlock.vue";
import { errorText, ipc } from "../api/ipc";
import { useAiStore } from "../stores/ai";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import type { ThemeMode, UpdateCheckResult } from "../types";
import { formatBytes } from "../utils/date";

const app = useAppStore();
const auth = useAuthStore();
const ai = useAiStore();
const message = useMessage();
const dialog = useDialog();

const endpoint = ref(app.settings.update_endpoint);
const updaterReady = ref<boolean | null>(null);
const checking = ref(false);
const installing = ref(false);
const available = ref<UpdateCheckResult | null>(null);

onMounted(async () => {
  try {
    updaterReady.value = await ipc.updaterReady();
  } catch {
    updaterReady.value = false;
  }
});

const progress = computed(() => {
  const event = app.updateProgress;
  if (!event) return 0;
  if (event.phase === "done" || event.phase === "installing") return 100;
  if (!event.total) return 0;
  return Math.min(100, Math.round((event.downloaded / event.total) * 100));
});

const progressText = computed(() => {
  const event = app.updateProgress;
  if (!event) return "";
  if (event.phase === "installing") return "正在安装…";
  if (event.phase === "done") return "安装完成，请重启应用";
  if (event.total) {
    return `${formatBytes(event.downloaded)} / ${formatBytes(event.total)}`;
  }
  return formatBytes(event.downloaded);
});

async function setTheme(value: string): Promise<void> {
  try {
    await app.setTheme(value as ThemeMode);
  } catch (error) {
    message.error(errorText(error));
  }
}

async function saveEndpoint(): Promise<void> {
  try {
    await app.saveSettings({ update_endpoint: endpoint.value.trim() });
    message.success("更新地址已保存");
  } catch (error) {
    message.error(errorText(error));
  }
}

async function checkUpdate(): Promise<void> {
  checking.value = true;
  try {
    const result = await ipc.updateCheck();
    available.value = result;
    if (result.status === "available") {
      message.info(result.message);
    } else if (result.status === "up_to_date") {
      message.success(result.message);
    } else {
      message.warning(result.message);
    }
  } catch (error) {
    message.error(errorText(error));
  } finally {
    checking.value = false;
  }
}

async function installUpdate(): Promise<void> {
  installing.value = true;
  try {
    const result = await ipc.updateInstall();
    available.value = result;
    message.success(result.message);
  } catch (error) {
    message.error(errorText(error));
  } finally {
    installing.value = false;
  }
}

async function openDir(path: string): Promise<void> {
  try {
    await openPath(path);
  } catch (error) {
    message.error(errorText(error));
  }
}

async function openLink(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch (error) {
    message.error(errorText(error));
  }
}

function clearSession(): void {
  dialog.warning({
    title: "清除登录凭据",
    content: "将从系统安全存储中删除 JSESSIONID。",
    positiveText: "清除",
    negativeText: "取消",
    onPositiveClick: async () => {
      try {
        await auth.clear();
        message.success("凭据已清除");
      } catch (error) {
        message.error(errorText(error));
      }
    },
  });
}

async function clearAiKey(): Promise<void> {
  try {
    await ai.clearKey();
    message.success("AI Key 已清除");
  } catch (error) {
    message.error(errorText(error));
  }
}

const aboutLinks = [
  { label: "Windows 旧版仓库", url: "https://github.com/KevinXu07/qlit-yangcheng-helper-win" },
  { label: "macOS 旧版仓库", url: "https://github.com/KevinXu07/qlit-yangcheng-helper-macos" },
];
</script>

<template>
  <div class="page">
    <PageHeader title="设置" description="外观、更新、数据位置与关于信息。" />

    <SectionBlock title="外观">
      <n-radio-group
        :value="app.themeMode"
        size="small"
        @update:value="setTheme"
      >
        <n-radio-button value="light">浅色</n-radio-button>
        <n-radio-button value="dark">深色</n-radio-button>
        <n-radio-button value="system">跟随系统</n-radio-button>
      </n-radio-group>
    </SectionBlock>

    <SectionBlock
      title="自动更新"
      hint="使用 Tauri Updater 与签名清单校验；未配置签名公钥时自动更新保持禁用。"
    >
      <div class="plain-row">
        <span>更新器状态</span>
        <n-tag size="small" :bordered="false" :type="updaterReady ? 'success' : 'warning'">
          {{ updaterReady ? "已配置" : "未配置（开发版）" }}
        </n-tag>
      </div>

      <div class="mt-12">
        <span class="field-label">更新清单地址（留空使用内置地址）</span>
        <div class="row">
          <n-input v-model:value="endpoint" placeholder="https://…/latest.json" class="grow" />
          <n-button @click="saveEndpoint">保存</n-button>
        </div>
        <div class="muted mt-8">仅接受 HTTPS 地址，必须与签名清单匹配。</div>
      </div>

      <div class="row mt-16">
        <n-button size="small" :loading="checking" @click="checkUpdate">检查更新</n-button>
        <n-button
          v-if="available?.status === 'available'"
          size="small"
          type="primary"
          :loading="installing"
          @click="installUpdate"
        >
          下载并安装 {{ available.version }}
        </n-button>
        <span v-if="available" class="muted">{{ available.message }}</span>
      </div>

      <div v-if="app.updateProgress" class="mt-16">
        <n-progress type="line" :percentage="progress" :height="6" :show-indicator="false" />
        <div class="muted mt-8">{{ progressText }}</div>
      </div>

      <div v-if="available?.notes" class="notice mt-16">
        <div>
          <strong>更新日志</strong>
          <div class="notes">{{ available.notes }}</div>
        </div>
      </div>
    </SectionBlock>

    <SectionBlock title="数据与安全">
      <div class="plain-list">
        <div class="plain-row">
          <span>安全存储</span>
          <span class="soft">{{ app.boot?.secure_store }} · {{ auth.session.backend || "—" }}</span>
        </div>
        <div class="plain-row">
          <span>应用数据</span>
          <span class="row">
            <span class="mono muted path">{{ app.boot?.data_dir }}</span>
            <n-button size="tiny" quaternary @click="openDir(app.boot?.data_dir ?? '')">打开</n-button>
          </span>
        </div>
        <div class="plain-row">
          <span>日志目录</span>
          <span class="row">
            <span class="mono muted path">{{ app.boot?.log_dir }}</span>
            <n-button size="tiny" quaternary @click="openDir(app.boot?.log_dir ?? '')">打开</n-button>
          </span>
        </div>
        <div class="plain-row">
          <span>登录凭据</span>
          <n-button size="tiny" :disabled="!auth.session.stored" @click="clearSession">
            清除
          </n-button>
        </div>
        <div class="plain-row">
          <span>AI Key</span>
          <n-button size="tiny" :disabled="!ai.keyStatus.stored" @click="clearAiKey">
            清除
          </n-button>
        </div>
      </div>
      <div class="muted mt-12" style="font-size: 12px">
        凭据不会写入 settings.json、日志或命令行参数。Linux 无 Secret Service 时仅在内存中保留。
      </div>
    </SectionBlock>

    <SectionBlock v-if="app.boot?.migration.notes.length" title="旧版数据检测">
      <div v-for="note in app.boot.migration.notes" :key="note" class="notice mt-8">
        {{ note }}
      </div>
    </SectionBlock>

    <SectionBlock title="关于">
      <dl class="kv">
        <dt>版本</dt>
        <dd>v{{ app.version }}</dd>
        <dt>平台</dt>
        <dd>{{ app.platformLabel }}</dd>
        <dt>许可证</dt>
        <dd>GPL-3.0</dd>
        <dt>项目</dt>
        <dd class="links">
          <a
            v-for="link in aboutLinks"
            :key="link.url"
            href="#"
            @click.prevent="openLink(link.url)"
          >
            {{ link.label }}
          </a>
        </dd>
      </dl>
      <div class="muted mt-12" style="font-size: 12px">
        本项目为个人学习项目，不代表齐鲁理工学院官方立场。请仅使用本人账号，并遵守学校规定与平台条款。
      </div>
    </SectionBlock>
  </div>
</template>

<style scoped>
.path {
  max-width: 420px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  display: inline-block;
  vertical-align: middle;
}

.notes {
  margin-top: 8px;
  white-space: pre-wrap;
  font-size: 12.5px;
  color: var(--text-soft);
}

.links {
  display: flex;
  gap: 16px;
}
</style>
