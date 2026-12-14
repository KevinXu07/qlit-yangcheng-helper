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
    <PageHeader
      title="账号"
      description="管理校园系统登录状态。凭据仅保存在本机系统安全存储中。"
    >
      <template #actions>
        <n-button
          size="small"
          :disabled="!auth.session.stored"
          :loading="auth.checking"
          @click="checkSession"
        >
          检查有效性
        </n-button>
        <n-button size="small" :disabled="!auth.session.stored" @click="clearSession">
          清除凭据
        </n-button>
      </template>
    </PageHeader>

    <SectionBlock title="当前状态">
      <div class="plain-list">
        <div class="plain-row">
          <span>登录状态</span>
          <StatusPill
            :tone="auth.session.stored ? (auth.session.persisted ? 'ok' : 'warn') : 'idle'"
            :text="
              auth.session.stored
                ? auth.session.persisted
                  ? '已保存'
                  : '仅本次运行有效'
                : '未导入'
            "
          />
        </div>
        <div class="plain-row">
          <span>凭据</span>
          <span class="mono soft">{{ auth.session.masked ?? "—" }}</span>
        </div>
        <div class="plain-row">
          <span>存储后端</span>
          <span class="soft">{{ auth.session.backend || app.boot?.secure_store }}</span>
        </div>
      </div>
      <div v-if="resultText" class="notice mt-12" :class="resultTone">
        {{ resultText }}
      </div>
      <div v-if="auth.session.stored && !auth.session.persisted" class="notice warn mt-12">
        系统安全存储不可用，凭据只保存在内存中，关闭应用后需要重新导入。
      </div>
    </SectionBlock>

    <SectionBlock
      title="导入 JSESSIONID"
      hint="只接受你本人在浏览器中登录后产生的凭据，不会拦截任何第三方应用的流量。"
    >
      <div class="steps">
        <div class="step"><span class="n">1</span> 在你的浏览器中打开并登录学校系统（pass.qlit.edu.cn）。</div>
        <div class="step">
          <span class="n">2</span>
          打开浏览器开发者工具 → Application/存储 → Cookies → 复制
          <span class="n-code">JSESSIONID</span> 的值。
        </div>
        <div class="step">
          <span class="n">3</span>
          粘贴到下方输入框。可以只粘贴值，也可以粘贴整段
          <span class="n-code">JSESSIONID=…</span>。
        </div>
      </div>

      <n-input
        v-model:value="raw"
        type="password"
        show-password-on="click"
        placeholder="粘贴 JSESSIONID"
        class="mt-12 session-input"
        @keydown.enter.prevent="importSession"
      />
      <div class="row mt-12">
        <n-button type="primary" :loading="auth.importing" @click="importSession">
          验证并保存
        </n-button>
        <span class="muted">验证通过后才会写入系统安全存储。</span>
      </div>

      <div v-if="capture" class="notice warn mt-16">
        <div>
          <strong>{{ capture.feature }}已停用</strong><br />
          {{ capture.reason }}
          <ul class="alts">
            <li v-for="item in capture.alternatives" :key="item">{{ item }}</li>
          </ul>
        </div>
      </div>
    </SectionBlock>

    <SectionBlock title="学期信息">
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
          <dd>{{ auth.snapshot.student || "（接口未返回姓名）" }}</dd>
          <dt>当前学期</dt>
          <dd>{{ auth.snapshot.term || "—" }}</dd>
          <dt>好习惯类别</dt>
          <dd>{{ auth.snapshot.categories.join("、") || "—" }}</dd>
          <dt>已填记录</dt>
          <dd class="nums">{{ auth.snapshot.records.length }} 条</dd>
        </dl>
        <div v-if="recentRecords.length" class="mt-16">
          <div class="muted mb-12">最近记录</div>
          <div class="plain-list">
            <div v-for="record in recentRecords" :key="record.id || record.rq" class="plain-row">
              <span class="mono">{{ record.rq }}</span>
              <span class="soft">{{ record.category }}</span>
              <span class="preview">{{ record.xwjl }}</span>
            </div>
          </div>
        </div>
      </div>
      <div v-else class="empty">导入凭据后加载学期信息</div>
    </SectionBlock>

    <SectionBlock
      v-if="migration && (migration.legacy_session_present || migration.dpapi_present || migration.legacy_ai_key_present)"
      title="旧版数据"
      hint="旧版文件不会被自动删除或自动导入。"
    >
      <div v-if="migration.legacy_session_present" class="notice mt-8">
        <div>
          检测到旧版明文 <span class="n-code">~/.campus_auth/session.txt</span>。
          可选择导入（会先校验）；导入后建议自行删除该文件。
          <div class="mt-8">
            <n-button size="tiny" :loading="auth.importing" @click="importLegacy">
              导入旧版 session
            </n-button>
          </div>
        </div>
      </div>
      <div v-if="migration.dpapi_present" class="notice mt-8">
        检测到旧 Windows 版 DPAPI 凭据文件。本版不解密 DPAPI，请重新登录后手动导入。
      </div>
      <div v-if="migration.legacy_ai_key_present" class="notice mt-8">
        旧版设置中含有明文 AI Key，出于安全考虑不会自动导入，请在 AI 设置页重新填写。
      </div>
    </SectionBlock>

    <div class="notice mt-16">
      <div>
        凭据不会写入日志、配置文件或命令行参数；日志系统会在写入前对 Cookie、JWT、API Key
        做脱敏。请勿在公共设备上保存凭据。
      </div>
    </div>
  </div>
</template>

<style scoped>
.steps {
  display: flex;
  flex-direction: column;
  gap: 7px;
  font-size: 12.5px;
  color: var(--text-soft);
}

.step {
  display: flex;
  gap: 8px;
}

.n {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 17px;
  height: 17px;
  margin-top: 2px;
  border: 1px solid var(--border-strong);
  border-radius: 50%;
  font-size: 10.5px;
  color: var(--muted);
  flex-shrink: 0;
}

.alts {
  margin: 6px 0 0;
  padding-left: 18px;
}

.session-input {
  width: 100%;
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
