// 开屏第一帧主题：JS 包加载前按上次保存的主题（镜像在 localStorage）
// 或系统外观把 <html> 背景铺成对应底色，避免深色主题下白闪。
(function () {
  try {
    var mode = localStorage.getItem("qlit-theme-mode");
    var resolved = localStorage.getItem("qlit-theme-resolved");
    var dark;
    if (resolved === "dark") dark = true;
    else if (resolved === "light") dark = false;
    else if (mode === "dark") dark = true;
    else if (mode === "light") dark = false;
    else
      dark = !!(
        window.matchMedia &&
        window.matchMedia("(prefers-color-scheme: dark)").matches
      );
    var root = document.documentElement;
    root.dataset.theme = dark ? "dark" : "light";
    root.style.background = dark ? "#131313" : "#F5F4F1";
  } catch (e) {
    /* localStorage 不可用时保持默认底色 */
  }
})();
