import { createRouter, createWebHashHistory } from "vue-router";

const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: "/", name: "home", component: () => import("../views/HomeView.vue") },
    { path: "/login", name: "login", component: () => import("../views/LoginView.vue") },
    {
      path: "/records",
      name: "records",
      component: () => import("../views/RecordsView.vue"),
    },
    { path: "/ai", name: "ai", component: () => import("../views/AiView.vue") },
    { path: "/logs", name: "logs", component: () => import("../views/LogsView.vue") },
    {
      path: "/settings",
      name: "settings",
      component: () => import("../views/SettingsView.vue"),
    },
    { path: "/:pathMatch(.*)*", redirect: "/" },
  ],
});

export default router;
