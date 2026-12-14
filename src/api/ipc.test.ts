import { describe, expect, it } from "vitest";

import { toApiError } from "./ipc";

describe("toApiError", () => {
  it("keeps structured backend errors", () => {
    const error = toApiError({
      code: "AUTH_EXPIRED",
      message: "登录已过期",
      retryable: false,
    });
    expect(error.code).toBe("AUTH_EXPIRED");
    expect(error.message).toBe("登录已过期");
    expect(error.retryable).toBe(false);
  });

  it("wraps native errors", () => {
    const error = toApiError(new Error("boom"));
    expect(error.code).toBe("INTERNAL");
    expect(error.message).toBe("boom");
  });

  it("stringifies unknown rejections", () => {
    const error = toApiError("offline");
    expect(error.code).toBe("INTERNAL");
    expect(error.message).toBe("offline");
    expect(error.retryable).toBe(false);
  });
});
