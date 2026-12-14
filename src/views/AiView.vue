<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from "vue";
import {
  NButton,
  NDatePicker,
  NInput,
  NInputNumber,
  NSelect,
  NSwitch,
  useMessage,
} from "naive-ui";

import PageHeader from "../components/PageHeader.vue";
import SectionBlock from "../components/SectionBlock.vue";
import { errorText } from "../api/ipc";
import { useAiStore } from "../stores/ai";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import type { GeneratedContent } from "../types";
import { todayTs, ymdFromTs } from "../utils/date";

const app = useAppStore();
const auth = useAuthStore();
const ai = useAiStore();
const message = useMessage();

const form = reactive({
  base: "",
  model: "",
  key: "",
  remember: true,
  style: "正式",
  xwjlMin: 150,
  xwjlMax: 250,
  zjfsMin: 120,
  zjfsMax: 200,
  prompt: "",
});

const saving = ref(false);
const previewDate = ref<number>(todayTs());
const previewCategory = ref("");
const previewMaterial = ref("");
const previewReflection = ref("");
const generated = ref<GeneratedContent | null>(null);

const styleOptions = ["正式", "简洁", "生动", "朴实"].map((value) => ({
  label: value,
  value,
}));

const categoryOptions = computed(() =>
  (auth.snapshot?.categories ?? []).map((value) => ({ label: value, value })),
);

watch(
  () => auth.snapshot?.categories,
  (categories) => {
    if (!previewCategory.value && categories?.length) {
      previewCategory.value = categories[0];
    }
  },
);

onMounted(() => {
  const settings = app.settings;
  form.base = settings.ai_base;
  form.model = settings.ai_model;
  form.style = settings.ai_style;
  form.xwjlMin = settings.xwjl_min;
  form.xwjlMax = settings.xwjl_max;
  form.zjfsMin = settings.zjfs_min;
  form.zjfsMax = settings.zjfs_max;
  form.prompt = settings.prompt_template;
  form.remember = settings.remember_ai_key;
  previewCategory.value = auth.snapshot?.categories[0] ?? "";
});

async function save(): Promise<void> {
  if (form.xwjlMin > form.xwjlMax || form.zjfsMin > form.zjfsMax) {
    message.warning("最小字数不能大于最大字数");
    return;
  }
  if (form.key.trim() && (!form.base.trim() || !form.model.trim())) {
    message.warning("已填写 API Key 时，请同时填写 API Base 与模型");
    return;
  }
  saving.value = true;
  try {
    await app.saveSettings({
      ai_base: form.base.trim(),
      ai_model: form.model.trim(),
      ai_style: form.style,
      xwjl_min: form.xwjlMin,
      xwjl_max: form.xwjlMax,
      zjfs_min: form.zjfsMin,
      zjfs_max: form.zjfsMax,
      prompt_template: form.prompt,
      remember_ai_key: form.remember,
    });
    if (form.key.trim()) {
      const status = await ai.saveKey(form.key.trim(), form.remember);
      form.key = "";
      message.success(
        status.persisted
          ? "AI 配置已保存，Key 已写入系统安全存储"
          : "AI 配置已保存，Key 仅本次运行有效",
      );
    } else {
      message.success("AI 配置已保存");
    }
    await app.load();
  } catch (error) {
    message.error(errorText(error));
  } finally {
    saving.value = false;
  }
}

async function test(): Promise<void> {
  try {
    const result = await ai.test(form.key.trim() || undefined);
    if (result.connected) {
      message.success(result.detail);
    } else {
      message.warning(result.detail);
    }
  } catch (error) {
    message.error(errorText(error));
  }
}

async function fetchModels(): Promise<void> {
  try {
    await ai.fetchModels(form.key.trim() || undefined);
    if (ai.models.length) {
      message.success(`已获取 ${ai.models.length} 个模型`);
    } else {
      message.warning("未获取到模型列表，请检查 Base URL 与 Key");
    }
  } catch (error) {
    message.error(errorText(error));
  }
}

async function clearKey(): Promise<void> {
  try {
    await ai.clearKey();
    form.key = "";
    message.success("AI Key 已清除");
  } catch (error) {
    message.error(errorText(error));
  }
}

async function generate(): Promise<void> {
  if (!previewCategory.value.trim()) {
    message.warning("请填写类别");
    return;
  }
  if (!previewMaterial.value.trim()) {
    message.warning("请填写真实活动素材");
    return;
  }
  try {
    generated.value = await ai.generate({
      category: previewCategory.value.trim(),
      rq: ymdFromTs(previewDate.value),
      material: previewMaterial.value,
      reflection: previewReflection.value,
      ai_key: form.key.trim(),
    });
    message.success(
      generated.value.source === "ai" ? "AI 预览已生成" : "已按原始素材生成预览",
    );
  } catch (error) {
    message.error(errorText(error));
  }
}

const modelOptions = computed(() =>
  ai.models.map((value) => ({ label: value, value })),
);
</script>

<template>
  <div class="page">
    <PageHeader title="AI 设置">
      <template #actions>
        <n-button size="small" :loading="ai.testing" @click="test">测试连接</n-button>
        <n-button size="small" type="primary" :loading="saving" @click="save">
          保存
        </n-button>
      </template>
    </PageHeader>

    <SectionBlock title="服务">
      <div class="set-row">
        <span class="set-label">API Base</span>
        <div class="set-control">
          <n-input
            v-model:value="form.base"
            placeholder="https://api.openai.com/v1"
            :input-props="{ autocomplete: 'off' }"
          />
        </div>
        <span class="set-note">须为 HTTPS；本机调试可用 http://localhost。</span>
      </div>

      <div class="set-row">
        <span class="set-label">模型</span>
        <div class="set-control row">
          <n-select
            v-model:value="form.model"
            filterable
            tag
            :options="modelOptions"
            placeholder="gpt-4o-mini"
            class="grow"
          />
          <n-button :loading="ai.loadingModels" @click="fetchModels">获取列表</n-button>
        </div>
      </div>

      <div class="set-row">
        <span class="set-label">API Key</span>
        <div class="set-control">
          <n-input
            v-model:value="form.key"
            type="password"
            show-password-on="click"
            :placeholder="
              ai.keyStatus.stored
                ? `已保存 ${ai.keyStatus.masked ?? ''}，留空不改`
                : '粘贴 API Key'
            "
            :input-props="{ autocomplete: 'new-password' }"
          />
        </div>
      </div>

      <div class="set-row align-center">
        <span class="set-label">记住密钥</span>
        <div class="set-control row">
          <n-switch v-model:value="form.remember" size="small" />
          <span class="muted">
            {{ ai.keyStatus.backend || app.boot?.secure_store }}
          </span>
          <span v-if="ai.keyStatus.stored" class="muted">
            · {{ ai.keyStatus.persisted ? "已持久化" : "仅本次运行" }}
          </span>
          <span class="grow" />
          <n-button v-if="ai.keyStatus.stored" size="tiny" quaternary @click="clearKey">
            清除
          </n-button>
        </div>
      </div>

      <div class="set-row">
        <span class="set-label">风格</span>
        <div class="set-control" style="max-width: 220px">
          <n-select v-model:value="form.style" :options="styleOptions" />
        </div>
      </div>

      <div class="set-row align-center">
        <span class="set-label">行为记录字数</span>
        <div class="set-control row">
          <n-input-number v-model:value="form.xwjlMin" :min="1" :max="2000" style="width: 120px" />
          <span class="muted">至</span>
          <n-input-number v-model:value="form.xwjlMax" :min="1" :max="2000" style="width: 120px" />
        </div>
      </div>

      <div class="set-row align-center">
        <span class="set-label">总结反思字数</span>
        <div class="set-control row">
          <n-input-number v-model:value="form.zjfsMin" :min="1" :max="2000" style="width: 120px" />
          <span class="muted">至</span>
          <n-input-number v-model:value="form.zjfsMax" :min="1" :max="2000" style="width: 120px" />
        </div>
      </div>

      <div class="set-row">
        <span class="set-label">提示词</span>
        <div class="set-control">
          <n-input
            v-model:value="form.prompt"
            type="textarea"
            :autosize="{ minRows: 5, maxRows: 14 }"
            placeholder="留空用内置模板。占位符：{category} {rq} {style} {material} {reflection}"
          />
        </div>
        <span class="set-note">自定义模板缺少素材占位符时会自动补上，并附加真实性约束。</span>
      </div>

      <p v-if="ai.testResult" class="note mt-16" :class="ai.testResult.connected ? 'ok' : 'warn'">
        {{ ai.testResult.detail }}
      </p>
    </SectionBlock>

    <SectionBlock title="预览">
      <div class="set-row align-center">
        <span class="set-label">日期</span>
        <div class="set-control" style="max-width: 220px">
          <n-date-picker v-model:value="previewDate" type="date" style="width: 100%" />
        </div>
      </div>
      <div class="set-row">
        <span class="set-label">类别</span>
        <div class="set-control" style="max-width: 320px">
          <n-select
            v-model:value="previewCategory"
            filterable
            tag
            :options="categoryOptions"
            placeholder="选择或输入"
          />
        </div>
      </div>

      <div class="mt-12">
        <span class="field-label">活动素材</span>
        <n-input
          v-model:value="previewMaterial"
          type="textarea"
          :autosize="{ minRows: 4, maxRows: 10 }"
          placeholder="只写实际发生的事"
        />
      </div>
      <div class="mt-12">
        <span class="field-label">反思素材（可选）</span>
        <n-input
          v-model:value="previewReflection"
          type="textarea"
          :autosize="{ minRows: 3, maxRows: 8 }"
          placeholder="感受与不足"
        />
      </div>

      <div class="row mt-12">
        <n-button type="primary" :loading="ai.previewing" @click="generate">
          生成
        </n-button>
        <span class="muted">不提交。未配置 AI 时返回原文。</span>
      </div>

      <div v-if="generated" class="mt-20">
        <p class="muted" style="font-size: 12px">
          {{ generated.source === "ai" ? "AI 润色结果" : "原始素材" }} · 未提交
        </p>
        <p v-for="warning in generated.warnings" :key="warning" class="note warn mt-8">
          {{ warning }}
        </p>
        <p class="out-label mt-16">行为记录</p>
        <div class="output">{{ generated.xwjl }}</div>
        <p class="out-label mt-12">总结反思</p>
        <div class="output">{{ generated.zjfs }}</div>
      </div>
    </SectionBlock>

    <p class="note mt-16">
      AI 请求只发送主题、日期与素材，不包含账号、Cookie 或 Session。
    </p>
  </div>
</template>

<style scoped>
.mt-20 {
  margin-top: 20px;
}

.out-label {
  font-size: 12px;
  color: var(--muted);
  margin-bottom: 4px;
}

.output {
  padding-left: 12px;
  border-left: 2px solid var(--border-strong);
  font-size: 13px;
  line-height: 1.75;
  white-space: pre-wrap;
  color: var(--text-soft);
}
</style>
