<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useRouter } from "vue-router";
import { NButton } from "naive-ui";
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

const auth = useAuthStore();
const growth = useGrowthStore();
const router = useRouter();

const tabs = [
  { key: "plan", label: "制定计划", icon: ClipboardList },
  { key: "activity", label: "养成活动", icon: PartyPopper },
  { key: "self", label: "学生自评", icon: Star },
  { key: "scores", label: "养成成绩", icon: Award },
] as const;

type TabKey = (typeof tabs)[number]["key"];

const activeTab = ref<TabKey>("plan");
const connected = computed(() => auth.demo || auth.session.stored);

// 每次进入页面重置缓存；各面板在激活且未加载时自行拉取。
growth.reset();
watch(
  () => auth.demo,
  () => {
    growth.reset();
    activeTab.value = "plan";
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
  if (!auth.demo && !auth.snapshot) {
    void auth.loadSnapshot().catch(() => undefined);
  }
});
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

    <section v-if="auth.demo" class="growth-card growth-gate-card">
      <span class="growth-gate-icon">
        <CircleAlert :size="26" :stroke-width="1.7" />
      </span>
      <h2 class="serif growth-gate-title">示例模式不连接校园平台</h2>
      <p class="growth-hint">
        请先点击右上角「示例模式」退出，然后连接本人的校园账号，再使用养成教育线上功能。
      </p>
    </section>

    <section v-else-if="!connected" class="growth-card growth-gate-card">
      <span class="growth-gate-icon muted">
        <Link2Off :size="26" :stroke-width="1.7" />
      </span>
      <h2 class="serif growth-gate-title">还没有连接校园账号</h2>
      <p class="growth-hint">连接本人账号后才能查看和提交养成教育记录。</p>
      <NButton type="primary" @click="router.push('/connect')">去连接</NButton>
    </section>

    <template v-else>
      <div v-if="auth.sessionValid === false" class="growth-banner">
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
          v-for="tab in tabs"
          :key="tab.key"
          type="button"
          role="tab"
          class="growth-tab"
          :class="{ active: activeTab === tab.key }"
          :aria-selected="activeTab === tab.key"
          @click="activeTab = tab.key"
        >
          <component :is="tab.icon" :size="17" :stroke-width="1.7" />
          <span>{{ tab.label }}</span>
        </button>
      </div>

      <GrowthPlanPanel v-show="activeTab === 'plan'" :active="activeTab === 'plan'" />
      <GrowthActivityPanel
        v-show="activeTab === 'activity'"
        :active="activeTab === 'activity'"
      />
      <GrowthSelfEvalPanel
        v-show="activeTab === 'self'"
        :active="activeTab === 'self'"
      />
      <GrowthScorePanel
        v-show="activeTab === 'scores'"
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
