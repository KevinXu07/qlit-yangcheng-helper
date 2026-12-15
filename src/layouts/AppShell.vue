<script setup lang="ts">
import { computed, onMounted, onUnmounted } from "vue";
import { useRoute, useRouter } from "vue-router";
import {
  CalendarCheck,
  Home,
  KeyRound,
  Monitor,
  Moon,
  ScrollText,
  Settings,
  Sparkles,
  Sun,
} from "lucide-vue-next";

import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import { useRecordsStore } from "../stores/records";
import logo from "../assets/app-icon.png";

const app = useAppStore();
const auth = useAuthStore();
const records = useRecordsStore();
const route = useRoute();
const router = useRouter();

const items = [
  { path: "/", label: "总览", icon: Home },
  { path: "/records", label: "工作台", icon: CalendarCheck },
  { path: "/login", label: "账号", icon: KeyRound },
  { path: "/ai", label: "AI 设置", icon: Sparkles },
  { path: "/logs", label: "日志", icon: ScrollText },
  { path: "/settings", label: "设置", icon: Settings },
] as const;

const themeIcon = computed(() =>
  app.themeMode === "light" ? Sun : app.themeMode === "dark" ? Moon : Monitor,
);

const themeLabel = computed(() =>
  app.themeMode === "light"
    ? "浅色主题"
    : app.themeMode === "dark"
      ? "深色主题"
      : "跟随系统",
);

async function cycleTheme(): Promise<void> {
  const next =
    app.themeMode === "light"
      ? "dark"
      : app.themeMode === "dark"
        ? "system"
        : "light";
  await app.setTheme(next);
}

const capsuleLabel = computed(() => {
  if (records.isRunning) return "填写中";
  if (auth.capturing) return "抓取中";
  if (auth.checking) return "检测中";
  if (!auth.session.stored) return "未连接";
  return "已连接";
});

const capsuleTone = computed(() => {
  if (records.isRunning || auth.capturing) return "busy";
  if (auth.checking) return "busy";
  if (!auth.session.stored) return "idle";
  return "ok";
});

function onKeydown(event: KeyboardEvent): void {
  if (!event.altKey || event.ctrlKey || event.metaKey) return;
  const index = Number(event.key) - 1;
  const target = items[index];
  if (target) {
    event.preventDefault();
    void router.push(target.path);
  }
}

onMounted(() => window.addEventListener("keydown", onKeydown));
onUnmounted(() => window.removeEventListener("keydown", onKeydown));
</script>

<template>
  <div class="shell">
    <header class="topbar">
      <button type="button" class="brand" @click="router.push('/')">
        <img :src="logo" alt="" width="24" height="24" />
        <span class="brand-name">养成教育助手</span>
      </button>

      <nav class="nav" aria-label="主导航">
        <button
          v-for="item in items"
          :key="item.path"
          type="button"
          class="nav-item"
          :class="{ active: route.path === item.path }"
          @click="router.push(item.path)"
        >
          <component :is="item.icon" :size="16" :stroke-width="1.7" />
          <span>{{ item.label }}</span>
          <span
            v-if="item.path === '/records' && records.isRunning"
            class="busy-dot"
            title="填写中"
          />
        </button>
      </nav>

      <div class="top-right">
        <button
          type="button"
          class="capsule"
          :data-tone="capsuleTone"
          @click="router.push('/login')"
        >
          <span class="cap-dot" />
          <span>{{ capsuleLabel }}</span>
        </button>
        <button
          type="button"
          class="icon-btn"
          :title="`${themeLabel}，点击切换`"
          @click="cycleTheme"
        >
          <component :is="themeIcon" :size="17" :stroke-width="1.7" />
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
  height: 56px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 22px;
  border-bottom: 1px solid var(--border);
  background: var(--bg);
}

.brand {
  display: flex;
  align-items: center;
  gap: 9px;
  border: none;
  background: transparent;
  cursor: pointer;
  padding: 4px 6px 4px 0;
  border-radius: 6px;
  color: var(--text);
}

.brand img {
  border-radius: 6px;
  display: block;
}

.brand-name {
  font-family: var(--serif);
  font-size: 17px;
  font-weight: 600;
  letter-spacing: 0.02em;
  white-space: nowrap;
}

.nav {
  display: flex;
  align-items: center;
  gap: 2px;
  margin-left: 18px;
}

.nav-item {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 34px;
  padding: 0 13px;
  border: none;
  border-radius: 999px;
  background: transparent;
  color: var(--muted);
  font-size: 13px;
  cursor: pointer;
  white-space: nowrap;
}

.nav-item:hover {
  color: var(--text);
  background: var(--hover);
}

.nav-item.active {
  background: var(--accent-soft);
  color: var(--text);
  font-weight: 600;
}

.busy-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--amber);
}

.top-right {
  margin-left: auto;
  display: flex;
  align-items: center;
  gap: 8px;
}

.capsule {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 32px;
  padding: 0 13px;
  border: 1px solid var(--border);
  border-radius: 999px;
  background: var(--surface);
  color: var(--text-soft);
  font-size: 12.5px;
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

.capsule[data-tone="ok"] .cap-dot {
  background: var(--text);
}

.capsule[data-tone="busy"] .cap-dot {
  background: var(--amber);
}

.icon-btn {
  width: 34px;
  height: 34px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--surface);
  color: var(--muted);
  cursor: pointer;
}

.icon-btn:hover {
  color: var(--text);
  background: var(--hover);
}

.main {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  outline: none;
  background: var(--bg);
}
</style>
