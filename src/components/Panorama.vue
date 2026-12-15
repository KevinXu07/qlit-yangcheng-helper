<script setup lang="ts">
import { computed } from "vue";

import { useAppStore } from "../stores/app";
import flightImg from "../assets/campus/flight.webp";
import gliderImg from "../assets/campus/glider.webp";
import panoDay from "../assets/campus/jinan-panorama.webp";
import panoNight from "../assets/campus/jinan-panorama-night.webp";

/**
 * 总览全景头（对齐原版 panorama()）：右侧 874×208 全景图、
 * 左侧基色线性渐变 0/.20/.68、纸飞机（动）或滑翔机（减少动态）点缀，
 * 内容区在其上，整体高 208、圆角 24。
 */
defineSlots<{ default(): unknown }>();

const app = useAppStore();
const dark = computed(() => app.resolvedTheme === "dark");
const panoSrc = computed(() => (dark.value ? panoNight : panoDay));
const planeSrc = computed(() => (app.reduceMotion ? gliderImg : flightImg));
const base = computed(() => (dark.value ? "#25252A" : "#F0EDE7"));
const gradient = computed(
  () =>
    `linear-gradient(to right, ${base.value} 0%, ${base.value} 20%, transparent 68%)`,
);
</script>

<template>
  <div class="panorama" :style="{ background: base }">
    <div class="pano-sky">
      <img :src="panoSrc" alt="" class="pano-img" />
      <div class="pano-gradient" :style="{ background: gradient }" />
      <img :src="planeSrc" alt="" class="pano-plane" />
    </div>
    <div class="panorama-content">
      <slot />
    </div>
  </div>
</template>

<style scoped>
.panorama {
  position: relative;
  height: 208px;
  border-radius: 24px;
  overflow: hidden;
  flex-shrink: 0;
}

.pano-sky {
  position: absolute;
  top: 0;
  right: 0;
  width: min(874px, 100%);
  height: 208px;
}

.pano-img {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.pano-gradient {
  position: absolute;
  inset: 0;
}

.pano-plane {
  position: absolute;
  right: 256px;
  top: 6px;
  width: 228px;
  height: 106px;
  object-fit: contain;
}

.panorama-content {
  position: relative;
  height: 100%;
  padding: 20px 30px;
  display: flex;
  flex-direction: column;
}

@media (max-width: 900px) {
  .pano-plane {
    display: none;
  }
}
</style>
