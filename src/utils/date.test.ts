import { describe, expect, it } from "vitest";

import { formatBytes, tsFromYmd, ymdFromTs } from "./date";

describe("date helpers", () => {
  it("formats local timestamps without UTC shift", () => {
    const ts = new Date(2026, 5, 1).getTime();
    expect(ymdFromTs(ts)).toBe("2026-06-01");
  });

  it("round-trips YYYY-MM-DD", () => {
    const ts = tsFromYmd("2026-12-31");
    expect(ts).not.toBeNull();
    expect(ymdFromTs(ts as number)).toBe("2026-12-31");
  });

  it("rejects malformed dates", () => {
    expect(tsFromYmd("2026/01/01")).toBeNull();
    expect(tsFromYmd("2026-13-01")).toBeNull();
    expect(tsFromYmd("2026-02-31")).toBeNull();
    expect(tsFromYmd("")).toBeNull();
  });

  it("formats byte sizes for update progress", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(2048)).toBe("2.0 KiB");
    expect(formatBytes(3 * 1024 * 1024)).toBe("3.0 MiB");
  });
});
