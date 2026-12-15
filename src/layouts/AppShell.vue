<script setup lang="ts">
import { computed, onMounted, onUnmounted } from "vue";
import { useRoute, useRouter } from "vue-router";
import {
  BookOpen,
  Contrast,
  LayoutDashboard,
  Moon,
  NotebookPen,
  Settings as SettingsIcon,
  Sun,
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

const NAV_WIDTH = 112;
const items = [
  { path: "/", key: "overview", label: "总览", icon: LayoutDashboard },
  { path: "/studio", key: "studio", label: "工作台", icon: NotebookPen },
  { path: "/settings", key: "settings", label: "设置", icon: SettingsIcon },
] as const;

const activeIndex = computed(() => {
  const index = items.findIndex((item) => item.path === route.path);
  return index >= 0 ? index : -1;
});

const highlightLeft = computed(() =>
  activeIndex.value >= 0 ? activeIndex.value * NAV_WIDTH + (NAV_WIDTH - 26) / 2 : 0,
);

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

function selectItem(path: string): void {
  if ((path === "/" || path === "/studio") && !connected.value) {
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
    <header class="topbar">
      <button type="button" class="brand" @click="selectItem('/')">
        <BookOpen :size="26" :stroke-width="1.6" class="brand-icon" />
        <span class="brand-name">养成教育助手</span>
      </button>

      <nav class="nav" aria-label="主导航">
        <div class="nav-tabs">
          <span
            v-show="activeIndex >= 0"
            class="nav-highlight"
            :style="{ transform: `translateX(${highlightLeft}px)` }"
          />
          <button
            v-for="item in items"
            :key="item.key"
            type="button"
            class="nav-item"
            :class="{ active: route.path === item.path }"
            @click="selectItem(item.path)"
          >
            <component :is="item.icon" :size="18" :stroke-width="1.7" />
            <span>{{ item.label }}</span>
          </button>
          <span
            v-show="studio.busy"
            class="busy-dot"
            :style="{ left: `${2 * NAV_WIDTH - 15}px` }"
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
  padding: 0 36px;
  background: var(--bg);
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
  flex: 1;
  min-width: 0;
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
  width: 112px;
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

@media (max-width: 760px) {
  .topbar {
    padding: 0 16px;
  }

  .brand-name {
    display: none;
  }
}
</style>
