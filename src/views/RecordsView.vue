<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from "vue";
import { useRoute } from "vue-router";
import {
  NButton,
  NDatePicker,
  NInput,
  NInputNumber,
  NModal,
  NProgress,
  NSelect,
  NSwitch,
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
const route = useRoute();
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

  // 总览页跳转预选：?date=YYYY-MM-DD&category=类别
  const presetDate = route.query.date;
  if (typeof presetDate === "string") {
    const ts = tsFromYmd(presetDate);
    if (ts !== null) {
      form.range = [ts, ts];
    }
  }
  const presetCategory = route.query.category;
  if (typeof presetCategory === "string" && presetCategory) {
    form.categoryMode = "fixed";
    form.fixed = presetCategory;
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
    <PageHeader title="记录">
      <template #actions>
        <n-button size="small" :loading="auth.loadingSnapshot" @click="loadSnapshot">
          同步
        </n-button>
        <n-button
          v-if="records.isRunning"
          size="small"
          type="warning"
          :loading="records.cancelling"
          @click="stopFill"
        >
          停止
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

    <SectionBlock title="参数">
      <div class="set-row align-center">
        <span class="set-label">日期范围</span>
        <div class="set-control row">
          <n-date-picker
            type="daterange"
            :value="form.range"
            clearable
            @update:value="onRange"
          />
          <span class="muted">最多 180 天</span>
        </div>
      </div>

      <div class="set-row">
        <span class="set-label">类别</span>
        <div class="set-control" style="max-width: 240px">
          <n-select
            v-model:value="form.categoryMode"
            :options="[
              { label: '全部轮转', value: 'rotate-all' },
              { label: '固定', value: 'fixed' },
              { label: '子集轮转', value: 'rotate-subset' },
            ]"
          />
        </div>
      </div>

      <div v-if="form.categoryMode === 'fixed'" class="set-row">
        <span class="set-label">固定类别</span>
        <div class="set-control" style="max-width: 320px">
          <n-select
            v-model:value="form.fixed"
            filterable
            tag
            :options="categoryOptions"
            placeholder="选择或输入"
          />
        </div>
      </div>

      <div v-if="form.categoryMode === 'rotate-subset'" class="set-row">
        <span class="set-label">轮转类别</span>
        <div class="set-control">
          <n-select
            v-model:value="form.subset"
            multiple
            filterable
            :options="categoryOptions"
            placeholder="选择若干类别"
          />
        </div>
      </div>

      <div class="set-row">
        <span class="set-label">排除日期</span>
        <div class="set-control">
          <n-input v-model:value="form.exclude" placeholder="2026-06-01, 2026-06-03" />
        </div>
      </div>

      <div class="set-row align-center">
        <span class="set-label">提交间隔</span>
        <div class="set-control row">
          <n-input-number
            v-model:value="form.interval"
            :min="0"
            :max="60"
            :step="0.5"
            style="width: 140px"
          />
          <span class="muted">秒</span>
        </div>
      </div>

      <div class="set-row align-center">
        <span class="set-label">失败重试</span>
        <div class="set-control row">
          <n-input-number
            v-model:value="form.retry"
            :min="0"
            :max="5"
            style="width: 140px"
          />
          <span class="muted">次</span>
        </div>
      </div>

      <div class="set-row align-center">
        <span class="set-label">跳过周末</span>
        <div class="set-control">
          <n-switch v-model:value="form.skipWeekend" size="small" />
        </div>
      </div>

      <div class="set-row align-center">
        <span class="set-label">覆盖已填</span>
        <div class="set-control row">
          <n-switch v-model:value="form.forceOverride" size="small" />
          <span class="muted">用更新接口覆盖已有记录</span>
        </div>
      </div>

      <div class="set-row align-center">
        <span class="set-label">逐条确认</span>
        <div class="set-control row">
          <n-switch v-model:value="form.confirmEach" size="small" />
          <span class="muted">每条生成后停下等你确认</span>
        </div>
      </div>

      <p class="muted mt-12" style="font-size: 12px">
        范围 {{ rangeDays }} 天 · 已填 {{ auth.snapshot?.records.length ?? 0 }} 条 · 任务{{
          taskStateText
        }}
      </p>
    </SectionBlock>

    <SectionBlock title="素材">
      <p class="note warn">
        只填本人真实经历。AI 不补写不存在的事件；无素材的日期会跳过，不生成内容。
      </p>

      <div class="mt-16">
        <span class="field-label">活动（全部日期）</span>
        <n-input
          v-model:value="form.notes"
          type="textarea"
          :autosize="{ minRows: 4, maxRows: 10 }"
          placeholder="例：上午参加了学院组织的主题党日活动，观看了专题片并参与讨论。"
        />
      </div>
      <div class="mt-12">
        <span class="field-label">反思（无 AI 时必填）</span>
        <n-input
          v-model:value="form.reflections"
          type="textarea"
          :autosize="{ minRows: 4, maxRows: 10 }"
          placeholder="例：对党史有了更具体的认识，意识到理论学习需要结合日常行动。"
        />
      </div>

      <div class="mt-16">
        <div class="row-between">
          <span class="muted" style="font-size: 12px">按日期覆盖</span>
          <n-button size="tiny" @click="addRow">添加</n-button>
        </div>
        <div v-if="!rows.length" class="empty">无。全部日期使用上面两段素材。</div>
        <div v-for="row in rows" :key="row.id" class="material-row">
          <n-date-picker
            :value="row.date"
            type="date"
            style="width: 150px"
            @update:value="(value: number | null) => (row.date = value)"
          />
          <n-input v-model:value="row.notes" placeholder="当天活动" />
          <n-input v-model:value="row.reflection" placeholder="当天反思" />
          <n-input v-model:value="row.category" placeholder="类别" style="width: 140px" />
          <n-button size="tiny" quaternary @click="removeRow(row.id)">移除</n-button>
        </div>
      </div>
    </SectionBlock>

    <SectionBlock title="已有记录">
      <template #actions>
        <n-input
          v-model:value="recordQuery"
          size="small"
          placeholder="搜索日期 / 类别 / 内容"
          style="width: 220px"
        />
      </template>
      <div v-if="!auth.snapshot" class="empty">先在账号页导入凭据并加载。</div>
      <div v-else-if="!filteredRecords.length" class="empty">无匹配记录。</div>
      <div v-else class="table-wrap">
        <table class="table">
          <thead>
            <tr>
              <th style="width: 104px">日期</th>
              <th style="width: 120px">类别</th>
              <th>行为记录</th>
              <th style="width: 64px"></th>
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

    <SectionBlock v-if="records.task" title="任务">
      <div class="plain-list">
        <div class="plain-row">
          <span>状态</span>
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
        </div>
        <div class="plain-row">
          <span>进度</span>
          <span class="grow" style="max-width: 340px">
            <n-progress
              type="line"
              :percentage="records.progress"
              :height="5"
              :show-indicator="false"
            />
          </span>
          <span class="mono muted nums">{{ records.task.done }} / {{ records.task.total }}</span>
        </div>
        <div v-if="records.task.detail" class="plain-row">
          <span>结果</span>
          <span class="soft">{{ records.task.detail }}</span>
        </div>
      </div>

      <p v-if="records.summary" class="muted mt-12">
        成功 {{ records.summary.ok }} · 失败 {{ records.summary.fail }} · 跳过
        {{ records.summary.skip }} · 共 {{ records.summary.total }}
      </p>

      <div v-if="records.summary?.days.length" class="result-list mt-8">
        <div v-for="(day, index) in records.summary.days" :key="index" class="result-row">
          <span class="st" :class="`st-${day.status}`">
            {{ day.status === "ok" ? "成功" : day.status === "fail" ? "失败" : "跳过" }}
          </span>
          <span class="mono">{{ day.rq }}</span>
          <span class="soft">{{ day.category }}</span>
          <span class="result-msg">{{
            day.message || (day.status === "ok" ? "已提交" : "")
          }}</span>
        </div>
      </div>
    </SectionBlock>

    <n-modal
      :show="!!preview"
      preset="card"
      :bordered="false"
      title="确认提交"
      style="width: 680px"
      :closable="false"
      :mask-closable="false"
    >
      <template v-if="preview">
        <p class="muted">
          <span class="mono">{{ preview.rq }}</span>
          · {{ preview.category }} ·
          {{ preview.source === "ai" ? "AI 润色" : "原始素材" }}
          <span v-if="records.previews.length > 1">
            · 还剩 {{ records.previews.length - 1 }} 条
          </span>
        </p>

        <div class="mt-16">
          <span class="field-label">行为记录</span>
          <n-input
            v-model:value="previewText.xwjl"
            type="textarea"
            :autosize="{ minRows: 4, maxRows: 10 }"
          />
        </div>
        <div class="mt-12">
          <span class="field-label">总结反思</span>
          <n-input
            v-model:value="previewText.zjfs"
            type="textarea"
            :autosize="{ minRows: 3, maxRows: 8 }"
          />
        </div>
        <p class="muted mt-8" style="font-size: 12px">
          提交前核对是否属实。改动只用于本次提交。
        </p>
      </template>
      <template #footer>
        <div class="row-between">
          <n-button @click="resolvePreview(false)">跳过</n-button>
          <n-button type="primary" @click="resolvePreview(true)">确认提交</n-button>
        </div>
      </template>
    </n-modal>

    <n-modal
      :show="!!editRecord"
      preset="card"
      :bordered="false"
      :title="editRecord ? `编辑记录 · ${editRecord.rq}` : '编辑记录'"
      style="width: 660px"
      @update:show="(value: boolean) => { if (!value) editRecord = null }"
    >
      <div class="mt-4">
        <span class="field-label">类别</span>
        <n-input v-model:value="editForm.category" />
      </div>
      <div class="mt-12">
        <span class="field-label">行为记录</span>
        <n-input
          v-model:value="editForm.xwjl"
          type="textarea"
          :autosize="{ minRows: 4, maxRows: 10 }"
        />
      </div>
      <div class="mt-12">
        <span class="field-label">总结反思</span>
        <n-input
          v-model:value="editForm.zjfs"
          type="textarea"
          :autosize="{ minRows: 3, maxRows: 8 }"
        />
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
.mt-4 {
  margin-top: 4px;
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
  font-size: 11.5px;
  color: var(--muted);
  padding: 7px 12px;
  border-bottom: 1px solid var(--border);
  z-index: 1;
}

.table td {
  padding: 7px 12px;
  border-bottom: 1px solid var(--border);
  vertical-align: top;
}

.table tbody tr:hover td {
  background: var(--hover);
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

.result-list {
  max-height: 260px;
  overflow: auto;
  border-top: 1px solid var(--border);
}

.result-row {
  display: flex;
  align-items: baseline;
  gap: 10px;
  padding: 6px 0;
  font-size: 12.5px;
  border-bottom: 1px solid var(--border);
}

.st {
  width: 34px;
  flex-shrink: 0;
  font-size: 12px;
  color: var(--muted);
}

.st-ok {
  color: var(--text);
}

.st-fail {
  color: var(--err);
}

.st-skip {
  color: var(--warn);
}

.result-msg {
  color: var(--muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  flex: 1;
}
</style>
