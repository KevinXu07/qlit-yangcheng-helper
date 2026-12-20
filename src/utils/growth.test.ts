import { describe, expect, it } from "vitest";

import { growthDatePart, isBlankActivityHtml, scoreValue } from "./growth";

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
});
