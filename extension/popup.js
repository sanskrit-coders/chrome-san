const DEFAULT_PROMPT = "Save as a hugo site page linking to the source";

const hostStatusPill = document.getElementById("hostStatusPill");
const statusBanner = document.getElementById("statusBanner");
const quickPrompt = document.getElementById("quickPrompt");
const saveBtn = document.getElementById("saveBtn");
const saveReuseBtn = document.getElementById("saveReuseBtn");
const openOptionsBtn = document.getElementById("openOptionsBtn");
const clearHistoryBtn = document.getElementById("clearHistoryBtn");
const historyList = document.getElementById("historyList");

function showBanner(kind, text) {
  statusBanner.textContent = text;
  statusBanner.className = `status-banner ${kind}`;
}

function hideBanner() {
  statusBanner.className = "status-banner hidden";
  statusBanner.textContent = "";
}

async function refreshStatus() {
  hostStatusPill.textContent = "Checking…";
  hostStatusPill.className = "pill";
  const resp = await chrome.runtime.sendMessage({ type: "ping" });
  if (resp?.ok) {
    const model = resp.defaultModel ? ` (${resp.defaultModel})` : "";
    hostStatusPill.textContent = `OpenCode ready`;
    hostStatusPill.title = `${resp.opencodeVersion || "opencode"}${model}`;
    hostStatusPill.className = "pill ok";
  } else {
    hostStatusPill.textContent = "Host error";
    hostStatusPill.className = "pill err";
    showBanner(
      "err",
      resp?.error ||
        "Cannot reach chrome-san native host. Run install.sh in the chrome-san repo.",
    );
  }
}

function formatTime(ts) {
  try {
    return new Date(ts).toLocaleString();
  } catch {
    return String(ts);
  }
}

async function renderHistory() {
  const { history = [] } = await chrome.storage.local.get("history");
  if (!Array.isArray(history) || history.length === 0) {
    historyList.innerHTML =
      '<div class="hint">No saves dispatched yet. Select text on any page, right-click, and pick “Save to my notes”.</div>';
    return;
  }

  historyList.innerHTML = "";
  for (const item of history) {
    const card = document.createElement("div");
    card.className = "history-item";

    const title = document.createElement("div");
    title.className = "history-title";
    title.textContent = `${item.ok ? "✓" : "✕"} ${item.pageTitle || item.url || "Selection"}`;
    card.appendChild(title);

    const meta = document.createElement("div");
    meta.className = "history-meta";
    const idText = item.sessionId
      ? ` · ${item.sessionId}${item.reused ? " (reused)" : ""}`
      : "";
    meta.textContent = `${formatTime(item.timestamp)} · ${item.backend || "opencode"}${idText}`;
    card.appendChild(meta);

    if (item.snippet) {
      const snip = document.createElement("div");
      snip.className = "history-snippet";
      snip.textContent = item.snippet;
      card.appendChild(snip);
    }

    if (!item.ok && item.error) {
      const err = document.createElement("div");
      err.className = "hint";
      err.style.color = "var(--err-fg)";
      err.textContent = item.error;
      card.appendChild(err);
    }

    const actions = document.createElement("div");
    actions.className = "history-actions";

    if (item.sessionId) {
      const copyBtn = document.createElement("button");
      copyBtn.type = "button";
      copyBtn.textContent = "Copy session ID";
      copyBtn.addEventListener("click", async () => {
        try {
          await navigator.clipboard.writeText(item.sessionId);
          copyBtn.textContent = "Copied";
          setTimeout(() => {
            copyBtn.textContent = "Copy session ID";
          }, 1500);
        } catch (e) {
          showBanner("err", `Clipboard copy failed: ${e}`);
        }
      });
      actions.appendChild(copyBtn);
    }

    if (item.payload) {
      const retryBtn = document.createElement("button");
      retryBtn.type = "button";
      retryBtn.textContent = item.ok ? "Re-run" : "Retry";
      retryBtn.addEventListener("click", async () => {
        retryBtn.disabled = true;
        retryBtn.textContent = "Running…";
        const res = await chrome.runtime.sendMessage({
          type: "retryHistoryItem",
          payload: item.payload,
        });
        if (res?.ok) {
          showBanner("ok", `Dispatched ${res.sessionId || "task"}`);
        } else {
          showBanner("err", res?.error || "Retry failed");
        }
        await renderHistory();
      });
      actions.appendChild(retryBtn);
    }

    card.appendChild(actions);
    historyList.appendChild(card);
  }
}

async function init() {
  const { settings = {} } = await chrome.storage.local.get("settings");
  quickPrompt.value = settings.prompt || DEFAULT_PROMPT;
  await Promise.all([refreshStatus(), renderHistory()]);
}

async function triggerPopupSave(reuseSession, btn, idleLabel) {
  hideBanner();
  saveBtn.disabled = true;
  saveReuseBtn.disabled = true;
  btn.textContent = "Sending…";
  try {
    const res = await chrome.runtime.sendMessage({
      type: "saveSelectionFromPopup",
      overridePrompt: quickPrompt.value,
      reuseSession,
    });
    if (res?.ok) {
      const reusedTag = res.reused ? " (reused)" : "";
      showBanner(
        "ok",
        `Dispatched to ${res.backend || "opencode"}${res.sessionId ? ` (${res.sessionId}${reusedTag})` : ""}`,
      );
    } else {
      showBanner("err", res?.error || "Failed to dispatch selection.");
    }
    await renderHistory();
  } finally {
    saveBtn.disabled = false;
    saveReuseBtn.disabled = false;
    btn.textContent = idleLabel;
  }
}

saveBtn.addEventListener("click", () => {
  void triggerPopupSave(false, saveBtn, "Save to my notes");
});

saveReuseBtn.addEventListener("click", () => {
  void triggerPopupSave(true, saveReuseBtn, "Reuse session");
});

openOptionsBtn.addEventListener("click", () => {
  chrome.runtime.openOptionsPage();
});

clearHistoryBtn.addEventListener("click", async () => {
  await chrome.storage.local.set({ history: [] });
  await renderHistory();
});

void init();
