import { createRouter, createWebHashHistory } from "vue-router";

const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: "/", name: "overview", component: () => import("../views/OverviewView.vue") },
    { path: "/studio", name: "studio", component: () => import("../views/StudioView.vue") },
    { path: "/growth", name: "growth", component: () => import("../views/GrowthView.vue") },
    {
      path: "/settings",
      name: "settings",
      component: () => import("../views/SettingsView.vue"),
    },
    { path: "/connect", name: "connect", component: () => import("../views/ConnectView.vue") },
    // 旧路径兼容：已合并入济南版四页结构。
    { path: "/login", redirect: "/connect" },
    { path: "/records", redirect: "/studio" },
    { path: "/plan", redirect: "/growth" },
    { path: "/activity", redirect: "/growth" },
    { path: "/scores", redirect: "/growth" },
    { path: "/ai", redirect: "/settings" },
    { path: "/logs", redirect: "/settings" },
    { path: "/:pathMatch(.*)*", redirect: "/" },
  ],
});

export default router;
