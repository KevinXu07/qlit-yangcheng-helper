import { describe, expect, it } from "vitest";

import {
  countPlansWithContent,
  growthDatePart,
  planFillContextHint,
  isBlankActivityHtml,
  isSessionLostCode,
  isUncertainWriteCode,
  scoreValue,
} from "./growth";
import { DEMO_GROWTH_SCORES, demoGrowthScoreDetail } from "./growthDemo";

describe("growth helpers", () => {
  it("detects blank activity html consistently with backend", () => {
    expect(isBlankActivityHtml("")).toBe(true);
    expect(isBlankActivityHtml("<p><br></p>")).toBe(true);
    expect(isBlankActivityHtml("<p>&nbsp;</p>")).toBe(true);
    expect(isBlankActivityHtml("<p>参加活动</p>")).toBe(false);
    expect(isBlankActivityHtml('<p><img src="https://pass.qlit.edu.cn/a.png"></p>')).toBe(false);
  });

  it("reads score items by code with 0.00 fallback", () => {
    const items = [
      { code: "1", name: "自觉选择", score: "10.00" },
      { code: "2", name: "制定计划", score: "" },
    ];
    expect(scoreValue(items, "1")).toBe("10.00");
    expect(scoreValue(items, "2")).toBe("0.00");
    expect(scoreValue(items, "9")).toBe("0.00");
    expect(scoreValue(null, "1")).toBe("0.00");
  });

  it("extracts date part from server datetime", () => {
    expect(growthDatePart("2026-12-01 10:00:00")).toBe("2026-12-01");
    expect(growthDatePart("")).toBe("—");
  });

  it("treats only explicit auth codes as session loss, never message text", () => {
    expect(isSessionLostCode("AUTH_EXPIRED")).toBe(true);
    expect(isSessionLostCode("AUTH_REQUIRED")).toBe(true);
    expect(isSessionLostCode("CAMPUS_REJECTED")).toBe(false);
    expect(isSessionLostCode("AUTH_INVALID")).toBe(false);
  });

  it("flags timeout/network writes as uncertain", () => {
    expect(isUncertainWriteCode("TIMEOUT")).toBe(true);
    expect(isUncertainWriteCode("NETWORK")).toBe(true);
    expect(isUncertainWriteCode("CAMPUS_REJECTED")).toBe(false);
  });

  it("describes plan-fill context for loading, habits, and records", () => {
    expect(
      planFillContextHint({
        loading: true,
        habits: ["阅读经典"],
        recordCount: 3,
      }),
    ).toBe("正在读取自选好习惯与行为记录…");
    expect(
      planFillContextHint({
        loading: false,
        habits: ["阅读经典", " 体育锻炼 "],
        recordCount: 0,
      }),
    ).toBe("基于自选好习惯：阅读经典、体育锻炼");
    expect(
      planFillContextHint({
        loading: false,
        habits: ["阅读经典"],
        recordCount: 12,
      }),
    ).toBe("基于自选好习惯 + 12 条行为记录");
    expect(
      planFillContextHint({
        loading: false,
        habits: [],
        recordCount: 0,
      }),
    ).toBe("未获取到自选好习惯");
    expect(
      planFillContextHint({
        loading: false,
        error: "校园数据加载失败",
        habits: ["阅读经典"],
        recordCount: 1,
      }),
    ).toBe("校园数据加载失败");
  });

  it("counts plans with identical trimmed content", () => {
    const plans = [
      { id: "1", term_name: "", created_at: "", score: "", content: " 早起读书 " },
      { id: "2", term_name: "", created_at: "", score: "", content: "早起读书" },
      { id: "3", term_name: "", created_at: "", score: "", content: "早起读书。" },
    ];
    expect(countPlansWithContent(plans, "早起读书")).toBe(2);
    expect(countPlansWithContent(plans, "  早起读书。")).toBe(1);
    expect(countPlansWithContent(plans, "")).toBe(0);
  });

  it("provides consistent demo score details", () => {
    for (const record of DEMO_GROWTH_SCORES) {
      const detail = demoGrowthScoreDetail(record.term_id);
      const sum = detail.items.reduce((acc, item) => acc + Number(item.score), 0);
      expect(sum.toFixed(2)).toBe(detail.total);
      expect(detail.total).toBe(record.score);
    }
    expect(demoGrowthScoreDetail("unknown").items).toEqual([]);
  });
});
