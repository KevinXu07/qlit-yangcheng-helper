<script setup lang="ts">
import { computed, ref } from "vue";
import { NButton, NInput, useDialog, useMessage } from "naive-ui";

import PageHeader from "../components/PageHeader.vue";
import SectionBlock from "../components/SectionBlock.vue";
import StatusPill from "../components/StatusPill.vue";
import { errorText } from "../api/ipc";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";

const app = useAppStore();
const auth = useAuthStore();
const message = useMessage();
const dialog = useDialog();

const raw = ref("");
const resultText = ref("");
const resultTone = ref<"ok" | "warn" | "err">("ok");

const capture = computed(() => app.boot?.auth_capture);
const migration = computed(() => auth.migration);

async function importSession(): Promise<void> {
  if (!raw.value.trim()) {
    message.warning("请先粘贴 JSESSIONID");
    return;
  }
  try {
    const result = await auth.importSession(raw.value);
    resultText.value = result.detail;
    resultTone.value = result.valid ? "ok" : "warn";
    if (result.valid) {
      raw.value = "";
      message.success("登录凭据已导入并验证通过");
    } else {
      message.warning(result.detail);
    }
  } catch (error) {
    resultText.value = errorText(error);
    resultTone.value = "err";
    message.error(resultText.value);
  }
}

async function checkSession(): Promise<void> {
  try {
    const result = await auth.check();
    resultText.value = result.detail;
    resultTone.value = result.valid ? "ok" : "warn";
    if (result.valid) {
      message.success("登录有效");
    } else {
      message.warning(result.detail);
    }
  } catch (error) {
    resultText.value = errorText(error);
    resultTone.value = "err";
    message.error(resultText.value);
  }
}

async function loadSnapshot(): Promise<void> {
  try {
    await auth.loadSnapshot();
    message.success("已加载学期信息");
  } catch (error) {
    message.error(errorText(error));
  }
}

function clearSession(): void {
  dialog.warning({
    title: "清除登录凭据",
    content: "将从系统安全存储中删除 JSESSIONID。需要重新登录才能继续填写。",
    positiveText: "清除",
    negativeText: "取消",
    onPositiveClick: async () => {
      try {
        await auth.clear();
        resultText.value = "";
        message.success("凭据已清除");
      } catch (error) {
        message.error(errorText(error));
      }
    },
  });
}

function confirmStartCapture(): void {
  dialog.warning({
    title: "开始自动抓取",
    content:
      "将把系统代理临时设为 127.0.0.1，并在当前用户证书库安装本地 CA，仅解密 pass.qlit.edu.cn 的流量。结束或取消后恢复代理并移除证书。请先完全退出微信（含托盘）。",
    positiveText: "开始抓取",
    negativeText: "取消",
    onPositiveClick: async () => {
      try {
        await auth.startCapture();
      } catch (error) {
        message.error(errorText(error));
      }
    },
  });
}

async function stopCapture(): Promise<void> {
  try {
    await auth.stopCapture();
  } catch (error) {
    message.error(errorText(error));
  }
}

async function removeCa(): Promise<void> {
  try {
    const detail = await auth.removeCaptureCa();
    message.success(detail);
  } catch (error) {
    message.error(errorText(error));
  }
}

async function importLegacy(): Promise<void> {
  try {
    const result = await auth.importLegacy();
    resultText.value = result.detail;
    resultTone.value = result.valid ? "ok" : "warn";
    if (result.valid) {
      message.success("旧版 session 已验证并导入");
    } else {
      message.warning(result.detail);
    }
  } catch (error) {
    message.error(errorText(error));
  }
}

const recentRecords = computed(() =>
  [...(auth.snapshot?.records ?? [])]
    .sort((a, b) => b.rq.localeCompare(a.rq))
    .slice(0, 6),
);
</script>

<template>
  <div class="page">
    <PageHeader title="账号">
      <template #actions>
        <n-button
          size="small"
          :disabled="!auth.session.stored"
          :loading="auth.checking"
          @click="checkSession"
        >
          检查
        </n-button>
        <n-button size="small" :disabled="!auth.session.stored" @click="clearSession">
          清除凭据
        </n-button>
      </template>
    </PageHeader>

    <SectionBlock title="状态">
      <div class="plain-list">
        <div class="plain-row">
          <span>登录</span>
          <StatusPill
            :tone="auth.session.stored ? (auth.session.persisted ? 'ok' : 'warn') : 'idle'"
            :text="
              auth.session.stored
                ? auth.session.persisted
                  ? '已保存'
                  : '仅本次运行'
                : '未导入'
            "
          />
        </div>
        <div class="plain-row">
          <span>凭据</span>
          <span class="mono soft">{{ auth.session.masked ?? "—" }}</span>
        </div>
        <div class="plain-row">
          <span>存储</span>
          <span class="soft">{{ auth.session.backend || app.boot?.secure_store }}</span>
        </div>
      </div>
      <p v-if="resultText" class="note mt-12" :class="resultTone">{{ resultText }}</p>
      <p
        v-if="auth.session.stored && !auth.session.persisted"
        class="note warn mt-8"
      >
        安全存储不可用，凭据只在内存中，关闭应用后失效。
      </p>
    </SectionBlock>

    <SectionBlock title="导入 JSESSIONID">
      <ol class="steps">
        <li>浏览器登录 <span class="n-code">pass.qlit.edu.cn</span></li>
        <li>
          开发者工具 → 应用 → Cookie → 复制 <span class="n-code">JSESSIONID</span>
        </li>
        <li>粘贴到下面。可以只贴值，也可以贴整段 <span class="n-code">JSESSIONID=…</span></li>
      </ol>

      <n-input
        v-model:value="raw"
        type="password"
        show-password-on="click"
        placeholder="粘贴 JSESSIONID"
        class="mt-12 session-input"
        @keydown.enter.prevent="importSession"
      />
      <div class="row mt-10">
        <n-button type="primary" :loading="auth.importing" @click="importSession">
          验证并保存
        </n-button>
        <span class="muted">校验通过才写入安全存储。</span>
      </div>

      <div v-if="capture && !capture.blocked" class="mt-16">
        <div class="plain-list">
          <div class="plain-row">
            <span>自动抓取</span>
            <StatusPill
              :tone="
                auth.capturing
                  ? 'warn'
                  : auth.captureResult?.valid
                    ? 'ok'
                    : 'idle'
              "
              :text="
                auth.capturing
                  ? '进行中'
                  : auth.captureResult
                    ? auth.captureResult.valid
                      ? '已完成'
                      : '已结束'
                    : '未开始'
              "
            />
          </div>
        </div>
        <p class="note warn mt-12">
          将临时把系统代理设为 127.0.0.1，并在当前用户证书库安装本地 CA。只解密
          pass.qlit.edu.cn，其他流量直通；结束或取消后恢复设置并移除证书。
        </p>
        <p v-if="auth.captureDetail" class="muted mt-8">{{ auth.captureDetail }}</p>
        <div class="row mt-12">
          <n-button v-if="!auth.capturing" type="primary" @click="confirmStartCapture">
            开始抓取
          </n-button>
          <n-button v-else type="warning" @click="stopCapture">停止</n-button>
          <n-button
            v-if="capture.ca_installed"
            size="small"
            quaternary
            @click="removeCa"
          >
            清除抓取证书
          </n-button>
        </div>
        <p class="muted mt-8" style="font-size: 12px">
          开始前完全退出微信（含托盘），然后重新打开并在微服务中登录。
        </p>
      </div>
      <div v-else-if="capture" class="note warn mt-16">
        <strong>{{ capture.feature }}不可用。</strong>
        {{ capture.reason }}
        <ul class="alts" v-if="capture.alternatives.length">
          <li v-for="item in capture.alternatives" :key="item">{{ item }}</li>
        </ul>
      </div>
    </SectionBlock>

    <SectionBlock title="学期">
      <template #actions>
        <n-button
          size="tiny"
          :disabled="!auth.session.stored"
          :loading="auth.loadingSnapshot"
          @click="loadSnapshot"
        >
          重新加载
        </n-button>
      </template>
      <div v-if="auth.snapshot">
        <dl class="kv">
          <dt>学生</dt>
          <dd>{{ auth.snapshot.student || "—" }}</dd>
          <dt>学期</dt>
          <dd>{{ auth.snapshot.term || "—" }}</dd>
          <dt>类别</dt>
          <dd>{{ auth.snapshot.categories.join("、") || "—" }}</dd>
          <dt>已填记录</dt>
          <dd class="nums">{{ auth.snapshot.records.length }} 条</dd>
        </dl>
        <div v-if="recentRecords.length" class="mt-16">
          <p class="muted mb-12" style="font-size: 12px">最近记录</p>
          <div class="plain-list">
            <div
              v-for="record in recentRecords"
              :key="record.id || record.rq"
              class="plain-row"
            >
              <span class="mono">{{ record.rq }}</span>
              <span class="soft">{{ record.category }}</span>
              <span class="preview">{{ record.xwjl }}</span>
            </div>
          </div>
        </div>
      </div>
      <div v-else class="empty">导入凭据后加载。</div>
    </SectionBlock>

    <SectionBlock
      v-if="migration && (migration.legacy_session_present || migration.dpapi_present || migration.legacy_ai_key_present)"
      title="旧版数据"
    >
      <div v-if="migration.legacy_session_present" class="note mt-8">
        发现旧版明文 <span class="n-code">~/.campus_auth/session.txt</span>。可导入（先校验），导入后请自行删除该文件。
        <div class="mt-8">
          <n-button size="tiny" :loading="auth.importing" @click="importLegacy">
            导入旧版 session
          </n-button>
        </div>
      </div>
      <p v-if="migration.dpapi_present" class="note mt-8">
        发现旧 Windows DPAPI 凭据文件。本版不解密，请重新登录后导入。
      </p>
      <p v-if="migration.legacy_ai_key_present" class="note mt-8">
        旧版设置含明文 AI Key，出于安全考虑不自动导入，请在 AI 页重填。
      </p>
    </SectionBlock>

    <p class="note mt-16">
      凭据不进入日志与配置文件；日志写入前会对 Cookie、JWT、API Key 脱敏。公共设备上不要保存凭据。
    </p>
  </div>
</template>

<style scoped>
.steps {
  margin: 0;
  padding-left: 18px;
  display: flex;
  flex-direction: column;
  gap: 3px;
  color: var(--text-soft);
  font-size: 12.5px;
  line-height: 1.65;
}

.alts {
  margin: 5px 0 0;
  padding-left: 16px;
}

.session-input {
  width: 100%;
}

.mt-10 {
  margin-top: 10px;
}

.preview {
  color: var(--muted);
  font-size: 12px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 380px;
}
</style>
