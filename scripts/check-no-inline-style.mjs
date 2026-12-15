// 守卫：dist/index.html 不允许出现内联 <style>。
// 原因：Tauri 打包会给内联样式加 nonce 并写入 CSP style-src，一旦出现 nonce，
// 同指令的 'unsafe-inline' 按规范失效，Naive UI 运行时插入的样式会被全部拦截
// （滑杆高度 0、文本域尺寸异常）。开屏底色样式请放 public/boot.css 外链引入。
import { readFileSync } from "node:fs";

const html = readFileSync(new URL("../dist/index.html", import.meta.url), "utf8");
if (/<style[\s>]/i.test(html)) {
  console.error(
    "check-no-inline-style: dist/index.html 含有内联 <style>，会触发 CSP nonce 问题（详见 public/boot.css 注释）。请将开屏样式移至外链 CSS。",
  );
  process.exit(1);
}
console.log("check-no-inline-style: ok");
