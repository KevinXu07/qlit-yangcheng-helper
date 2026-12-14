<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from "vue";
import {
  NButton,
  NDatePicker,
  NInput,
  NInputNumber,
  NModal,
  NProgress,
  NSelect,
  NSwitch,
  NTag,
  useMessage,
} from "naive-ui";

import PageHeader from "../components/PageHeader.vue";
import SectionBlock from "../components/SectionBlock.vue";
import StatusPill from "../components/StatusPill.vue";
import { errorText, ipc } from "../api/ipc";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import { useRecordsStore } from "../stores/records";
import type { CampusRecord, DateMaterial, FillOptions, FillRequest } from "../types";
import { daysAgoTs, todayTs, tsFromYmd, ymdFromTs } from "../utils/date";

interface MaterialRow {
  id: number;
  date: number | null;
  notes: string;
  reflection: string;
  category: string;
}

const app = useAppStore();
const auth = useAuthStore();
const records = useRecordsStore();
const message = useMessage();

const form = reactive({
  range: [daysAgoTs(6), todayTs()] as [number, number] | null,
  categoryMode: "rotate-all" as FillOptions["category_mode"],
  fixed: "",
  subset: [] as string[],
  skipWeekend: false,
  forceOverride: false,
  confirmEach: true,
  exclude: "",
  interval: 1,
  retry: 1,
  notes: "",
  reflections: "",
});

const rows = ref<MaterialRow[]>([]);
let nextRowId = 1;

const recordQuery = ref("");

const previewText = reactive({ xwjl: "", zjfs: "" });
const editRecord = ref<CampusRecord | null>(null);
const editForm = reactive({ category: "", xwjl: "", zjfs: "" });
const savingRecord = ref(false);

const categories = computed(() => auth.snapshot?.categories ?? []);

const categoryOptions = computed(() =>
  categories.value.map((value) => ({ label: value, value })),
);

const filteredRecords = computed(() => {
  const list = [...(auth.snapshot?.records ?? [])].sort((a, b) =>
    b.rq.localeCompare(a.rq),
  );
  const query = recordQuery.value.trim();
  if (!query) return list;
  return list.filter(
    (record) =>
      record.rq.includes(query) ||
      record.category.includes(query) ||
      record.xwjl.includes(query),
  );
});

const rangeDays = computed(() => {
  if (!form.range) return 0;
  return Math.round((form.range[1] - form.range[0]) / 86400000) + 1;
});

const preview = computed(() => records.activePreview);

watch(
  () => preview.value?.seq,
  () => {
    previewText.xwjl = preview.value?.xwjl ?? "";
    previewText.zjfs = preview.value?.zjfs ?? "";
  },
);

onMounted(() => {
  const settings = app.settings;
  form.categoryMode = settings.category_mode;
  form.skipWeekend = settings.skip_weekend;
  form.forceOverride = settings.force_override;
  form.confirmEach = settings.confirm_each;
  form.exclude = settings.exclude_dates;
  form.interval = settings.interval;
  form.retry = settings.retry;
  if (settings.category_mode === "fixed") {
    form.fixed = settings.category_text;
  } else if (settings.category_mode === "rotate-subset") {
    form.subset = settings.category_text
      .split(/[,，;；\s]+/)
      .filter(Boolean);
  }
});

function onRange(value: number | [number, number] | null): void {
  if (Array.isArray(value)) {
    form.range = [value[0], value[1]];
  } else if (typeof value === "number") {
    form.range = [value, value];
  } else {
    form.range = null;
  }
}

function addRow(): void {
  rows.value = [
    ...rows.value,
    { id: nextRowId++, date: form.range?.[0] ?? null, notes: "", reflection: "", category: "" },
  ];
}

function removeRow(id: number): void {
  rows.value = rows.value.filter((row) => row.id !== id);
}

function buildRequest(): FillRequest {
  if (!form.range) {
    throw new Error("请选择日期范围");
  }
  const perDate: DateMaterial[] = rows.value
    .filter((row) => row.date !== null)
    .map((row) => ({
      date: ymdFromTs(row.date as number),
      notes: row.notes.trim(),
      reflection: row.reflection.trim(),
      category: row.category.trim(),
    }))
    .filter((row) => row.notes || row.reflection || row.category);

  return {
    options: {
      start: ymdFromTs(form.range[0]),
      end: ymdFromTs(form.range[1]),
      category_mode: form.categoryMode,
      fixed_category: form.categoryMode === "fixed" ? form.fixed : "",
      categories: form.categoryMode === "rotate-subset" ? form.subset : [],
      skip_weekend: form.skipWeekend,
      force_override: form.forceOverride,
      confirm_each: form.confirmEach,
      exclude_dates: form.exclude
        .split(/[,，;；\s]+/)
        .map((item) => item.trim())
        .filter(Boolean),
      submit_interval: form.interval,
      retry: form.retry,
      notes: form.notes.trim(),
      reflections: form.reflections.trim(),
      per_date: perDate,
      ai_key: "",
    },
  };
}

async function loadSnapshot(): Promise<void> {
  try {
    await auth.loadSnapshot();
    message.success("已同步学期与已有记录");
  } catch (error) {
    message.error(errorText(error));
  }
}

async function startFill(): Promise<void> {
  if (!form.range) {
    message.warning("请选择日期范围");
    return;
  }
  if (!form.notes.trim() && !rows.value.some((row) => row.notes.trim())) {
    message.warning("请填写你真实经历的活动素材");
    return;
  }
  if (!auth.snapshot) {
    try {
      await auth.loadSnapshot();
    } catch (error) {
      message.error(errorText(error));
      return;
    }
  }
  try {
    const result = await records.start(buildRequest());
    message.info(`任务已开始（日期范围 ${result.total} 天，已填日期将自动跳过）`);
  } catch (error) {
    message.error(errorText(error));
  }
}

async function stopFill(): Promise<void> {
  try {
    await records.cancel();
    message.info("已请求停止，正在等待当前请求结束");
  } catch (error) {
    message.error(errorText(error));
  }
}

async function resolvePreview(approved: boolean): Promise<void> {
  if (
    approved &&
    (!previewText.xwjl.trim() || !previewText.zjfs.trim())
  ) {
    message.warning("行为记录与总结反思都不能为空，请补充内容或选择跳过");
    return;
  }
  try {
    const ok = await records.resolvePreview(
      approved,
      previewText.xwjl,
      previewText.zjfs,
    );
    if (!ok) {
      message.warning("预览已失效或任务已结束");
    }
  } catch (error) {
    message.error(errorText(error));
  }
}

function openEdit(record: CampusRecord): void {
  editRecord.value = record;
  editForm.category = record.category;
  editForm.xwjl = record.xwjl;
  editForm.zjfs = record.zjfs;
}

async function saveEdit(): Promise<void> {
  if (!editRecord.value) return;
  if (!editForm.xwjl.trim() || !editForm.zjfs.trim()) {
    message.warning("行为记录与总结反思都不能为空");
    return;
  }
  savingRecord.value = true;
  try {
    await ipc.saveRecord({
      record_id: editRecord.value.id,
      rq: editRecord.value.rq,
      category: editForm.category.trim(),
      xwjl: editForm.xwjl.trim(),
      zjfs: editForm.zjfs.trim(),
    });
    message.success("记录已更新");
    editRecord.value = null;
    await auth.loadSnapshot();
  } catch (error) {
    message.error(errorText(error));
  } finally {
    savingRecord.value = false;
  }
}

const taskStateText = computed(() => {
  const state = records.task?.state;
  if (state === "running") return "正在填写";
  if (state === "cancelling") return "正在停止";
  if (state === "cancelled") return "已取消";
  if (state === "done") return "已完成";
  if (state === "error") return "失败";
  return "空闲";
});
</script>

<template>
  <div class="page">
    <PageHeader
      title="养成教育记录"
      description="按日期范围整理并提交你本人真实经历的活动记录。所有内容提交前都可检查与编辑。"
    >
      <template #actions>
        <n-button size="small" :loading="auth.loadingSnapshot" @click="loadSnapshot">
          同步记录
        </n-button>
        <n-button
          v-if="records.isRunning"
          size="small"
          type="warning"
          :loading="records.cancelling"
          @click="stopFill"
        >
          停止任务
        </n-button>
        <n-button
          v-else
          size="small"
          type="primary"
          :loading="records.starting"
          @click="startFill"
        >
          开始填写
        </n-button>
      </template>
    </PageHeader>

    <SectionBlock title="日期范围与选项">
      <div class="form-grid">
        <div>
          <span class="field-label">日期范围（最多 180 天）</span>
          <n-date-picker
            type="daterange"
            :value="form.range"
            clearable
            @update:value="onRange"
          />
        </div>
        <div>
          <span class="field-label">类别</span>
          <n-select
            v-model:value="form.categoryMode"
            :options="[
              { label: '轮转全部类别', value: 'rotate-all' },
              { label: '固定类别', value: 'fixed' },
              { label: '指定子集轮转', value: 'rotate-subset' },
            ]"
          />
        </div>
        <div v-if="form.categoryMode === 'fixed'">
          <span class="field-label">固定类别</span>
          <n-select
            v-model:value="form.fixed"
            filterable
            tag
            :options="categoryOptions"
            placeholder="选择或输入类别"
          />
        </div>
        <div v-if="form.categoryMode === 'rotate-subset'">
          <span class="field-label">轮转类别</span>
          <n-select
            v-model:value="form.subset"
            multiple
            filterable
            :options="categoryOptions"
            placeholder="选择若干类别"
          />
        </div>
        <div>
          <span class="field-label">排除日期（可选）</span>
          <n-input v-model:value="form.exclude" placeholder="如 2026-06-01, 2026-06-03" />
        </div>
        <div>
          <span class="field-label">提交间隔（秒）</span>
          <n-input-number
            v-model:value="form.interval"
            :min="0"
            :max="60"
            :step="0.5"
            style="width: 100%"
          />
        </div>
        <div>
          <span class="field-label">失败重试次数</span>
          <n-input-number
            v-model:value="form.retry"
            :min="0"
            :max="5"
            style="width: 100%"
          />
        </div>
      </div>

      <div class="switches mt-16">
        <label class="switch-row">
          <n-switch v-model:value="form.skipWeekend" size="small" />
          <span>跳过周六、周日</span>
        </label>
        <label class="switch-row">
          <n-switch v-model:value="form.forceOverride" size="small" />
          <span>覆盖已填记录（走更新接口）</span>
        </label>
        <label class="switch-row">
          <n-switch v-model:value="form.confirmEach" size="small" />
          <span>逐条确认后提交（推荐）</span>
        </label>
      </div>

      <div class="hint-line mt-12">
        范围共 <strong class="nums">{{ rangeDays }}</strong> 天 · 已填记录
        <strong class="nums">{{ auth.snapshot?.records.length ?? 0 }}</strong> 条 ·
        当前任务：<strong>{{ taskStateText }}</strong>
      </div>
    </SectionBlock>

    <SectionBlock
      title="真实活动素材"
      hint="应用只整理你提供的素材。未配置 AI 时，活动素材与反思素材都会按原文提交。"
    >
      <div class="notice warn">
        <div>
          请只填写你本人真实经历的活动。AI 不会虚构事件；没有素材的日期会直接跳过并提示，而不是生成内容。
        </div>
      </div>

      <div class="grid-2 mt-16">
        <div>
          <span class="field-label">活动素材（逐日套用）</span>
          <n-input
            v-model:value="form.notes"
            type="textarea"
            :autosize="{ minRows: 4, maxRows: 10 }"
            placeholder="例：上午参加了学院组织的主题党日活动，观看了专题片并参与讨论。"
          />
        </div>
        <div>
          <span class="field-label">反思素材（未配置 AI 时必填）</span>
          <n-input
            v-model:value="form.reflections"
            type="textarea"
            :autosize="{ minRows: 4, maxRows: 10 }"
            placeholder="例：对党史有了更具体的认识，意识到理论学习需要结合日常行动。"
          />
        </div>
      </div>

      <div class="mt-16">
        <div class="row-between">
          <span class="field-label" style="margin: 0">按日期覆盖（可选）</span>
          <n-button size="tiny" @click="addRow">添加日期</n-button>
        </div>
        <div v-if="!rows.length" class="empty">没有按日覆盖，全部日期使用上方共享素材</div>
        <div v-for="row in rows" :key="row.id" class="material-row">
          <n-date-picker
            :value="row.date"
            type="date"
            style="width: 150px"
            @update:value="(value: number | null) => (row.date = value)"
          />
          <n-input v-model:value="row.notes" placeholder="当天活动素材" />
          <n-input v-model:value="row.reflection" placeholder="当天反思素材" />
          <n-input v-model:value="row.category" placeholder="类别（可空）" style="width: 150px" />
          <n-button size="tiny" quaternary @click="removeRow(row.id)">移除</n-button>
        </div>
      </div>
    </SectionBlock>

    <SectionBlock
      title="已有记录"
      :hint="`已加载 ${auth.snapshot?.records.length ?? 0} 条记录，可直接编辑后更新。`"
    >
      <template #actions>
        <n-input
          v-model:value="recordQuery"
          size="small"
          placeholder="搜索日期 / 类别 / 内容"
          style="width: 220px"
        />
      </template>
      <div v-if="!auth.snapshot" class="empty">请先在“账号”页导入登录凭据并加载学期信息</div>
      <div v-else-if="!filteredRecords.length" class="empty">没有匹配的记录</div>
      <div v-else class="table-wrap">
        <table class="table">
          <thead>
            <tr>
              <th style="width: 104px">日期</th>
              <th style="width: 120px">类别</th>
              <th>行为记录</th>
              <th style="width: 72px">操作</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="record in filteredRecords" :key="record.id || record.rq">
              <td class="mono">{{ record.rq }}</td>
              <td>{{ record.category }}</td>
              <td class="clip">{{ record.xwjl }}</td>
              <td>
                <n-button size="tiny" quaternary @click="openEdit(record)">编辑</n-button>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </SectionBlock>

    <SectionBlock v-if="records.task" title="任务运行">
      <div class="row-between">
        <StatusPill
          :tone="
            records.task.state === 'error'
              ? 'err'
              : records.task.state === 'done'
                ? 'ok'
                : records.task.state === 'cancelled'
                  ? 'idle'
                  : 'warn'
          "
          :text="taskStateText"
        />
        <span class="mono muted nums">
          {{ records.task.done }} / {{ records.task.total }}
        </span>
      </div>
      <n-progress
        type="line"
        :percentage="records.progress"
        :height="6"
        :show-indicator="false"
        class="mt-12"
      />
      <div v-if="records.task.detail" class="muted mt-8">{{ records.task.detail }}</div>

      <div v-if="records.summary" class="summary mt-16">
        <div class="stat"><span class="num ok">{{ records.summary.ok }}</span><span>成功</span></div>
        <div class="stat"><span class="num err">{{ records.summary.fail }}</span><span>失败</span></div>
        <div class="stat"><span class="num">{{ records.summary.skip }}</span><span>跳过</span></div>
        <div class="stat"><span class="num">{{ records.summary.total }}</span><span>总计</span></div>
      </div>

      <div v-if="records.summary?.days.length" class="result-list mt-12">
        <div v-for="(day, index) in records.summary.days" :key="index" class="result-row">
          <span class="dot" :class="day.status === 'ok' ? 'ok' : day.status === 'fail' ? 'err' : 'warn'" />
          <span class="mono">{{ day.rq }}</span>
          <span class="soft">{{ day.category }}</span>
          <span class="result-msg">{{ day.message || (day.status === "ok" ? "已提交" : "") }}</span>
        </div>
      </div>
    </SectionBlock>

    <n-modal
      :show="!!preview"
      preset="card"
      :bordered="false"
      title="确认记录内容"
      style="width: 680px"
      :closable="false"
      :mask-closable="false"
    >
      <template v-if="preview">
        <div class="row-between">
          <div class="row">
            <span class="mono">{{ preview.rq }}</span>
            <n-tag size="small" :bordered="false">{{ preview.category }}</n-tag>
            <n-tag size="small" :bordered="false" :type="preview.source === 'ai' ? 'info' : 'default'">
              {{ preview.source === "ai" ? "AI 润色" : "原始素材" }}
            </n-tag>
          </div>
          <span class="muted">待确认 {{ records.previews.length }} 条</span>
        </div>

        <div class="mt-16">
          <span class="field-label">行为记录</span>
          <n-input v-model:value="previewText.xwjl" type="textarea" :autosize="{ minRows: 4, maxRows: 10 }" />
        </div>
        <div class="mt-12">
          <span class="field-label">总结反思</span>
          <n-input v-model:value="previewText.zjfs" type="textarea" :autosize="{ minRows: 3, maxRows: 8 }" />
        </div>
        <div class="muted mt-8">
          提交前请核对内容是否与你的真实经历一致。修改只会用于本次提交。
        </div>
      </template>
      <template #footer>
        <div class="row-between">
          <n-button @click="resolvePreview(false)">跳过</n-button>
          <n-button type="primary" @click="resolvePreview(true)">确认并提交</n-button>
        </div>
      </template>
    </n-modal>

    <n-modal
      :show="!!editRecord"
      preset="card"
      :bordered="false"
      :title="editRecord ? `编辑 ${editRecord.rq} 的记录` : '编辑记录'"
      style="width: 660px"
      @update:show="(value: boolean) => { if (!value) editRecord = null }"
    >
      <div class="row">
        <span class="muted">日期</span>
        <span class="mono">{{ editRecord?.rq }}</span>
      </div>
      <div class="mt-12">
        <span class="field-label">类别</span>
        <n-input v-model:value="editForm.category" />
      </div>
      <div class="mt-12">
        <span class="field-label">行为记录</span>
        <n-input v-model:value="editForm.xwjl" type="textarea" :autosize="{ minRows: 4, maxRows: 10 }" />
      </div>
      <div class="mt-12">
        <span class="field-label">总结反思</span>
        <n-input v-model:value="editForm.zjfs" type="textarea" :autosize="{ minRows: 3, maxRows: 8 }" />
      </div>
      <template #footer>
        <div class="row" style="justify-content: flex-end">
          <n-button @click="editRecord = null">取消</n-button>
          <n-button type="primary" :loading="savingRecord" @click="saveEdit">保存</n-button>
        </div>
      </template>
    </n-modal>
  </div>
</template>

<style scoped>
.form-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 16px 18px;
}

.switches {
  display: flex;
  flex-wrap: wrap;
  gap: 10px 24px;
}

.switch-row {
  display: flex;
  align-items: center;
  gap: 9px;
  font-size: 13px;
  color: var(--text-soft);
  cursor: pointer;
}

.hint-line {
  font-size: 12.5px;
  color: var(--muted);
}

.material-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 8px;
}

.table-wrap {
  border: 1px solid var(--border);
  border-radius: var(--radius);
  overflow: auto;
  max-height: 420px;
}

.table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12.5px;
}

.table th {
  position: sticky;
  top: 0;
  background: var(--surface-2);
  text-align: left;
  font-weight: 500;
  color: var(--muted);
  padding: 8px 12px;
  border-bottom: 1px solid var(--border);
  z-index: 1;
}

.table td {
  padding: 8px 12px;
  border-bottom: 1px solid var(--border);
  vertical-align: top;
}

.table tr:last-child td {
  border-bottom: none;
}

.table .clip {
  max-width: 520px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--muted);
}

.summary {
  display: flex;
  gap: 32px;
}

.stat {
  display: flex;
  align-items: baseline;
  gap: 6px;
  font-size: 12.5px;
  color: var(--muted);
}

.stat .num {
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
  font-variant-numeric: tabular-nums;
}

.stat .num.ok {
  color: var(--ok);
}

.stat .num.err {
  color: var(--err);
}

.result-list {
  max-height: 260px;
  overflow: auto;
  border-top: 1px solid var(--border);
}

.result-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 0;
  font-size: 12.5px;
  border-bottom: 1px solid var(--border);
}

.result-msg {
  color: var(--muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  flex: 1;
}

@media (max-width: 1000px) {
  .form-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
</style>
