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
import logo from "../assets/app-icon.png";

const app = useAppStore();
const auth = useAuthStore();
const route = useRoute();
const router = useRouter();

const items = [
  { path: "/", label: "首页", icon: Home },
  { path: "/login", label: "账号", icon: KeyRound },
  { path: "/records", label: "养成记录", icon: CalendarCheck },
  { path: "/ai", label: "AI 设置", icon: Sparkles },
  { path: "/logs", label: "运行日志", icon: ScrollText },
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

const sessionLabel = computed(() => {
  if (!auth.session.stored) return "未登录";
  return auth.session.persisted ? "已登录" : "已登录（仅本次）";
});

const sessionTone = computed(() => (auth.session.stored ? "ok" : ""));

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
    <aside class="sidebar">
      <div class="brand">
        <img :src="logo" alt="" width="22" height="22" />
        <span class="brand-name">养成教育助手</span>
      </div>

      <nav class="nav" aria-label="主导航">
        <button
          v-for="(item, index) in items"
          :key="item.path"
          type="button"
          class="nav-item"
          :class="{ active: route.path === item.path }"
          @click="router.push(item.path)"
        >
          <component :is="item.icon" :size="16" :stroke-width="1.7" />
          <span class="nav-label">{{ item.label }}</span>
          <span class="nav-key" aria-hidden="true">Alt {{ index + 1 }}</span>
        </button>
      </nav>

      <div class="side-foot">
        <button type="button" class="side-action" @click="cycleTheme">
          <component :is="themeIcon" :size="15" :stroke-width="1.7" />
          <span>{{ themeLabel }}</span>
        </button>
        <div class="side-meta">
          <span>{{ sessionLabel }}</span>
          <span class="side-version">v{{ app.version }}</span>
        </div>
      </div>
    </aside>

    <main class="main" tabindex="-1">
      <router-view />
    </main>
  </div>
</template>

<style scoped>
.shell {
  display: flex;
  height: 100vh;
  background: var(--bg);
}

.sidebar {
  width: var(--sidebar);
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  padding: 14px 10px 12px;
  border-right: 1px solid var(--border);
  background: var(--sidebar-bg);
}

.brand {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 2px 8px 14px;
}

.brand img {
  border-radius: 5px;
  display: block;
}

.brand-name {
  font-size: 13px;
  font-weight: 600;
  letter-spacing: 0;
  white-space: nowrap;
}

.nav {
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.nav-item {
  display: flex;
  align-items: center;
  gap: 9px;
  width: 100%;
  height: 29px;
  padding: 0 9px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: var(--text-soft);
  font-size: 13px;
  cursor: pointer;
  text-align: left;
}

.nav-item:hover {
  background: var(--hover);
  color: var(--text);
}

.nav-item.active {
  background: var(--selected);
  color: var(--text);
  font-weight: 500;
}

.nav-label {
  flex: 1;
}

.nav-key {
  font-size: 10.5px;
  color: var(--muted);
  opacity: 0;
  transition: opacity 100ms ease;
}

.nav-item:hover .nav-key,
.nav-item.active .nav-key {
  opacity: 1;
}

.side-foot {
  margin-top: auto;
  padding: 10px 8px 0;
  border-top: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.side-action {
  display: flex;
  align-items: center;
  gap: 8px;
  border: none;
  background: transparent;
  color: var(--muted);
  font-size: 12.5px;
  padding: 2px 0;
  cursor: pointer;
  border-radius: 4px;
  text-align: left;
}

.side-action:hover {
  color: var(--text);
}

.side-meta {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
  font-size: 11.5px;
  color: var(--muted);
  padding-left: 23px;
}

.side-version {
  font-variant-numeric: tabular-nums;
}

.main {
  flex: 1;
  min-width: 0;
  overflow-y: auto;
  outline: none;
  background: var(--surface);
}
</style>
