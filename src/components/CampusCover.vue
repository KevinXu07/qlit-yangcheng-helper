<script setup lang="ts">
import { computed, onMounted, ref } from "vue";

import { useAppStore } from "../stores/app";
import coverDay from "../assets/campus/jinan-cover.webp";
import coverNight from "../assets/campus/jinan-cover-night.webp";

/**
 * 连接页左侧封面（对齐原版 CampusCover）：昼夜插画 + 日期标。
 * 进入时图片 1.09→1（1400ms）、日期标淡入上浮；悬停放大到 1.035。
 * 减少动态效果时不做入场动画。
 */
const app = useAppStore();
const entered = ref(false);
const hovering = ref(false);

const motion = computed(() => !app.reduceMotion);
const src = computed(() => (app.resolvedTheme === "dark" ? coverNight : coverDay));

const now = new Date();
const WEEKDAY = ["一", "二", "三", "四", "五", "六", "日"];
const dateText = `${`${now.getMonth() + 1}`.padStart(2, "0")}.${`${now.getDate()}`.padStart(
  2,
  "0",
)}`;
const metaText = `${now.getFullYear()} 年   ·   星期${WEEKDAY[(now.getDay() + 6) % 7]}`;

const imgScale = computed(() => {
  if (!motion.value) return 1;
  if (hovering.value) return 1.035;
  return entered.value ? 1 : 1.09;
});

onMounted(() => {
  if (!motion.value) {
    entered.value = true;
    return;
  }
  setTimeout(() => {
    entered.value = true;
  }, 75);
});
</script>

<template>
  <div
    class="campus-cover"
    @mouseenter="hovering = true"
    @mouseleave="hovering = false"
  >
    <img
      :src="src"
      alt=""
      class="cover-img"
      :style="{ transform: `scale(${imgScale})` }"
    />
    <div
      class="date-label"
      :class="{ entered: entered || !motion }"
    >
      <div class="date-text nums">{{ dateText }}</div>
      <div class="date-meta">
        <span class="seal-bar" />
        <span>{{ metaText }}</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.campus-cover {
  position: relative;
  flex: 11;
  min-width: 0;
  border-radius: 23px;
  overflow: hidden;
  background: var(--accent-soft);
}

.cover-img {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  transition: transform 1400ms cubic-bezier(0.22, 0.61, 0.21, 1);
}

.date-label {
  position: absolute;
  left: 32px;
  top: 30px;
  display: flex;
  flex-direction: column;
  gap: 7px;
  color: #232323;
  opacity: 0;
  transform: translateY(24%);
  transition:
    opacity 420ms ease-out,
    transform 560ms cubic-bezier(0.22, 0.61, 0.21, 1);
}

[data-theme="dark"] .date-label {
  color: #fff9ef;
}

.date-label.entered {
  opacity: 1;
  transform: translateY(0);
}

.date-text {
  font-size: 64px;
  font-weight: 600;
  line-height: 1.12;
  letter-spacing: -1.5px;
}

.date-meta {
  display: flex;
  align-items: center;
  gap: 9px;
  font-size: 15px;
  font-weight: 500;
}

.seal-bar {
  width: 23px;
  height: 3px;
  border-radius: 2px;
  background: var(--seal);
  flex-shrink: 0;
}

@media (max-width: 900px) {
  .campus-cover {
    display: none;
  }
}
</style>
