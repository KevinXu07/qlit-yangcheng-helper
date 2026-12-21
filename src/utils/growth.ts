import type { useDialog } from "naive-ui";

import type { GrowthPlan, GrowthScoreItem } from "../types";

/** 活动富文本是否为空：有图片则非空；去标签与 &nbsp; 后无文字视为空（与后端判定一致）。 */
export function isBlankActivityHtml(html: string): boolean {
  if (/<img\b/i.test(html)) return false;
  const text = html
    .replace(/<[^>]*>/g, " ")
    .replace(/&nbsp;|&#160;/gi, " ")
    .replace(/\u00a0/g, " ")
    .trim();
  return text.length === 0;
}

/** 成绩明细按指标编号取值，缺失或空值按 0.00 显示（与线上页面一致）。 */
export function scoreValue(
  items: GrowthScoreItem[] | null | undefined,
  code: string,
): string {
  const item = (items ?? []).find((entry) => entry.code === code);
  const value = item?.score?.trim() ?? "";
  return value === "" ? "0.00" : value;
}

/** 取日期部分（CREATETIME 形如 `YYYY-MM-DD HH:mm:ss`）。 */
export function growthDatePart(value: string): string {
  return value.trim().split(/\s+/)[0] || "—";
}

/** 只有这两类错误码代表会话真失效/缺失；绝不按文案关键词判断。 */
export function isSessionLostCode(code: string): boolean {
  return code === "AUTH_EXPIRED" || code === "AUTH_REQUIRED";
}

/** 写入请求超时/网络中断：服务端可能已经保存，也可能没有。 */
export function isUncertainWriteCode(code: string): boolean {
  return code === "TIMEOUT" || code === "NETWORK";
}

/** 计划页 AI 填写的上下文提示：加载中、失败、仅好习惯、或好习惯+记录条数。 */
export function planFillContextHint(input: {
  loading: boolean;
  error?: string;
  habits: string[];
  recordCount: number;
}): string {
  if (input.loading) return "正在读取自选好习惯与行为记录…";
  const error = input.error?.trim() ?? "";
  if (error) return error;
  const habits = input.habits.map((habit) => habit.trim()).filter(Boolean);
  if (!habits.length) return "未获取到自选好习惯";
  if (input.recordCount > 0) {
    return `基于自选好习惯 + ${input.recordCount} 条行为记录`;
  }
  return `基于自选好习惯：${habits.join("、")}`;
}

/** 列表中内容（去首尾空白后）与给定文本完全一致的计划条数。 */
export function countPlansWithContent(plans: GrowthPlan[], content: string): number {
  const target = content.trim();
  if (!target) return 0;
  return plans.filter((plan) => (plan.content ?? "").trim() === target).length;
}

type DialogApi = ReturnType<typeof useDialog>;
type DialogOptions = Parameters<DialogApi["warning"]>[0];

/**
 * 用 Naive 对话框做确认，返回 Promise<boolean>（Tauri 中不能用 window.confirm）。
 * 点击确认为 true；取消、关闭、点遮罩均为 false。
 */
export function askConfirm(
  dialog: DialogApi,
  options: Omit<DialogOptions, "onPositiveClick" | "onNegativeClick" | "onAfterLeave"> & {
    kind?: "warning" | "info";
  },
): Promise<boolean> {
  const { kind = "warning", ...rest } = options;
  return new Promise((resolve) => {
    let settled = false;
    const done = (value: boolean): void => {
      if (settled) return;
      settled = true;
      resolve(value);
    };
    dialog[kind]({
      ...rest,
      onPositiveClick: () => done(true),
      onNegativeClick: () => done(false),
      onAfterLeave: () => done(false),
    });
  });
}
