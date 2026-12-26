const NATIVE_HOST = "org.sanskrit_coders.chrome_san";
const MENU_ID_NEW = "chrome-san-save-to-my-notes";
const MAX_HISTORY_ITEMS = 30;

const DEFAULT_SETTINGS = {
  prompt: "Save as a hugo site page linking to the source",
  backend: "opencode",
  workingDir: "/home/vvasuki/gitland",
  model: "",
  agent: "build",
  customCommand: "",
  skill: "url-note-saving",
  extraInstructions: "",
  profileLabel: "",
  showChromeNotifications: true,
  notifyOnStart: true,
  notifyOnComplete: true,
  showInSessionList: true,
};

function ensureContextMenu() {
  chrome.contextMenus.removeAll(() => {
    void chrome.runtime.lastError;
    // Single context-menu item stays at top level with no submenu.
    // Reuse-session is available via Alt+W (command) or the toolbar popup.
    chrome.contextMenus.create(
      {
        id: MENU_ID_NEW,
        title: "Save to my notes",
        contexts: ["selection", "link"],
      },
      () => {
        if (chrome.runtime.lastError) {
          console.error("chrome-san contextMenus.create error:", chrome.runtime.lastError.message);
        }
      },
    );
  });
}

chrome.runtime.onInstalled.addListener(() => {
  ensureContextMenu();
});

chrome.runtime.onStartup.addListener(() => {
  ensureContextMenu();
});

async function getSettings() {
  const stored = await chrome.storage.local.get("settings");
  return { ...DEFAULT_SETTINGS, ...(stored.settings || {}) };
}

async function getProfileEmail() {
  if (!chrome.identity?.getProfileUserInfo) return "";
  try {
    const info = await new Promise((resolve) => {
      chrome.identity.getProfileUserInfo({ accountStatus: "ANY" }, (res) => {
        if (chrome.runtime.lastError) {
          resolve({});
          return;
        }
        resolve(res || {});
      });
    });
    return (info && info.email) || "";
  } catch {
    return "";
  }
}

function captureSelectionInPage(linkUrl) {
  const sel = window.getSelection();
  const selectionText = sel ? sel.toString() : "";
  let selectionHtml = "";
  if (sel && sel.rangeCount > 0) {
    const container = document.createElement("div");
    for (let i = 0; i < sel.rangeCount; i += 1) {
      container.appendChild(sel.getRangeAt(i).cloneContents());
    }
    container.querySelectorAll("a[href]").forEach((a) => {
      try {
        a.setAttribute("href", new URL(a.getAttribute("href"), location.href).href);
      } catch {
        // Ignore malformed href
      }
    });
    container.querySelectorAll("img[src]").forEach((img) => {
      try {
        img.setAttribute("src", new URL(img.getAttribute("src"), location.href).href);
      } catch {
        // Ignore malformed src
      }
    });
    selectionHtml = container.innerHTML;
    if (selectionHtml.length > 50000) {
      selectionHtml = `${selectionHtml.slice(0, 50000)}\n<!-- truncated -->`;
    }
  }
  let linkText = "";
  let focusedLinkUrl = "";
  if (linkUrl) {
    const anchors = document.querySelectorAll("a[href]");
    for (const a of anchors) {
      if (a.href === linkUrl) {
        const txt = (a.innerText || a.textContent || "").trim();
        if (txt) {
          linkText = txt.slice(0, 500);
          break;
        }
      }
    }
  } else {
    const hoveredAnchor = [...document.querySelectorAll("a[href]:hover")].pop();
    const activeAnchor = document.activeElement?.closest?.("a[href]");
    const targetAnchor = hoveredAnchor || activeAnchor;
    if (targetAnchor && targetAnchor.href) {
      focusedLinkUrl = targetAnchor.href;
      linkText = (targetAnchor.innerText || targetAnchor.textContent || "").trim().slice(0, 500);
    }
  }
  const getMeta = (selector) =>
    document.querySelector(selector)?.getAttribute("content")?.trim() || "";
  return {
    selectionText,
    selectionHtml,
    linkText,
    focusedLinkUrl,
    pageTitle: document.title || "",
    url: location.href,
    canonicalUrl: document.querySelector('link[rel="canonical"]')?.href || "",
    lang: document.documentElement?.lang || "",
    meta: {
      author: getMeta('meta[name="author"]') || getMeta('meta[property="article:author"]'),
      description:
        getMeta('meta[name="description"]') || getMeta('meta[property="og:description"]'),
      siteName: getMeta('meta[property="og:site_name"]'),
      publishedTime:
        getMeta('meta[property="article:published_time"]') || getMeta('meta[name="date"]'),
      ogTitle: getMeta('meta[property="og:title"]'),
    },
  };
}

async function extractTabSelection(tab, frameId, fallbackSelectionText, fallbackUrl, linkUrl) {
  const fallback = {
    selectionText: fallbackSelectionText || "",
    selectionHtml: "",
    linkUrl: linkUrl || "",
    linkText: "",
    pageTitle: tab?.title || "",
    url: fallbackUrl || tab?.url || "",
    canonicalUrl: "",
    lang: "",
    meta: {
      author: "",
      description: "",
      siteName: "",
      publishedTime: "",
      ogTitle: "",
    },
  };

  if (!tab?.id || !chrome.scripting?.executeScript) {
    return fallback;
  }

  try {
    const target =
      typeof frameId === "number" && frameId >= 0
        ? { tabId: tab.id, frameIds: [frameId] }
        : { tabId: tab.id };
    const results = await chrome.scripting.executeScript({
      target,
      func: captureSelectionInPage,
      args: [linkUrl || ""],
    });
    const captured = results?.[0]?.result;
    if (!captured) return fallback;
    return {
      ...fallback,
      ...captured,
      selectionText: captured.selectionText || fallback.selectionText,
      linkUrl: linkUrl || captured.focusedLinkUrl || "",
      linkText: captured.linkText || "",
      url: captured.url || fallback.url,
      pageTitle: captured.pageTitle || fallback.pageTitle,
    };
  } catch (err) {
    console.warn("chrome-san executeScript fallback:", err);
    return fallback;
  }
}

function sendNative(payload) {
  return new Promise((resolve) => {
    chrome.runtime.sendNativeMessage(NATIVE_HOST, payload, (response) => {
      if (chrome.runtime.lastError) {
        resolve({
          ok: false,
          error: `Native host error (${NATIVE_HOST}): ${chrome.runtime.lastError.message}`,
        });
        return;
      }
      if (!response) {
        resolve({
          ok: false,
          error: `Native host (${NATIVE_HOST}) returned an empty response.`,
        });
        return;
      }
      resolve(response);
    });
  });
}

async function setBadge(tabId, text, color, clearAfterMs) {
  try {
    const opts = tabId ? { tabId, text } : { text };
    await chrome.action.setBadgeText(opts);
    if (color) {
      await chrome.action.setBadgeBackgroundColor(tabId ? { tabId, color } : { color });
    }
    if (clearAfterMs > 0) {
      setTimeout(() => {
        void chrome.action.setBadgeText(tabId ? { tabId, text: "" } : { text: "" });
      }, clearAfterMs);
    }
  } catch {
    // Tab might already be closed
  }
}

function showNotification(title, message) {
  try {
    chrome.notifications.create({
      type: "basic",
      iconUrl: "icons/icon128.png",
      title,
      message: message.slice(0, 280),
    });
  } catch (err) {
    console.error("chrome-san notification error:", err);
  }
}

async function appendHistory(entry) {
  const stored = await chrome.storage.local.get("history");
  const history = Array.isArray(stored.history) ? stored.history : [];
  history.unshift(entry);
  if (history.length > MAX_HISTORY_ITEMS) {
    history.length = MAX_HISTORY_ITEMS;
  }
  await chrome.storage.local.set({ history });
}

async function invokeSave({
  tab,
  frameId,
  fallbackSelectionText,
  fallbackUrl,
  linkUrl,
  overridePrompt,
  reuseSession = false,
  allowPageFallback = false,
  checkShiftModifier = false,
}) {
  const shiftProbePromise = checkShiftModifier
    ? sendNative({ action: "probeShift" })
    : Promise.resolve({ ok: true, shift: false });
  const [settings, profileEmail, captured, shiftProbe] = await Promise.all([
    getSettings(),
    getProfileEmail(),
    extractTabSelection(tab, frameId, fallbackSelectionText, fallbackUrl, linkUrl),
    shiftProbePromise,
  ]);
  const effectiveReuseSession = Boolean(reuseSession) || Boolean(shiftProbe?.shift);
  const prompt = (overridePrompt && overridePrompt.trim()) || settings.prompt;

  let effectiveLinkUrl = captured.linkUrl;
  let effectiveLinkText = captured.linkText;
  if (
    allowPageFallback &&
    !captured.selectionText.trim() &&
    !captured.selectionHtml.trim() &&
    !effectiveLinkUrl.trim() &&
    /^https?:\/\//i.test(captured.url || "")
  ) {
    effectiveLinkUrl = captured.url;
    effectiveLinkText = captured.pageTitle || "";
  }

  if (!captured.selectionText.trim() && !captured.selectionHtml.trim() && !effectiveLinkUrl.trim()) {
    const errMsg = "No selected text, target link, or saveable page URL found.";
    await setBadge(tab?.id, "!", "#dc2626", 8000);
    showNotification("chrome-san: Nothing selected", errMsg);
    return { ok: false, error: errMsg };
  }

  await setBadge(tab?.id, "…", "#d97706", 0);

  const payload = {
    action: "invoke",
    prompt,
    selectionText: captured.selectionText,
    selectionHtml: captured.selectionHtml,
    linkUrl: effectiveLinkUrl,
    linkText: effectiveLinkText,
    url: captured.url,
    canonicalUrl: captured.canonicalUrl,
    pageTitle: captured.pageTitle,
    lang: captured.lang,
    meta: captured.meta,
    profileLabel: settings.profileLabel || "",
    profileEmail,
    backend: settings.backend,
    workingDir: settings.workingDir,
    model: settings.model,
    agent: settings.agent,
    customCommand: settings.customCommand,
    skill: settings.skill ?? DEFAULT_SETTINGS.skill,
    extraInstructions: settings.extraInstructions ?? DEFAULT_SETTINGS.extraInstructions,
    notifyOnStart: settings.notifyOnStart,
    notifyOnComplete: settings.notifyOnComplete,
    showInSessionList: settings.showInSessionList,
    reuseSession: effectiveReuseSession,
    checkShiftModifier: Boolean(checkShiftModifier),
  };

  const resp = await sendNative(payload);

  await appendHistory({
    id: `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    timestamp: Date.now(),
    ok: Boolean(resp?.ok),
    error: resp?.error || "",
    sessionId: resp?.sessionId || "",
    reused: Boolean(resp?.reused),
    backend: resp?.backend || settings.backend,
    pageTitle: effectiveLinkText || captured.pageTitle,
    url: effectiveLinkUrl || captured.url,
    snippet: (captured.selectionText || effectiveLinkUrl || "").trim().slice(0, 180),
    payload,
  });

  if (resp?.ok) {
    await setBadge(tab?.id, "✓", "#16a34a", 5000);
    if (settings.showChromeNotifications) {
      const reusedTag = resp.reused ? " (reused)" : "";
      const targetLabel = resp.sessionId
        ? `Session ${resp.sessionId}${reusedTag}`
        : resp.pid
          ? `PID ${resp.pid}`
          : resp.backend || "AI";
      showNotification(
        "chrome-san: Sent to AI",
        `${targetLabel}\n${effectiveLinkText || captured.pageTitle || effectiveLinkUrl || captured.url}`,
      );
    }
  } else {
    await setBadge(tab?.id, "!", "#dc2626", 12000);
    showNotification(
      "chrome-san: Failed to invoke AI",
      resp?.error || "Unknown error invoking native host.",
    );
  }

  return resp;
}

chrome.contextMenus.onClicked.addListener((info, tab) => {
  if (info.menuItemId !== MENU_ID_NEW) return;
  void invokeSave({
    tab,
    frameId: info.frameId,
    fallbackSelectionText: info.selectionText,
    fallbackUrl: info.pageUrl || info.frameUrl,
    linkUrl: info.linkUrl || "",
    reuseSession: false,
    checkShiftModifier: true,
  });
});

chrome.commands.onCommand.addListener((command, tab) => {
  if (command !== "save-to-my-notes" && command !== "save-to-my-notes-reuse") return;
  void (async () => {
    const targetTab =
      tab || (await chrome.tabs.query({ active: true, currentWindow: true }))[0];
    await invokeSave({
      tab: targetTab,
      reuseSession: command === "save-to-my-notes-reuse",
      allowPageFallback: true,
    });
  })();
});

chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (!message || typeof message !== "object") {
    sendResponse({ ok: false, error: "Invalid internal message" });
    return false;
  }

  if (message.type === "ping") {
    void sendNative({ action: "ping" }).then(sendResponse);
    return true;
  }

  if (message.type === "saveConfig") {
    const s = { ...DEFAULT_SETTINGS, ...(message.settings || {}) };
    void sendNative({
      action: "saveConfig",
      config: {
        backend: s.backend,
        working_dir: s.workingDir,
        default_prompt: s.prompt,
        model: s.model,
        agent: s.agent,
        custom_command: s.customCommand,
        skill: s.skill,
        extra_instructions: s.extraInstructions,
        notify_on_start: Boolean(s.notifyOnStart),
        notify_on_complete: Boolean(s.notifyOnComplete),
        show_in_session_list: Boolean(s.showInSessionList),
      },
    }).then(sendResponse);
    return true;
  }

  if (message.type === "saveSelectionFromPopup") {
    void (async () => {
      const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
      const res = await invokeSave({
        tab,
        overridePrompt: message.overridePrompt,
        reuseSession: Boolean(message.reuseSession),
        allowPageFallback: true,
      });
      sendResponse(res);
    })();
    return true;
  }

  if (message.type === "retryHistoryItem") {
    void (async () => {
      const payload = message.payload;
      if (!payload) {
        sendResponse({ ok: false, error: "Missing payload for retry" });
        return;
      }
      const resp = await sendNative(payload);
      await appendHistory({
        id: `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
        timestamp: Date.now(),
        ok: Boolean(resp?.ok),
        error: resp?.error || "",
        sessionId: resp?.sessionId || "",
        backend: resp?.backend || payload.backend || "opencode",
        pageTitle: payload.pageTitle || "",
        url: payload.url || "",
        snippet: (payload.selectionText || "").trim().slice(0, 180),
        payload,
      });
      sendResponse(resp);
    })();
    return true;
  }

  sendResponse({ ok: false, error: `Unknown message type: ${message.type}` });
  return false;
});
