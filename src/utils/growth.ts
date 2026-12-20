import type { GrowthScoreItem } from "../types";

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
