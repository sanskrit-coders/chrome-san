const NATIVE_HOST = "org.sanskrit_coders.chrome_san";
const MENU_ID_REUSE = "chrome-san-save-to-my-notes-reuse";

function ensureContextMenu() {
  chrome.contextMenus.removeAll(() => {
    void chrome.runtime.lastError;
    chrome.contextMenus.create(
      {
        id: MENU_ID_REUSE,
        title: "Save to my notes (reuse session)",
        contexts: ["selection", "link"],
      },
      () => {
        if (chrome.runtime.lastError) {
          console.error(
            "chrome-san (reuse) contextMenus.create error:",
            chrome.runtime.lastError.message,
          );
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
  }
  const getMeta = (selector) =>
    document.querySelector(selector)?.getAttribute("content")?.trim() || "";
  return {
    selectionText,
    selectionHtml,
    linkText,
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
      linkUrl: linkUrl || "",
      linkText: captured.linkText || "",
      url: captured.url || fallback.url,
      pageTitle: captured.pageTitle || fallback.pageTitle,
    };
  } catch (err) {
    console.warn("chrome-san (reuse) executeScript fallback:", err);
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

function showNotification(title, message) {
  try {
    chrome.notifications.create({
      type: "basic",
      iconUrl: "icons/icon128.png",
      title,
      message: message.slice(0, 280),
    });
  } catch (err) {
    console.error("chrome-san (reuse) notification error:", err);
  }
}

chrome.contextMenus.onClicked.addListener((info, tab) => {
  if (info.menuItemId !== MENU_ID_REUSE) return;
  void (async () => {
    const profileEmail = await getProfileEmail();
    const captured = await extractTabSelection(
      tab,
      info.frameId,
      info.selectionText,
      info.pageUrl || info.frameUrl,
      info.linkUrl || "",
    );
    if (!captured.selectionText.trim() && !captured.selectionHtml.trim() && !captured.linkUrl.trim()) {
      showNotification("chrome-san: Nothing selected", "No selected text or target link found.");
      return;
    }

    // Inherits prompt, workingDir, skill, model, agent, etc. from ~/.config/chrome-san/config.json.
    const resp = await sendNative({
      action: "invoke",
      selectionText: captured.selectionText,
      selectionHtml: captured.selectionHtml,
      linkUrl: captured.linkUrl,
      linkText: captured.linkText,
      url: captured.url,
      canonicalUrl: captured.canonicalUrl,
      pageTitle: captured.pageTitle,
      lang: captured.lang,
      meta: captured.meta,
      profileEmail,
      reuseSession: true,
    });

    if (resp?.ok) {
      const reusedTag = resp.reused ? " (reused)" : "";
      const targetLabel = resp.sessionId
        ? `Session ${resp.sessionId}${reusedTag}`
        : resp.backend || "AI";
      showNotification(
        "chrome-san: Sent to AI",
        `${targetLabel}\n${captured.linkText || captured.pageTitle || captured.linkUrl || captured.url}`,
      );
    } else {
      showNotification(
        "chrome-san: Failed to invoke AI",
        resp?.error || "Unknown error invoking native host.",
      );
    }
  })();
});
