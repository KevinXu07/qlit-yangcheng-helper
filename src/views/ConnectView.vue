<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useRouter } from "vue-router";
import { NButton, NInput, useDialog } from "naive-ui";
import { ChevronDown, ChevronRight } from "lucide-vue-next";

import CampusCover from "../components/CampusCover.vue";
import { errorText, ipc } from "../api/ipc";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import { useStudioStore } from "../stores/studio";

const app = useAppStore();
const auth = useAuthStore();
const studio = useStudioStore();
const router = useRouter();
const dialog = useDialog();

const manualOpen = ref(false);
const raw = ref("");
/** 最近一次自动抓取填入的凭据（已在后端校验并存储）；确认时不再重复联网校验。 */
const capturedSession = ref("");
const resultText = ref("");
const resultTone = ref<"ok" | "muted" | "err">("muted");
const validating = ref(false);

const capture = computed(() => app.boot?.auth_capture);

function afterConnected(): void {
  // 新账号生效：工作台快照作废并按设置决定落点（对齐原版 auto_goto_studio）。
  studio.view = null;
  studio.showToast("success", "连接成功");
  void router.push(app.settings.auto_goto_studio ? "/studio" : "/");
}

async function enterDemo(): Promise<void> {
  try {
    await ipc.setDemo(true);
    auth.demo = true;
    auth.sessionValid = true;
    auth.snapshot = null;
    studio.view = null;
    void router.push("/");
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

async function validateManual(): Promise<void> {
  if (auth.demo || studio.busy) return;
  if (!raw.value.trim()) {
    resultText.value = "请检查凭据格式";
    resultTone.value = "err";
    return;
  }
  // 自动填入的凭据后端已校验并存储，直接确认进入（避免重复请求与网络抖动）。
  if (
    capturedSession.value &&
    raw.value.trim() === capturedSession.value &&
    auth.session.stored
  ) {
    raw.value = "";
    capturedSession.value = "";
    resultText.value = "";
    afterConnected();
    return;
  }
  validating.value = true;
  resultText.value = "校验中…";
  resultTone.value = "muted";
  try {
    const result = await auth.importSession(raw.value);
    if (result.valid) {
      raw.value = "";
      capturedSession.value = "";
      resultText.value = "";
      afterConnected();
    } else {
      resultText.value = `未能连接 · ${result.detail.slice(0, 40)}`;
      resultTone.value = "err";
    }
  } catch (error) {
    resultText.value = `未能连接 · ${errorText(error).slice(0, 40)}`;
    resultTone.value = "err";
  } finally {
    validating.value = false;
  }
}

function confirmStartCapture(): void {
  dialog.warning({
    title: "开始自动抓取",
    content:
      "将把系统代理临时设为 127.0.0.1，并在当前用户证书库安装本地 CA，仅解密 pass.qlit.edu.cn 的流量。结束或取消后恢复代理并移除证书。安装/移除证书时可能弹出系统安全确认框，请点击「是」（确认框可能被本窗口挡住）。请先完全退出微信（含托盘）。",
    positiveText: "开始抓取",
    negativeText: "取消",
    onPositiveClick: async () => {
      try {
        await auth.startCapture();
      } catch (error) {
        studio.showToast("error", errorText(error));
      }
    },
  });
}

async function stopCapture(): Promise<void> {
  try {
    await auth.stopCapture();
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

async function removeCa(): Promise<void> {
  try {
    const detail = await auth.removeCaptureCa();
    studio.showToast("success", detail);
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

// 自动抓取成功：把凭据自动填入手动输入框并停留确认（不直接跳页）。
// 凭据此时已在后端校验通过并存入安全存储；点「校验并使用」走与手动导入
// 相同的确认路径（按 auto_goto_studio 决定落点），也可直接离开，后端凭据已生效。
watch(
  () => auth.captureResult,
  (result) => {
    if (!result?.valid) return;
    manualOpen.value = true;
    if (result.session) {
      raw.value = result.session;
      capturedSession.value = result.session;
    }
    resultText.value = result.session
      ? "已捕获并自动填入（已存入安全存储）。确认无误后点「校验并使用」进入，或直接离开本页。"
      : "连接成功";
    resultTone.value = "ok";
    studio.view = null;
    studio.showToast("success", "连接成功");
  },
);
</script>

<template>
  <div class="connect-root">
    <div class="connect-card">
      <CampusCover />

      <div class="form-side">
        <div class="form-inner">
          <div class="intro">
            <p class="eyebrow">齐鲁理工学院 · 济南校区</p>
            <h1 class="serif title">连接校园账号</h1>
            <p class="desc">
              仅限本人账号。登录信息保存在本机安全存储中，请勿分享。
            </p>
          </div>

          <div class="example">
            <n-button
              type="primary"
              block
              class="example-btn"
              @click="enterDemo"
            >
              体验示例数据
            </n-button>
            <p class="aux">
              使用本地模板，提交仅作演示。点击右上角「示例模式」可退出。
            </p>
          </div>

          <div class="divider" />

          <button
            type="button"
            class="manual-toggle"
            @click="manualOpen = !manualOpen"
          >
            <component
              :is="manualOpen ? ChevronDown : ChevronRight"
              :size="16"
              :stroke-width="1.8"
            />
            <span>手动输入登录凭据</span>
          </button>

          <div v-if="manualOpen" class="manual-area">
            <n-input
              v-model:value="raw"
              type="password"
              show-password-on="click"
              placeholder="仅输入本人的登录凭据"
              :disabled="validating"
              @keydown.enter.prevent="validateManual"
            />
            <div class="validate-row">
              <n-button
                :loading="validating"
                class="ghost-btn"
                @click="validateManual"
              >
                校验并使用
              </n-button>
              <p
                v-if="resultText"
                class="result-text"
                :class="resultTone"
              >
                {{ resultText }}
              </p>
            </div>

            <!-- 自动抓取：已验证的 Windows/macOS 能力，保留在手动区内 -->
            <div v-if="capture && !capture.blocked" class="capture-block">
              <div class="capture-head">
                <span class="capture-title">自动抓取微信登录</span>
                <span class="capture-status">
                  {{
                    auth.capturing
                      ? "进行中"
                      : auth.captureResult
                        ? auth.captureResult.valid
                          ? "已完成"
                          : "已结束"
                        : "未开始"
                  }}
                </span>
              </div>
              <p class="capture-note">
                将临时把系统代理设为 127.0.0.1，并在当前用户证书库安装本地 CA。
                只解密 pass.qlit.edu.cn，其他流量直通；结束或取消后恢复设置并移除证书。
              </p>
              <p v-if="auth.captureDetail" class="capture-detail">
                {{ auth.captureDetail }}
              </p>
              <div class="row">
                <n-button
                  v-if="!auth.capturing"
                  type="primary"
                  size="small"
                  @click="confirmStartCapture"
                >
                  开始抓取
                </n-button>
                <n-button
                  v-else
                  type="warning"
                  size="small"
                  @click="stopCapture"
                >
                  停止
                </n-button>
                <n-button
                  v-if="capture.ca_installed"
                  size="small"
                  quaternary
                  @click="removeCa"
                >
                  清除抓取证书
                </n-button>
              </div>
              <p class="capture-note">
                开始前完全退出微信（含托盘），然后重新打开并在微服务中登录。
              </p>
            </div>
            <div v-else-if="capture" class="capture-block">
              <p class="capture-note warn">
                <strong>{{ capture.feature }}不可用。</strong>{{ capture.reason }}
              </p>
              <ul v-if="capture.alternatives.length" class="alts">
                <li v-for="item in capture.alternatives" :key="item">
                  {{ item }}
                </li>
              </ul>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.connect-root {
  min-height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 8px 36px 30px;
}

.connect-card {
  display: flex;
  width: 100%;
  max-width: 1220px;
  height: min(776px, calc(100vh - 114px));
  min-height: 520px;
  padding: 12px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 32px;
  box-shadow: var(--card-shadow);
}

.form-side {
  flex: 10;
  min-width: 0;
  display: flex;
  padding: 12px 38px;
  overflow-y: auto;
}

.form-inner {
  margin: auto 0;
  width: 100%;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.intro {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.eyebrow {
  font-size: 14px;
  font-weight: 600;
  color: var(--accent);
  letter-spacing: 0.08em;
}

.title {
  font-size: 33px;
  font-weight: 600;
  line-height: 1.25;
  color: var(--text);
}

.desc {
  font-size: 14px;
  color: var(--text-soft);
  line-height: 1.6;
}

.example {
  margin-top: 10px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.example-btn {
  height: 44px;
  font-size: 14px;
  font-weight: 500;
}

.aux {
  font-size: 13px;
  color: var(--text-soft);
  line-height: 1.55;
}

.manual-toggle {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 6px 0;
  border: none;
  background: transparent;
  color: var(--muted);
  font-size: 13px;
  cursor: pointer;
  align-self: flex-start;
}

.manual-toggle:hover {
  color: var(--text-soft);
}

.manual-area {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-top: 4px;
  animation: manual-in 220ms ease-out;
}

@keyframes manual-in {
  from {
    opacity: 0;
    transform: translateY(-4px);
  }
  to {
    opacity: 1;
    transform: translateY(0);
  }
}

html[data-reduce-motion="1"] .manual-area {
  animation: none;
}

.validate-row {
  display: flex;
  align-items: center;
  gap: 12px;
}

.ghost-btn {
  height: 38px;
  flex-shrink: 0;
}

.result-text {
  flex: 1;
  min-width: 0;
  font-size: 13px;
  line-height: 1.5;
}

.result-text.muted {
  color: var(--muted);
}

.result-text.err {
  color: var(--err);
}

.result-text.ok {
  color: var(--ok);
}

.capture-block {
  margin-top: 10px;
  padding-top: 14px;
  border-top: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.capture-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.capture-title {
  font-size: 13px;
  font-weight: 600;
  color: var(--text);
}

.capture-status {
  font-size: 12px;
  color: var(--muted);
}

.capture-note {
  font-size: 12.5px;
  color: var(--muted);
  line-height: 1.6;
}

.capture-note.warn {
  color: var(--warn);
}

.capture-detail {
  font-size: 12.5px;
  color: var(--text-soft);
  line-height: 1.6;
  word-break: break-all;
}

.alts {
  margin: 0;
  padding-left: 16px;
  font-size: 12.5px;
  color: var(--muted);
  line-height: 1.6;
}

@media (max-width: 900px) {
  .connect-root {
    padding: 8px 16px 20px;
  }

  .connect-card {
    height: auto;
    min-height: 0;
  }

  .form-side {
    padding: 20px 22px;
  }
}
</style>
