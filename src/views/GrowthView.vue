<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { onBeforeRouteLeave, useRouter } from "vue-router";
import { NButton, useDialog } from "naive-ui";
import {
  Award,
  CircleAlert,
  ClipboardList,
  Link2Off,
  PartyPopper,
  Star,
} from "lucide-vue-next";

import GrowthActivityPanel from "../components/growth/GrowthActivityPanel.vue";
import GrowthPlanPanel from "../components/growth/GrowthPlanPanel.vue";
import GrowthScorePanel from "../components/growth/GrowthScorePanel.vue";
import GrowthSelfEvalPanel from "../components/growth/GrowthSelfEvalPanel.vue";
import { useAuthStore } from "../stores/auth";
import { useGrowthStore } from "../stores/growth";
import { askConfirm } from "../utils/growth";

const auth = useAuthStore();
const growth = useGrowthStore();
const router = useRouter();
const dialog = useDialog();

const tabs = [
  { key: "plan", label: "制定计划", icon: ClipboardList },
  { key: "activity", label: "养成活动", icon: PartyPopper },
  { key: "self", label: "学生自评", icon: Star },
  { key: "scores", label: "养成成绩", icon: Award },
] as const;

type TabKey = (typeof tabs)[number]["key"];

const activeTab = ref<TabKey>("plan");
const connected = computed(() => auth.demo || auth.session.stored);

const planPanel = ref<InstanceType<typeof GrowthPlanPanel> | null>(null);
const activityPanel = ref<InstanceType<typeof GrowthActivityPanel> | null>(null);

// 每次进入页面重置缓存；各面板在激活且未加载时自行拉取。
growth.reset();

/** 重新加载当前标签页的数据（重置后面板的 active 未变化，不会自行触发加载）。 */
function reloadActiveTab(): void {
  switch (activeTab.value) {
    case "plan":
      void growth.loadPlans();
      void auth.loadSnapshot().catch(() => undefined);
      break;
    case "activity":
      void growth.loadActivities();
      break;
    case "scores":
      void growth.loadScores();
      break;
    default:
      break;
  }
}

// 示例模式切换或会话身份变化（重新连接/清除凭据）后，旧数据不再属于当前账号：
// 重置缓存并重新加载学期与当前标签页。
watch(
  () => [auth.demo, auth.session.stored, auth.session.masked] as const,
  () => {
    growth.reset();
    if (!connected.value) return;
    void growth.loadContext();
    reloadActiveTab();
  },
);

onMounted(async () => {
  if (!auth.demo && !auth.session.stored) {
    // 与工作台守卫一致：先同步一次登录状态，避免误判未连接。
    await auth.refreshStatus().catch(() => undefined);
    if (!auth.demo && !auth.session.stored) {
      void router.replace("/connect");
      return;
    }
  }
  if (!growth.context && !growth.contextLoading) {
    void growth.loadContext();
  }
  if (!auth.snapshot) {
    void auth.loadSnapshot().catch(() => undefined);
  }
});

watch(
  () => [activeTab.value, connected.value] as const,
  ([tab, isConnected]) => {
    if (tab === "plan" && isConnected && !auth.snapshot && !auth.loadingSnapshot) {
      void auth.loadSnapshot().catch(() => undefined);
    }
  },
);

// 计划/活动提交后不可撤销，草稿只存在于页面内：离开前确认，避免误丢。
// 各标签页用 v-show 常驻，切换标签不会丢草稿，无需拦截。
onBeforeRouteLeave(async () => {
  const drafts: string[] = [];
  if (planPanel.value?.hasDraft()) drafts.push("计划");
  if (activityPanel.value?.hasDraft()) drafts.push("活动内容");
  if (!drafts.length) return true;
  return askConfirm(dialog, {
    kind: "warning",
    title: "离开养成教育？",
    content: `还有未提交的${drafts.join("和")}，离开后将丢失。`,
    positiveText: "离开",
    negativeText: "留下",
  });
});

function tabId(key: TabKey): string {
  return `growth-tab-${key}`;
}

function panelId(key: TabKey): string {
  return `growth-panel-${key}`;
}

/** 标签页键盘导航（左右方向键 / Home / End），配合 roving tabindex。 */
function onTabKeydown(event: KeyboardEvent, index: number): void {
  let next: number;
  switch (event.key) {
    case "ArrowRight":
      next = (index + 1) % tabs.length;
      break;
    case "ArrowLeft":
      next = (index - 1 + tabs.length) % tabs.length;
      break;
    case "Home":
      next = 0;
      break;
    case "End":
      next = tabs.length - 1;
      break;
    default:
      return;
  }
  event.preventDefault();
  const key = tabs[next].key;
  activeTab.value = key;
  document.getElementById(tabId(key))?.focus();
}
</script>

<template>
  <div class="page growth-page">
    <header class="growth-head">
      <div>
        <h1 class="serif growth-title">养成教育</h1>
        <p class="growth-desc">
          制定计划、养成活动、学生自评与养成成绩；所有记录均提交到本人学校账号。
        </p>
      </div>
    </header>

    <section v-if="!connected" class="growth-card growth-gate-card">
      <span class="growth-gate-icon muted">
        <Link2Off :size="26" :stroke-width="1.7" />
      </span>
      <h2 class="serif growth-gate-title">还没有连接校园账号</h2>
      <p class="growth-hint">连接本人账号后才能查看和提交养成教育记录。</p>
      <NButton type="primary" @click="router.push('/connect')">去连接</NButton>
    </section>

    <template v-else>
      <!-- 示例模式：后端仍拒绝所有养成教育命令，这里只用本地示例数据做只读预览。 -->
      <div v-if="auth.demo" class="growth-banner" role="status">
        <CircleAlert :size="16" :stroke-width="1.8" />
        <span class="grow">
          示例数据，仅供预览，提交已禁用。退出示例模式并连接本人校园账号后可使用线上功能。
        </span>
      </div>
      <div v-else-if="auth.sessionValid === false" class="growth-banner">
        <CircleAlert :size="16" :stroke-width="1.8" />
        <span class="grow">登录已过期，请重新连接校园账号。</span>
        <button
          type="button"
          class="growth-banner-btn"
          @click="router.push('/connect')"
        >
          重新连接
        </button>
      </div>

      <div class="growth-tabs" role="tablist" aria-label="养成教育模块">
        <button
          v-for="(tab, index) in tabs"
          :id="tabId(tab.key)"
          :key="tab.key"
          type="button"
          role="tab"
          class="growth-tab"
          :class="{ active: activeTab === tab.key }"
          :aria-selected="activeTab === tab.key"
          :aria-controls="panelId(tab.key)"
          :tabindex="activeTab === tab.key ? 0 : -1"
          @click="activeTab = tab.key"
          @keydown="onTabKeydown($event, index)"
        >
          <component :is="tab.icon" :size="17" :stroke-width="1.7" />
          <span>{{ tab.label }}</span>
        </button>
      </div>

      <GrowthPlanPanel
        v-show="activeTab === 'plan'"
        :id="panelId('plan')"
        ref="planPanel"
        role="tabpanel"
        :aria-labelledby="tabId('plan')"
        :active="activeTab === 'plan'"
      />
      <GrowthActivityPanel
        v-show="activeTab === 'activity'"
        :id="panelId('activity')"
        ref="activityPanel"
        role="tabpanel"
        :aria-labelledby="tabId('activity')"
        :active="activeTab === 'activity'"
      />
      <GrowthSelfEvalPanel
        v-show="activeTab === 'self'"
        :id="panelId('self')"
        role="tabpanel"
        :aria-labelledby="tabId('self')"
        :active="activeTab === 'self'"
      />
      <GrowthScorePanel
        v-show="activeTab === 'scores'"
        :id="panelId('scores')"
        role="tabpanel"
        :aria-labelledby="tabId('scores')"
        :active="activeTab === 'scores'"
      />
    </template>
  </div>
</template>

<style scoped>
.growth-gate-card {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  text-align: center;
  gap: 8px;
  padding: 44px 24px;
}

.growth-gate-icon {
  width: 52px;
  height: 52px;
  border-radius: 16px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  background: var(--amber-soft);
  color: var(--amber);
  margin-bottom: 4px;
}

.growth-gate-icon.muted {
  background: var(--accent-soft);
  color: var(--muted);
}

.growth-gate-title {
  font-family: var(--serif);
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
}

.growth-gate-card .n-button {
  margin-top: 8px;
}

.growth-gate-card .growth-hint {
  max-width: 460px;
}
</style>
