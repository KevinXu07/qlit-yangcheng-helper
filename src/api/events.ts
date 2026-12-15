import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  CaptureResult,
  FillPreviewEvent,
  FillSummary,
  LogEvent,
  StudioEvent,
  TaskEvent,
  UpdateProgressEvent,
} from "../types";

export interface BackendEventHandlers {
  onLog: (event: LogEvent) => void;
  onTask: (event: TaskEvent) => void;
  onFillPreview: (event: FillPreviewEvent) => void;
  onFillResult: (summary: FillSummary) => void;
  onUpdateProgress: (event: UpdateProgressEvent) => void;
  onCaptureResult: (event: CaptureResult) => void;
  onStudio: (event: StudioEvent) => void;
}

/** 订阅后端事件，返回取消订阅函数。 */
export async function bindBackendEvents(
  handlers: BackendEventHandlers,
): Promise<() => void> {
  const disposers: UnlistenFn[] = [
    await listen<LogEvent>("qlit://log", (event) => handlers.onLog(event.payload)),
    await listen<TaskEvent>("qlit://task", (event) => handlers.onTask(event.payload)),
    await listen<FillPreviewEvent>("qlit://fill-preview", (event) =>
      handlers.onFillPreview(event.payload),
    ),
    await listen<FillSummary>("qlit://fill-result", (event) =>
      handlers.onFillResult(event.payload),
    ),
    await listen<UpdateProgressEvent>("qlit://update-progress", (event) =>
      handlers.onUpdateProgress(event.payload),
    ),
    await listen<CaptureResult>("qlit://capture-result", (event) =>
      handlers.onCaptureResult(event.payload),
    ),
    await listen<StudioEvent>("qlit://studio", (event) =>
      handlers.onStudio(event.payload),
    ),
  ];
  return () => {
    for (const dispose of disposers) {
      dispose();
    }
  };
}
