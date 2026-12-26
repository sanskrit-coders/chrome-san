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

const form = document.getElementById("settingsForm");
const hostStatusPill = document.getElementById("hostStatusPill");
const statusBanner = document.getElementById("statusBanner");
const extIdCode = document.getElementById("extIdCode");

const fields = {
  prompt: document.getElementById("prompt"),
  backend: document.getElementById("backend"),
  workingDir: document.getElementById("workingDir"),
  model: document.getElementById("model"),
  agent: document.getElementById("agent"),
  customCommand: document.getElementById("customCommand"),
  skill: document.getElementById("skill"),
  extraInstructions: document.getElementById("extraInstructions"),
  profileLabel: document.getElementById("profileLabel"),
  showChromeNotifications: document.getElementById("showChromeNotifications"),
  notifyOnStart: document.getElementById("notifyOnStart"),
  notifyOnComplete: document.getElementById("notifyOnComplete"),
  showInSessionList: document.getElementById("showInSessionList"),
};

function showBanner(kind, text) {
  statusBanner.textContent = text;
  statusBanner.className = `status-banner ${kind}`;
}

function populateForm(settings) {
  const s = { ...DEFAULT_SETTINGS, ...settings };
  fields.prompt.value = s.prompt;
  fields.backend.value = s.backend;
  fields.workingDir.value = s.workingDir;
  fields.model.value = s.model;
  fields.agent.value = s.agent;
  fields.customCommand.value = s.customCommand;
  fields.skill.value = s.skill;
  fields.extraInstructions.value = s.extraInstructions;
  fields.profileLabel.value = s.profileLabel;
  fields.showChromeNotifications.checked = Boolean(s.showChromeNotifications);
  fields.notifyOnStart.checked = Boolean(s.notifyOnStart);
  fields.notifyOnComplete.checked = Boolean(s.notifyOnComplete);
  fields.showInSessionList.checked = Boolean(s.showInSessionList);
}

function readForm() {
  return {
    prompt: fields.prompt.value.trim() || DEFAULT_SETTINGS.prompt,
    backend: fields.backend.value,
    workingDir: fields.workingDir.value.trim() || DEFAULT_SETTINGS.workingDir,
    model: fields.model.value.trim(),
    agent: fields.agent.value.trim(),
    customCommand: fields.customCommand.value.trim(),
    skill: fields.skill.value.trim(),
    extraInstructions: fields.extraInstructions.value.trim(),
    profileLabel: fields.profileLabel.value.trim(),
    showChromeNotifications: fields.showChromeNotifications.checked,
    notifyOnStart: fields.notifyOnStart.checked,
    notifyOnComplete: fields.notifyOnComplete.checked,
    showInSessionList: fields.showInSessionList.checked,
  };
}

async function testPing() {
  hostStatusPill.textContent = "Checking…";
  hostStatusPill.className = "pill";
  const resp = await chrome.runtime.sendMessage({ type: "ping" });
  if (resp?.ok) {
    hostStatusPill.textContent = `Connected (${resp.opencodeVersion || "opencode"})`;
    hostStatusPill.className = "pill ok";
    showBanner(
      "ok",
      `Native host connected. Default model: ${resp.defaultModel || "server default"}`,
    );
  } else {
    hostStatusPill.textContent = "Disconnected";
    hostStatusPill.className = "pill err";
    showBanner(
      "err",
      resp?.error || "Cannot reach native host. Run install.sh in chrome-san.",
    );
  }
}

form.addEventListener("submit", async (e) => {
  e.preventDefault();
  const next = readForm();
  await chrome.storage.local.set({ settings: next });
  const syncRes = await chrome.runtime.sendMessage({ type: "saveConfig", settings: next });
  if (syncRes?.ok) {
    showBanner("ok", `Settings saved (and synced to ${syncRes.configPath || "host config"}).`);
  } else {
    showBanner("err", `Saved locally in Chrome, but failed syncing to host config: ${syncRes?.error || "unknown error"}`);
  }
});

document.getElementById("testPingBtn").addEventListener("click", () => {
  void testPing();
});

document.getElementById("resetBtn").addEventListener("click", async () => {
  populateForm(DEFAULT_SETTINGS);
  await chrome.storage.local.set({ settings: DEFAULT_SETTINGS });
  const syncRes = await chrome.runtime.sendMessage({
    type: "saveConfig",
    settings: DEFAULT_SETTINGS,
  });
  if (syncRes?.ok) {
    showBanner("ok", "Reset to defaults (synced to host config).");
  } else {
    showBanner("err", `Reset locally in Chrome, but failed syncing to host config: ${syncRes?.error || "unknown error"}`);
  }
});

async function init() {
  extIdCode.textContent = chrome.runtime.id;
  const { settings = {} } = await chrome.storage.local.get("settings");
  populateForm(settings);
  await testPing();
}

void init();
