import type {
  GrowthActivity,
  GrowthContext,
  GrowthPlan,
  GrowthScoreDetail,
  GrowthScoreRecord,
} from "../types";

// 示例模式下养成教育的本地预览数据：只用于展示界面，不连接校园平台、不可提交。

export const DEMO_GROWTH_CONTEXT: GrowthContext = {
  term_id: "demo-2026-1",
  term_name: "2026-2027学年第一学期",
  is_current: true,
};

export const DEMO_GROWTH_PLANS: GrowthPlan[] = [
  {
    id: "demo-plan-2",
    term_name: "2026-2027学年第一学期",
    created_at: "2026-09-12 20:15:00",
    score: "8",
    content:
      "本学期坚持每天早起晨读半小时，每周整理一次宿舍内务；参加至少两次志愿服务活动，期末前完成一本专业相关书籍的阅读笔记。",
  },
  {
    id: "demo-plan-1",
    term_name: "2025-2026学年第二学期",
    created_at: "2026-03-05 19:40:00",
    score: "10",
    content: "按时上课不迟到，每周运动三次；学习之余参加社团活动，提升沟通与协作能力。",
  },
];

export const DEMO_GROWTH_ACTIVITIES: GrowthActivity[] = [
  {
    id: "demo-activity-2",
    term_name: "2026-2027学年第一学期",
    count: "3",
    score: "6.00",
    flag: false,
  },
  {
    id: "demo-activity-1",
    term_name: "2025-2026学年第二学期",
    count: "5",
    score: "10.00",
    flag: true,
  },
];

export const DEMO_GROWTH_SCORES: GrowthScoreRecord[] = [
  {
    id: "demo-score-2",
    term_id: "demo-2025-2",
    term_name: "2025-2026学年第二学期",
    score: "88.50",
  },
  {
    id: "demo-score-1",
    term_id: "demo-2025-1",
    term_name: "2025-2026学年第一学期",
    score: "85.00",
  },
];

const DEMO_GROWTH_DETAILS: Record<string, GrowthScoreDetail> = {
  "demo-2025-2": {
    term_id: "demo-2025-2",
    items: [
      { code: "1", name: "自觉选择", score: "10.00" },
      { code: "2", name: "制定计划", score: "10.00" },
      { code: "3", name: "参加活动", score: "18.00" },
      { code: "4", name: "行为记录", score: "18.00" },
      { code: "5", name: "理论授课", score: "9.00" },
      { code: "6", name: "假期“六行动”", score: "8.50" },
      { code: "7", name: "学生自评", score: "5.00" },
      { code: "8", name: "测评小组评分", score: "5.00" },
      { code: "9", name: "辅导员评分", score: "5.00" },
    ],
    total: "88.50",
  },
  "demo-2025-1": {
    term_id: "demo-2025-1",
    items: [
      { code: "1", name: "自觉选择", score: "10.00" },
      { code: "2", name: "制定计划", score: "9.00" },
      { code: "3", name: "参加活动", score: "16.00" },
      { code: "4", name: "行为记录", score: "18.00" },
      { code: "5", name: "理论授课", score: "9.00" },
      { code: "6", name: "假期“六行动”", score: "8.00" },
      { code: "7", name: "学生自评", score: "5.00" },
      { code: "8", name: "测评小组评分", score: "5.00" },
      { code: "9", name: "辅导员评分", score: "5.00" },
    ],
    total: "85.00",
  },
};

/** 示例成绩明细；未知学期返回空明细。返回副本，避免页面修改常量。 */
export function demoGrowthScoreDetail(termId: string): GrowthScoreDetail {
  const detail = DEMO_GROWTH_DETAILS[termId];
  if (!detail) return { term_id: termId, items: [], total: "0.00" };
  return { ...detail, items: detail.items.map((item) => ({ ...item })) };
}
