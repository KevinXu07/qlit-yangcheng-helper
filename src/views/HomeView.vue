<script setup lang="ts">
import { computed } from "vue";
import { useRouter } from "vue-router";
import { NButton, NProgress, NSpin, useMessage } from "naive-ui";

import PageHeader from "../components/PageHeader.vue";
import SectionBlock from "../components/SectionBlock.vue";
import StatusPill from "../components/StatusPill.vue";
import { errorText } from "../api/ipc";
import { useAiStore } from "../stores/ai";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import { useLogsStore } from "../stores/logs";
import { useRecordsStore } from "../stores/records";

const app = useAppStore();
const auth = useAuthStore();
const ai = useAiStore();
const logs = useLogsStore();
const records = useRecordsStore();
const router = useRouter();
const message = useMessage();

const sessionText = computed(() => {
  if (!auth.session.stored) return "未导入";
  return auth.session.persisted ? "已保存到系统安全存储" : "仅本次运行有效";
});

const sessionTone = computed<"idle" | "ok" | "warn">(() => {
  if (!auth.session.stored) return "idle";
  return auth.session.persisted ? "ok" : "warn";
});

const taskLabel = computed(() => {
  const task = records.task;
  if (!task) return "空闲";
  switch (task.state) {
    case "running":
      return "正在填写";
    case "cancelling":
      return "正在停止";
    case "cancelled":
      return "已取消";
    case "done":
      return "已完成";
    case "error":
      return "失败";
  }
});

const taskTone = computed<"idle" | "ok" | "warn" | "err">(() => {
  const state = records.task?.state;
  if (state === "running" || state === "cancelling") return "warn";
  if (state === "done") return "ok";
  if (state === "error") return "err";
  return "idle";
});

const recentLogs = computed(() => logs.entries.slice(-6).reverse());

async function checkSession(): Promise<void> {
  try {
    const result = await auth.check();
    if (result.valid) {
      message.success("登录有效");
      await auth.loadSnapshot();
    } else {
      message.warning(result.detail);
    }
  } catch (error) {
    message.error(errorText(error));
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

async function stopTask(): Promise<void> {
  try {
    await records.cancel();
  } catch (error) {
    message.error(errorText(error));
  }
}
</script>

<template>
  <div class="page">
    <PageHeader title="首页">
      <template #actions>
        <n-button size="small" @click="router.push('/login')">账号</n-button>
        <n-button size="small" type="primary" @click="router.push('/records')">
          填写记录
        </n-button>
      </template>
    </PageHeader>

    <SectionBlock title="登录状态">
      <template #actions>
        <n-button size="tiny" :loading="auth.checking" @click="checkSession">
          检查
        </n-button>
      </template>
      <div class="plain-list">
        <div class="plain-row">
          <span>状态</span>
          <StatusPill :tone="sessionTone" :text="sessionText" />
        </div>
        <div class="plain-row">
          <span>凭据</span>
          <span class="mono soft">{{ auth.session.masked ?? "—" }}</span>
        </div>
        <div class="plain-row">
          <span>安全存储</span>
          <span class="soft">{{ auth.session.backend || app.boot?.secure_store || "—" }}</span>
        </div>
      </div>
      <p v-if="!auth.session.stored" class="note mt-12">
        尚未导入 JSESSIONID。先在浏览器登录学校系统，再在
        <a href="#/login">账号</a>
        页粘贴。
      </p>
    </SectionBlock>

    <SectionBlock title="学期">
      <template #actions>
        <n-button
          size="tiny"
          :disabled="!auth.session.stored"
          :loading="auth.loadingSnapshot"
          @click="loadSnapshot"
        >
          刷新
        </n-button>
      </template>
      <div v-if="auth.loadingSnapshot" class="empty">
        <n-spin size="small" /> 加载中…
      </div>
      <dl v-else-if="auth.snapshot" class="kv">
        <dt>学生</dt>
        <dd>{{ auth.snapshot.student || "—" }}</dd>
        <dt>学期</dt>
        <dd>{{ auth.snapshot.term || "—" }}</dd>
        <dt>类别</dt>
        <dd class="nums">{{ auth.snapshot.categories.length }} 个</dd>
        <dt>已填记录</dt>
        <dd class="nums">{{ auth.snapshot.records.length }} 条</dd>
      </dl>
      <div v-else class="empty">
        {{ auth.session.stored ? "未加载。点击“刷新”拉取。" : "导入凭据后显示。" }}
      </div>
    </SectionBlock>

    <SectionBlock title="填写任务">
      <template #actions>
        <n-button
          v-if="records.isRunning"
          size="tiny"
          type="warning"
          :loading="records.cancelling"
          @click="stopTask"
        >
          停止
        </n-button>
        <n-button v-else size="tiny" @click="router.push('/records')">去填写</n-button>
      </template>
      <div class="plain-list">
        <div class="plain-row">
          <span>状态</span>
          <StatusPill :tone="taskTone" :text="taskLabel" />
        </div>
        <div v-if="records.task" class="plain-row">
          <span>进度</span>
          <span class="grow" style="max-width: 340px">
            <n-progress
              type="line"
              :percentage="records.progress"
              :height="5"
              :show-indicator="false"
            />
          </span>
          <span class="mono muted nums">
            {{ records.task.done }} / {{ records.task.total }}
          </span>
        </div>
        <div v-if="records.task?.detail" class="plain-row">
          <span>结果</span>
          <span class="soft">{{ records.task.detail }}</span>
        </div>
      </div>
      <p v-if="records.summary" class="muted mt-8">
        上次：成功 {{ records.summary.ok }} · 失败 {{ records.summary.fail }} · 跳过
        {{ records.summary.skip }}
      </p>
    </SectionBlock>

    <SectionBlock title="AI">
      <template #actions>
        <n-button size="tiny" @click="router.push('/ai')">设置</n-button>
      </template>
      <div class="plain-row">
        <span>密钥</span>
        <StatusPill
          :tone="ai.keyStatus.stored ? 'ok' : 'idle'"
          :text="ai.keyStatus.stored ? '已保存' : '未保存'"
        />
      </div>
    </SectionBlock>

    <SectionBlock title="最近日志">
      <template #actions>
        <n-button size="tiny" @click="router.push('/logs')">全部</n-button>
      </template>
      <div v-if="!recentLogs.length" class="empty">无日志。</div>
      <div v-else class="logs">
        <div v-for="(entry, index) in recentLogs" :key="index" class="log-line">
          <span class="mono muted">{{ entry.ts.slice(11, 19) }}</span>
          <span class="lv" :class="`lv-${entry.level.toLowerCase()}`">{{ entry.level }}</span>
          <span class="msg">{{ entry.message }}</span>
        </div>
      </div>
    </SectionBlock>

    <p class="note mt-16">
      自动抓取已停用：旧版靠本地代理与根证书截取微信登录流量，本版只接受手动导入的本人
      JSESSIONID，见<a href="#/login">账号</a>页。
    </p>
  </div>
</template>

<style scoped>
.logs {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.log-line {
  display: flex;
  align-items: baseline;
  gap: 10px;
  font-size: 12px;
  line-height: 1.7;
}

.lv {
  width: 40px;
  flex-shrink: 0;
  font-family: var(--mono);
  font-size: 10.5px;
  color: var(--muted);
}

.lv-warn {
  color: var(--warn);
}

.lv-error {
  color: var(--err);
}

.msg {
  color: var(--text-soft);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
