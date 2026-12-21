<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { useRoute, useRouter } from "vue-router";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  BookOpen,
  Contrast,
  Copy,
  LayoutDashboard,
  Minus,
  Moon,
  NotebookPen,
  Settings as SettingsIcon,
  Sprout,
  Square,
  Sun,
  X,
} from "lucide-vue-next";

import Toaster from "../components/Toaster.vue";
import { errorText, ipc } from "../api/ipc";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import { useStudioStore } from "../stores/studio";
import type { ThemeMode } from "../types";

const app = useAppStore();
const auth = useAuthStore();
const studio = useStudioStore();
const route = useRoute();
const router = useRouter();

// 导航项宽度由 CSS 变量 --nav-w 控制（窄窗口下收紧），高亮条/进行中圆点按序号定位。
const items = [
  { path: "/", key: "overview", label: "总览", icon: LayoutDashboard },
  { path: "/studio", key: "studio", label: "工作台", icon: NotebookPen },
  { path: "/growth", key: "growth", label: "养成", icon: Sprout },
  { path: "/settings", key: "settings", label: "设置", icon: SettingsIcon },
] as const;

const activeIndex = computed(() => {
  const index = items.findIndex((item) => item.path === route.path);
  return index >= 0 ? index : -1;
});

/** 导航提示文字：附带 Alt+序号 快捷键（按视觉顺序）。 */
function navTitle(label: string, index: number): string {
  return `${label}（Alt+${index + 1}）`;
}

const themeIcon = computed(() =>
  app.themeMode === "light" ? Sun : app.themeMode === "dark" ? Moon : Contrast,
);

const themeTip = computed(() =>
  app.themeMode === "light"
    ? "浅色 · 点击切到深色"
    : app.themeMode === "dark"
      ? "深色 · 点击切到跟随系统"
      : "跟随系统 · 点击切到浅色",
);

async function cycleTheme(): Promise<void> {
  const order: Record<ThemeMode, ThemeMode> = {
    system: "light",
    light: "dark",
    dark: "system",
  };
  try {
    await app.setTheme(order[app.themeMode]);
  } catch {
    // 主题切换失败不打断使用；存储层已记录日志。
  }
}

const connected = computed(() => auth.demo || auth.session.stored);

const capsuleLabel = computed(() => {
  if (auth.demo) return "示例模式";
  if (auth.capturing) return "抓取中";
  if (!auth.session.stored) return "未连接";
  if (auth.checking || auth.sessionValid === null) return "检测中";
  return auth.sessionValid ? "已连接" : "已过期";
});

const capsuleTone = computed(() => {
  if (auth.demo) return "amber";
  if (auth.capturing) return "amber";
  if (!auth.session.stored) return "idle";
  if (auth.checking || auth.sessionValid === null) return "amber";
  return auth.sessionValid ? "ok" : "err";
});

const capsuleTip = computed(() => (auth.demo ? "退出示例" : "前往连接页"));

const studioIndex = (() => {
  const index = items.findIndex((item) => item.key === "studio");
  return index >= 0 ? index : 0;
})();

function selectItem(path: string): void {
  if (
    (path === "/" || path === "/studio" || path === "/growth") &&
    !connected.value
  ) {
    studio.showToast("info", "请先连接校园账号");
  }
  void router.push(path);
}

async function capsuleClick(): Promise<void> {
  if (auth.demo) {
    // 点击「示例模式」退出演示（与原版set_demo(False)一致）。
    try {
      await ipc.setDemo(false);
      // 先同步凭据状态再切换 demo，避免总览在竞态下错过重新加载。
      await auth.refreshStatus().catch(() => undefined);
      auth.snapshot = null;
      auth.sessionValid = null;
      studio.view = null;
      auth.demo = false;
      await studio.refresh().catch(() => undefined);
      void router.push(auth.session.stored ? "/" : "/connect");
    } catch (error) {
      studio.showToast("error", errorText(error));
    }
    return;
  }
  if (route.path !== "/connect") {
    void router.push("/connect");
  }
}

/* ── 窗口边框（沉浸式标题栏）──
 * Windows/Linux：去原生装饰，自绘最小化/最大化/关闭，顶部栏空白处拖拽移动窗口。
 * macOS：overlay 标题样式保留原生红绿灯，品牌区留出其位置，同样支持拖拽。
 */
const win = getCurrentWindow();
const isMac = computed(() => app.boot?.os === "macos");
const showWindowControls = computed(() => !isMac.value);
const maximized = ref(false);

async function syncMaximized(): Promise<void> {
  try {
    maximized.value = await win.isMaximized();
  } catch {
    maximized.value = false;
  }
}

function startDrag(event: MouseEvent): void {
  if (event.button !== 0) return;
  // 按钮/导航/输入区不触发拖拽，保证点击照常工作。
  const target = event.target as HTMLElement;
  if (target.closest("button, a, input, select, textarea")) return;
  void win.startDragging().catch(() => undefined);
}

function onTopbarDblClick(event: MouseEvent): void {
  const target = event.target as HTMLElement;
  if (target.closest("button, a, input, select, textarea")) return;
  void win.toggleMaximize().then(syncMaximized).catch(() => undefined);
}

onMounted(async () => {
  try {
    if (isMac.value) {
      await win.setTitleBarStyle("overlay");
    } else {
      await win.setDecorations(false);
    }
  } catch {
    // 权限不可用时保持原生边框，界面仍可用。
  }
  await syncMaximized();
  window.addEventListener("resize", syncMaximized);
});
onUnmounted(() => window.removeEventListener("resize", syncMaximized));

function onKeydown(event: KeyboardEvent): void {
  if (!event.altKey || event.ctrlKey || event.metaKey) return;
  const index = Number(event.key) - 1;
  const target = items[index];
  if (target) {
    event.preventDefault();
    selectItem(target.path);
  }
}

onMounted(() => window.addEventListener("keydown", onKeydown));
onUnmounted(() => window.removeEventListener("keydown", onKeydown));
</script>

<template>
  <div class="shell">
    <Toaster />
    <header
      class="topbar"
      :class="{ mac: isMac }"
      data-tauri-drag-region
      @mousedown="startDrag"
      @dblclick="onTopbarDblClick"
    >
      <button type="button" class="brand" @click="selectItem('/')">
        <BookOpen :size="26" :stroke-width="1.6" class="brand-icon" />
        <span class="brand-name">养成教育助手</span>
      </button>

      <nav class="nav" aria-label="主导航">
        <div class="nav-tabs">
          <span
            v-show="activeIndex >= 0"
            class="nav-highlight"
            :style="{ '--nav-index': Math.max(activeIndex, 0) }"
          />
          <button
            v-for="(item, index) in items"
            :key="item.key"
            type="button"
            class="nav-item"
            :class="{ active: route.path === item.path }"
            :title="navTitle(item.label, index)"
            :aria-keyshortcuts="`Alt+${index + 1}`"
            @click="selectItem(item.path)"
          >
            <component :is="item.icon" :size="18" :stroke-width="1.7" />
            <span>{{ item.label }}</span>
          </button>
          <span
            v-show="studio.busy"
            class="busy-dot"
            :style="{ '--nav-index': studioIndex }"
            title="工作台进行中"
          />
        </div>
      </nav>

      <div class="top-right">
        <button
          type="button"
          class="capsule"
          :data-tone="capsuleTone"
          :title="capsuleTip"
          @click="capsuleClick"
        >
          <span class="cap-dot" />
          <span>{{ capsuleLabel }}</span>
        </button>
        <button
          type="button"
          class="theme-btn"
          :title="themeTip"
          :aria-label="themeTip"
          @click="cycleTheme"
        >
          <component :is="themeIcon" :size="20" :stroke-width="1.6" />
        </button>
      </div>

      <div v-if="showWindowControls" class="window-controls">
        <button
          type="button"
          class="win-btn"
          title="最小化"
          aria-label="最小化"
          @click="win.minimize().catch(() => undefined)"
        >
          <Minus :size="16" :stroke-width="1.8" />
        </button>
        <button
          type="button"
          class="win-btn"
          :title="maximized ? '还原' : '最大化'"
          :aria-label="maximized ? '还原' : '最大化'"
          @click="win.toggleMaximize().then(syncMaximized).catch(() => undefined)"
        >
          <Copy v-if="maximized" :size="14" :stroke-width="1.8" />
          <Square v-else :size="14" :stroke-width="1.8" />
        </button>
        <button
          type="button"
          class="win-btn win-close"
          title="关闭"
          aria-label="关闭"
          @click="win.close().catch(() => undefined)"
        >
          <X :size="17" :stroke-width="1.8" />
        </button>
      </div>
    </header>

    <main class="main" tabindex="-1">
      <router-view />
    </main>
  </div>
</template>

<style scoped>
.shell {
  display: flex;
  flex-direction: column;
  height: 100vh;
  background: var(--bg);
}

.topbar {
  height: 76px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 0 0 0 36px;
  background: var(--bg);
  -webkit-user-select: none;
  user-select: none;
}

/* macOS overlay：红绿灯占左上角约 70px，品牌区右移避让；右端保持原有 36px 边距。 */
.topbar.mac {
  padding-left: 96px;
  padding-right: 36px;
}

.brand {
  display: flex;
  align-items: center;
  gap: 10px;
  border: none;
  background: transparent;
  cursor: pointer;
  padding: 4px 0;
  color: var(--text);
  flex: 1 0 0%;
  /* 不小于标题自身宽度，窄窗口下也不会溢出/压到导航。 */
  min-width: max-content;
  white-space: nowrap;
  justify-content: flex-start;
}

.brand-icon {
  color: var(--accent);
  flex-shrink: 0;
}

.brand-name {
  font-family: var(--serif);
  font-size: 19px;
  font-weight: 600;
  letter-spacing: 0.04em;
  white-space: nowrap;
}

.nav-tabs {
  --nav-w: 112px;
  position: relative;
  display: flex;
  align-items: stretch;
}

.nav-highlight {
  position: absolute;
  left: 0;
  bottom: 0;
  width: 26px;
  height: 2.5px;
  border-radius: 2px;
  background: var(--accent);
  transform: translateX(
    calc(var(--nav-index, 0) * var(--nav-w) + (var(--nav-w) - 26px) / 2)
  );
  transition: transform 300ms cubic-bezier(0.22, 0.61, 0.21, 1);
}

html[data-reduce-motion="1"] .nav-highlight {
  transition: none;
}

.nav-item {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 7px;
  width: var(--nav-w);
  height: 40px;
  border: none;
  border-radius: 20px;
  background: transparent;
  color: var(--text-soft);
  font-size: 14px;
  font-weight: 500;
  cursor: pointer;
  white-space: nowrap;
}

.nav-item:hover {
  color: var(--text);
}

.nav-item.active {
  color: var(--accent);
  font-weight: 600;
}

.busy-dot {
  position: absolute;
  top: 9px;
  left: calc(var(--nav-index, 0) * var(--nav-w) + var(--nav-w) - 15px);
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--seal);
  animation: busy-pulse 1.4s ease-in-out infinite;
}

html[data-reduce-motion="1"] .busy-dot {
  animation: none;
}

@keyframes busy-pulse {
  0%,
  100% {
    opacity: 1;
  }
  50% {
    opacity: 0.35;
  }
}

.top-right {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 10px;
  margin-right: 10px;
}

.topbar.mac .top-right {
  margin-right: 0;
}

/* 自绘窗口按钮（Windows/Linux）：贴右边缘，悬停底色，关闭键悬停红色。 */
.window-controls {
  display: flex;
  align-items: stretch;
  align-self: stretch;
  flex-shrink: 0;
  margin-left: 2px;
}

.win-btn {
  width: 46px;
  border: none;
  background: transparent;
  color: var(--text-soft);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  padding: 0;
}

.win-btn:hover {
  background: var(--accent-soft);
  color: var(--text);
}

.win-btn.win-close:hover {
  background: var(--seal);
  color: #ffffff;
}

.capsule {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 8px 14px;
  border: 1px solid var(--border);
  border-radius: 999px;
  background: var(--surface);
  color: var(--text-soft);
  font-size: 13px;
  cursor: pointer;
}

.capsule:hover {
  color: var(--text);
}

.cap-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--muted);
  flex-shrink: 0;
}

.capsule[data-tone="amber"] .cap-dot {
  background: var(--amber);
}

.capsule[data-tone="ok"] .cap-dot {
  background: var(--accent);
}

.capsule[data-tone="err"] .cap-dot {
  background: var(--err);
}

.theme-btn {
  width: 40px;
  height: 40px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 12px;
  background: transparent;
  color: var(--text-soft);
  cursor: pointer;
}

.theme-btn:hover {
  background: var(--hover);
  color: var(--text);
}

.main {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  outline: none;
  background: var(--bg);
}

/* 窄窗口（最小 960px）：收紧导航项，品牌区留出余量。
 * 960px 时：可分配 924 - 3×12 间距 - 导航 384 - 窗口按钮 140 - 右侧外边距 10 = 354，
 * 品牌区/右侧各约 177px，品牌内容约 155px，不再溢出且与导航留有间距。 */
@media (max-width: 1100px) {
  .nav-tabs {
    --nav-w: 96px;
  }

  .nav-item {
    gap: 6px;
  }
}

@media (max-width: 760px) {
  .topbar {
    padding-left: 16px;
  }

  .topbar.mac {
    padding-left: 80px;
    padding-right: 16px;
  }

  .brand-name {
    display: none;
  }
}
</style>
