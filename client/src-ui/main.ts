import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { t, tModule } from "./i18n";
import type { AppSnapshot, PairingStatus } from "./types";

type TabId = "modules" | "pairing" | "settings";

let snapshot: AppSnapshot | null = null;
let activeTab: TabId = "modules";
let selectedModuleId: string | null = null;
let countdownTimer: number | null = null;
let audioOutputDevices: string[] = [];

const tabModulesEl = document.getElementById("tab-modules")!;
const tabPairingEl = document.getElementById("tab-pairing")!;
const tabSettingsEl = document.getElementById("tab-settings")!;
const panelModulesEl = document.getElementById("panel-modules")!;
const panelPairingEl = document.getElementById("panel-pairing")!;
const panelSettingsEl = document.getElementById("panel-settings")!;
const headerConnPillEl = document.getElementById("header-conn-pill")!;
const headerConnTextEl = document.getElementById("header-conn-text")!;

const NAV_ICONS: Record<TabId, string> = {
  modules: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/></svg>`,
  pairing: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>`,
  settings: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>`,
};

const MODULE_META: Record<string, { tone: string; svg: string }> = {
  notify: {
    tone: "tone-blue",
    svg: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/></svg>`,
  },
  media_player: {
    tone: "tone-cyan",
    svg: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>`,
  },
  idle: {
    tone: "tone-emerald",
    svg: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 12h-4l-3 9L9 3l-3 9H2"/></svg>`,
  },
  screen_lock: {
    tone: "tone-indigo",
    svg: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="11" width="18" height="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>`,
  },
  battery: {
    tone: "tone-amber",
    svg: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="7" width="16" height="10" rx="2"/><line x1="22" y1="11" x2="22" y2="13"/><path d="M10 10l-2 2h4l-2 2"/></svg>`,
  },
  power: {
    tone: "tone-rose",
    svg: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18.36 6.64a9 9 0 1 1-12.73 0"/><line x1="12" y1="2" x2="12" y2="12"/></svg>`,
  },
};

function moduleVisual(id: string): { tone: string; svg: string } {
  return MODULE_META[id] ?? { tone: "tone-blue", svg: NAV_ICONS.modules };
}

function lang(): string {
  if (snapshot?.language) return snapshot.language;
  return navigator.language.toLowerCase().startsWith("zh") ? "zh-TW" : "en";
}

function setTab(tab: TabId) {
  activeTab = tab;
  if (tab !== "modules") {
    selectedModuleId = null;
  }
  document.querySelectorAll<HTMLButtonElement>(".nav-pill").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.tab === tab);
  });
  panelModulesEl.classList.toggle("active", tab === "modules");
  panelPairingEl.classList.toggle("active", tab === "pairing");
  panelSettingsEl.classList.toggle("active", tab === "settings");
  renderAll();
}

function escapeHtml(str: string): string {
  return str
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function renderCustomSelect(
  id: string,
  options: { value: string; label: string }[],
  selectedValue: string,
  fullWidth = false,
): string {
  const current = options.find((o) => o.value === selectedValue) ?? options[0];
  const itemsHtml = options
    .map(
      (o) => `
      <button type="button" class="cselect-opt ${o.value === current.value ? "selected" : ""}" data-value="${escapeHtml(o.value)}">
        <span>${escapeHtml(o.label)}</span>
        ${o.value === current.value ? `<span>✓</span>` : ""}
      </button>`,
    )
    .join("");
  return `
    <div class="cselect ${fullWidth ? "full" : ""}" id="${escapeHtml(id)}" data-value="${escapeHtml(current.value)}">
      <button type="button" class="cselect-btn">
        <span>${escapeHtml(current.label)}</span>
        <svg class="cselect-chevron" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>
      </button>
      <div class="cselect-menu">${itemsHtml}</div>
    </div>
  `;
}

function bindCustomSelect(
  id: string,
  onChange: (value: string) => void | Promise<void>,
) {
  const root = document.getElementById(id);
  if (!root) return;
  const btn = root.querySelector<HTMLButtonElement>(".cselect-btn");
  btn?.addEventListener("click", (e) => {
    e.stopPropagation();
    const wasOpen = root.classList.contains("open");
    document.querySelectorAll(".cselect.open").forEach((el) => el.classList.remove("open"));
    if (!wasOpen) root.classList.add("open");
  });
  root.querySelectorAll<HTMLButtonElement>(".cselect-opt").forEach((opt) => {
    opt.addEventListener("click", async (e) => {
      e.stopPropagation();
      const val = opt.dataset.value ?? "";
      root.dataset.value = val;
      const labelSpan = btn?.querySelector("span");
      const optSpan = opt.querySelector("span");
      if (labelSpan && optSpan) labelSpan.textContent = optSpan.textContent;
      root.querySelectorAll(".cselect-opt").forEach((o) => {
        o.classList.toggle("selected", o === opt);
      });
      root.classList.remove("open");
      await onChange(val);
    });
  });
}

function renderNav() {
  const l = lang();
  tabModulesEl.innerHTML = `${NAV_ICONS.modules}<span>${t(l, "tabModules")}</span>`;
  const pairCount = snapshot?.pairings.length ?? 0;
  tabPairingEl.innerHTML = `${NAV_ICONS.pairing}<span>${t(l, "tabPairing")}${pairCount > 0 ? ` (${pairCount})` : ""}</span>`;
  tabSettingsEl.innerHTML = `${NAV_ICONS.settings}<span>${t(l, "tabSettings")}</span>`;

  const pairings = snapshot?.pairings ?? [];
  const connected = pairings.filter((p) => p.state === "connected").length;
  const connecting = pairings.some((p) => p.state === "connecting");

  headerConnPillEl.classList.remove("online", "connecting");
  if (connected > 0) {
    headerConnPillEl.classList.add("online");
    headerConnTextEl.textContent = `${t(l, "statusConnected")} (${connected})`;
  } else if (connecting) {
    headerConnPillEl.classList.add("connecting");
    headerConnTextEl.textContent = t(l, "statusConnecting");
  } else {
    headerConnTextEl.textContent = t(l, "statusDisconnected");
  }
}

function renderModules() {
  if (!snapshot) return;
  const l = lang();

  if (selectedModuleId) {
    const mod = snapshot.modules.find((m) => m.id === selectedModuleId);
    if (!mod) {
      selectedModuleId = null;
    } else {
      const loc = tModule(l, mod.id, mod.name, mod.description);
      const vis = moduleVisual(mod.id);
      const chips = mod.entities
        .map((e) => `<span class="chip">${escapeHtml(e)}</span>`)
        .join("");

      const extraSettingsHtml =
        mod.id === "media_player"
          ? `
        <div class="card">
          <h2>${t(l, "mediaPlayerSettingsTitle")}</h2>
          <div style="display:flex; flex-direction:column; gap:12px; margin-top:10px;">
            <div>
              <label class="muted" style="display:block; margin-bottom:6px; font-size:0.84rem;">${t(l, "mediaPlayerModeLabel")}</label>
              ${renderCustomSelect(
                "mp-mode-select",
                [
                  { value: "built_in", label: t(l, "mediaModeBuiltIn") },
                  { value: "custom", label: t(l, "mediaModeCustom") },
                ],
                snapshot.media_player.mode === "custom" ? "custom" : "built_in",
                true,
              )}
            </div>
            <div id="mp-output-wrap" style="${snapshot.media_player.mode === "custom" ? "display:none;" : ""}">
              <label class="muted" style="display:block; margin-bottom:6px; font-size:0.84rem;">${t(l, "mediaOutputDeviceLabel")}</label>
              <div id="mp-output-select-host">
                ${renderCustomSelect(
                  "mp-output-select",
                  [
                    { value: "", label: t(l, "mediaOutputDeviceDefault") },
                    ...Array.from(
                      new Set([
                        ...audioOutputDevices,
                        ...(snapshot.media_player.output_device ? [snapshot.media_player.output_device] : []),
                      ]),
                    ).map((d) => ({ value: d, label: d })),
                  ],
                  snapshot.media_player.output_device ?? "",
                  true,
                )}
              </div>
              <p class="muted" style="margin:6px 0 0 0; font-size:0.8rem;">${escapeHtml(t(l, "mediaOutputDeviceHint"))}</p>
            </div>
            <div id="mp-custom-wrap" style="${snapshot.media_player.mode === "custom" ? "" : "display:none;"}">
              <label class="muted" style="display:block; margin-bottom:6px; font-size:0.84rem;">${t(l, "mediaCustomCmdLabel")}</label>
              <input type="text" id="mp-custom-cmd" value="${escapeHtml(snapshot.media_player.custom_command)}" placeholder="${escapeHtml(t(l, "mediaCustomCmdPlaceholder"))}" style="width:100%;" />
              <p class="muted" style="margin:6px 0 0 0; font-size:0.8rem;">${escapeHtml(t(l, "mediaCustomCmdHint"))}</p>
            </div>
            <div class="row" style="padding-top:4px;">
              <div>
                <div style="font-size:0.88rem; font-weight:500;">${escapeHtml(t(l, "mediaAutoResumeLabel"))}</div>
                <p class="muted" style="margin:3px 0 0 0; font-size:0.8rem;">${escapeHtml(t(l, "mediaAutoResumeHint"))}</p>
              </div>
              <label class="switch">
                <input type="checkbox" id="mp-auto-resume" ${snapshot.media_player.auto_resume_on_disconnect ? "checked" : ""} />
                <span class="slider"></span>
              </label>
            </div>
            <div style="display:flex; align-items:center; gap:10px;">
              <button class="btn btn-primary" id="btn-save-mp">${t(l, "save")}</button>
              <span id="mp-saved-msg" class="muted" style="font-size:0.85rem; display:none; color:#6ee7b7;">${t(l, "savedMsg")}</span>
            </div>
          </div>
        </div>
      `
          : mod.id === "idle"
            ? `
        <div class="card">
          <h2>${t(l, "idleSettingsTitle")}</h2>
          <div style="display:flex; flex-direction:column; gap:12px; margin-top:10px;">
            <div>
              <label class="muted" style="display:block; margin-bottom:6px; font-size:0.84rem;">${t(l, "idleThresholdLabel")}</label>
              <input type="number" id="idle-threshold-input" min="5" max="86400" value="${snapshot.idle_threshold_secs}" style="width:100%;" />
              <p class="muted" style="margin:6px 0 0 0; font-size:0.8rem;">${escapeHtml(t(l, "idleThresholdHint"))}</p>
            </div>
            <div>
              <label class="muted" style="display:block; margin-bottom:6px; font-size:0.84rem;">${t(l, "idleReportIntervalLabel")}</label>
              <input type="number" id="idle-interval-input" min="1" max="3600" value="${snapshot.idle_report_interval_secs}" style="width:100%;" />
              <p class="muted" style="margin:6px 0 0 0; font-size:0.8rem;">${escapeHtml(t(l, "idleReportIntervalHint"))}</p>
            </div>
            <div style="display:flex; align-items:center; gap:10px;">
              <button class="btn btn-primary" id="btn-save-idle">${t(l, "save")}</button>
              <span id="idle-saved-msg" class="muted" style="font-size:0.85rem; display:none; color:#6ee7b7;">${t(l, "savedMsg")}</span>
            </div>
          </div>
        </div>
      `
            : "";

      const unsupportedBanner = !mod.supported
        ? `<p style="color:#fda4af; margin:12px 0 0 0; font-size:0.84rem;">${escapeHtml(t(l, "moduleUnsupported"))}</p>`
        : "";

      panelModulesEl.innerHTML = `
        <div class="page-header">
          <button class="btn btn-secondary" id="btn-mod-back">${t(l, "moduleBack")}</button>
        </div>
        <div class="card">
          <div class="row">
            <div class="row-leading">
              <div class="mod-icon ${vis.tone}">${vis.svg}</div>
              <div>
                <h2>${escapeHtml(loc.name)}</h2>
                <p class="muted" style="margin:0;">${escapeHtml(loc.desc)}</p>
              </div>
            </div>
            <label class="switch" title="${escapeHtml(t(l, "moduleStatus"))}">
              <input type="checkbox" id="detail-mod-toggle" ${mod.enabled ? "checked" : ""} ${mod.supported ? "" : "disabled"} />
              <span class="slider"></span>
            </label>
          </div>
          ${unsupportedBanner}
          ${loc.tip ? `<p class="muted" style="margin:14px 0 0 0; padding-top:12px; border-top:1px solid var(--border);">${escapeHtml(loc.tip)}</p>` : ""}
        </div>
        ${extraSettingsHtml}
        <div class="card">
          <h2>${t(l, "moduleEntities")}</h2>
          <div class="entity-chips">${chips}</div>
          ${mod.id === "media_player" || mod.id === "idle" ? "" : `<p class="muted" style="margin:14px 0 0 0;">${t(l, "moduleNoExtraSettings")}</p>`}
        </div>
      `;

      document.getElementById("btn-mod-back")?.addEventListener("click", () => {
        selectedModuleId = null;
        renderModules();
      });

      bindCustomSelect("mp-mode-select", (val) => {
        const wrap = document.getElementById("mp-custom-wrap");
        if (wrap) {
          wrap.style.display = val === "custom" ? "" : "none";
        }
        const outWrap = document.getElementById("mp-output-wrap");
        if (outWrap) {
          outWrap.style.display = val === "custom" ? "none" : "";
        }
      });

      bindCustomSelect("mp-output-select", () => {});

      if (mod.id === "media_player") {
        void invoke<string[]>("list_audio_output_devices").then((devices) => {
          const same =
            devices.length === audioOutputDevices.length &&
            devices.every((v, i) => v === audioOutputDevices[i]);
          if (same) return;
          audioOutputDevices = devices;
          const host = document.getElementById("mp-output-select-host");
          if (!host || !snapshot) return;
          const curVal =
            document.getElementById("mp-output-select")?.dataset.value ??
            snapshot.media_player.output_device ??
            "";
          host.innerHTML = renderCustomSelect(
            "mp-output-select",
            [
              { value: "", label: t(l, "mediaOutputDeviceDefault") },
              ...Array.from(
                new Set([
                  ...audioOutputDevices,
                  ...(curVal ? [curVal] : []),
                ]),
              ).map((d) => ({ value: d, label: d })),
            ],
            curVal,
            true,
          );
          bindCustomSelect("mp-output-select", () => {});
        });
      }

      document.getElementById("btn-save-mp")?.addEventListener("click", async () => {
        const modeEl = document.getElementById("mp-mode-select");
        const cmdEl = document.getElementById("mp-custom-cmd") as HTMLInputElement | null;
        const resumeEl = document.getElementById("mp-auto-resume") as HTMLInputElement | null;
        const outputEl = document.getElementById("mp-output-select");
        if (!modeEl) return;
        snapshot = await invoke<AppSnapshot>("set_media_player_config", {
          mode: modeEl.dataset.value ?? "built_in",
          customCommand: cmdEl?.value ?? "",
          autoResumeOnDisconnect: resumeEl?.checked ?? true,
          outputDevice: outputEl?.dataset.value ? outputEl.dataset.value : null,
        });
        renderModules();
        const savedEl = document.getElementById("mp-saved-msg");
        if (savedEl) {
          savedEl.style.display = "inline";
          window.setTimeout(() => {
            savedEl.style.display = "none";
          }, 2000);
        }
      });

      document.getElementById("btn-save-idle")?.addEventListener("click", async () => {
        const thresholdEl = document.getElementById("idle-threshold-input") as HTMLInputElement | null;
        const intervalEl = document.getElementById("idle-interval-input") as HTMLInputElement | null;
        if (!thresholdEl || !intervalEl) return;
        const thresholdSecs = Math.max(5, Math.min(86400, Number(thresholdEl.value) || 300));
        const reportIntervalSecs = Math.max(1, Math.min(3600, Number(intervalEl.value) || 5));
        snapshot = await invoke<AppSnapshot>("set_idle_config", {
          thresholdSecs,
          reportIntervalSecs,
        });
        renderModules();
        const savedEl = document.getElementById("idle-saved-msg");
        if (savedEl) {
          savedEl.style.display = "inline";
          window.setTimeout(() => {
            savedEl.style.display = "none";
          }, 2000);
        }
      });

      document
        .getElementById("detail-mod-toggle")
        ?.addEventListener("change", async (e) => {
          const checked = (e.target as HTMLInputElement).checked;
          snapshot = await invoke<AppSnapshot>("set_module_enabled", {
            id: mod.id,
            enabled: checked,
          });
          renderAll();
        });
      return;
    }
  }

  const gridCards = snapshot.modules
    .map((m) => {
      const loc = tModule(l, m.id, m.name, m.description);
      const vis = moduleVisual(m.id);
      const chips = m.entities
        .map((e) => `<span class="chip">${escapeHtml(e)}</span>`)
        .join("");

      const cardClasses = [
        "mod-card",
        m.enabled && m.supported ? "is-enabled" : "",
        m.supported ? "" : "is-unsupported",
      ]
        .filter(Boolean)
        .join(" ");

      const unsupportedTag = !m.supported
        ? `<span class="status-tag unsupported">${escapeHtml(t(l, "moduleUnsupported"))}</span>`
        : "";

      return `
        <div class="${cardClasses}">
          <div class="mod-card-body">
            <div class="mod-card-top">
              <div class="mod-icon ${vis.tone}">${vis.svg}</div>
              <label class="switch">
                <input type="checkbox" class="mod-toggle" data-id="${escapeHtml(m.id)}" ${m.enabled ? "checked" : ""} ${m.supported ? "" : "disabled"} />
                <span class="slider"></span>
              </label>
            </div>
            <h3 class="mod-card-title">${escapeHtml(loc.name)}</h3>
            <p class="mod-card-desc">${escapeHtml(loc.desc)}</p>
            <div class="entity-chips">${chips}</div>
          </div>
          <div class="mod-card-actions">
            ${unsupportedTag}
            <button class="btn-mod-detail" data-id="${escapeHtml(m.id)}">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <line x1="21" y1="4" x2="14" y2="4"></line>
                <line x1="10" y1="4" x2="3" y2="4"></line>
                <line x1="21" y1="12" x2="12" y2="12"></line>
                <line x1="8" y1="12" x2="3" y2="12"></line>
                <line x1="21" y1="20" x2="16" y2="20"></line>
                <line x1="12" y1="20" x2="3" y2="20"></line>
                <line x1="14" y1="2" x2="14" y2="6"></line>
                <line x1="8" y1="10" x2="8" y2="14"></line>
                <line x1="16" y1="18" x2="16" y2="22"></line>
              </svg>
              <span>${escapeHtml(t(l, "moduleDetails"))}</span>
            </button>
          </div>
        </div>
      `;
    })
    .join("");

  panelModulesEl.innerHTML = `
    <div class="page-header">
      <div>
        <h1>${t(l, "modulesTitle")}</h1>
        <p class="muted" style="margin:3px 0 0 0;">${t(l, "modulesDesc")}</p>
      </div>
    </div>
    <div class="module-grid">${gridCards}</div>
  `;

  panelModulesEl.querySelectorAll<HTMLButtonElement>(".btn-mod-detail").forEach((btn) => {
    btn.addEventListener("click", () => {
      selectedModuleId = btn.dataset.id ?? null;
      renderModules();
    });
  });

  panelModulesEl.querySelectorAll<HTMLInputElement>(".mod-toggle").forEach((el) => {
    el.addEventListener("change", async () => {
      const id = el.dataset.id;
      if (!id) return;
      snapshot = await invoke<AppSnapshot>("set_module_enabled", {
        id,
        enabled: el.checked,
      });
      renderAll();
    });
  });
}

function renderPairing() {
  if (!snapshot) return;
  const l = lang();
  const p = snapshot.pairing;

  let activePairHtml = "";
  if (p.locked) {
    activePairHtml = `
      <div class="card">
        <h2>${t(l, "pairingTitle")}</h2>
        <div class="pin-box">
          <p style="color: #fda4af; margin: 0 0 14px 0;">${t(l, "lockedMsg")}</p>
          <button class="btn btn-primary" id="btn-start-pair">${t(l, "restartPairing")}</button>
        </div>
      </div>
    `;
  } else if (p.active && p.pin) {
    const digitsHtml = p.pin
      .split("")
      .map((d) => `<div class="pin-digit">${escapeHtml(d)}</div>`)
      .join("");
    activePairHtml = `
      <div class="card">
        <div class="row">
          <div>
            <h2>${t(l, "pairingTitle")}</h2>
            <p class="muted" style="margin:0;">${t(l, "pairingDesc")}</p>
          </div>
          <button class="btn btn-secondary" id="btn-cancel-pair">${t(l, "cancelPairing")}</button>
        </div>
        <div class="pin-box">
          <div class="pin-digit-row">${digitsHtml}</div>
          <p class="muted" style="margin: 14px 0 0 0;">
            ${t(l, "pinExpiresIn")} <strong id="pin-countdown">${p.remaining_secs}</strong>${t(l, "seconds")}
            &middot; ${t(l, "attemptsLeft")}: ${p.failed_attempts}/${p.max_attempts}
            &middot; ${t(l, "mdnsPort")}: <code>${p.port}</code>
          </p>
        </div>
      </div>
    `;
  }

  const listHtml =
    snapshot.pairings.length === 0
      ? `<div class="card"><p class="muted" style="margin:0;">${t(l, "noPairings")}</p></div>`
      : snapshot.pairings
          .map((ha) => {
            const badgeClass =
              ha.state === "connected"
                ? "connected"
                : ha.state === "connecting"
                  ? "connecting"
                  : "disconnected";
            const statusText =
              ha.state === "connected"
                ? t(l, "statusConnected")
                : ha.state === "connecting"
                  ? t(l, "statusConnecting")
                  : t(l, "statusDisconnected");

            const urlShown = ha.resolved_ws_url || ha.ws_url;
            const errHtml = ha.last_error
              ? `<p class="muted" style="color: #fda4af; margin: 6px 0 0 0; font-size: 0.8rem;">${escapeHtml(ha.last_error)}</p>`
              : "";

            return `
              <div class="card">
                <div class="row">
                  <div class="row-leading">
                    <div class="mod-icon tone-cyan">${NAV_ICONS.pairing}</div>
                    <div>
                      <div style="display:flex; align-items:center; gap:10px;">
                        <strong>${escapeHtml(ha.ha_name)}</strong>
                        <span class="badge ${badgeClass}">${statusText}</span>
                      </div>
                      <div class="muted" style="font-size:0.82rem; margin-top:4px;">
                        <code>${escapeHtml(urlShown)}</code>
                      </div>
                      ${errHtml}
                    </div>
                  </div>
                  <button class="btn btn-danger btn-unpair" data-uuid="${escapeHtml(ha.ha_uuid)}">${t(l, "unpair")}</button>
                </div>
              </div>
            `;
          })
          .join("");

  panelPairingEl.innerHTML = `
    <div class="page-header">
      <h1>${t(l, "pairedTitle")}</h1>
      ${p.active || p.locked ? "" : `<button class="btn btn-primary" id="btn-add-pair">${t(l, "addPairing")}</button>`}
    </div>
    ${activePairHtml}
    ${listHtml}
  `;

  document.getElementById("btn-add-pair")?.addEventListener("click", async () => {
    const status = await invoke<PairingStatus>("start_pairing");
    if (snapshot) {
      snapshot.pairing = status;
      renderAll();
    }
  });

  document.getElementById("btn-start-pair")?.addEventListener("click", async () => {
    const status = await invoke<PairingStatus>("start_pairing");
    if (snapshot) {
      snapshot.pairing = status;
      renderAll();
    }
  });

  document.getElementById("btn-cancel-pair")?.addEventListener("click", async () => {
    const status = await invoke<PairingStatus>("cancel_pairing");
    if (snapshot) {
      snapshot.pairing = status;
      renderAll();
    }
  });

  panelPairingEl.querySelectorAll<HTMLButtonElement>(".btn-unpair").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const uuid = btn.dataset.uuid;
      if (!uuid) return;
      snapshot = await invoke<AppSnapshot>("remove_pairing", { haUuid: uuid });
      renderAll();
    });
  });
}

function renderSettings() {
  if (!snapshot) return;
  const l = lang();

  panelSettingsEl.innerHTML = `
    <div class="page-header">
      <h1>${t(l, "settingsTitle")}</h1>
    </div>
    <div class="card">
      <div class="row">
        <div>
          <h2>${t(l, "languageTitle")}</h2>
          <p class="muted" style="margin:0;">${t(l, "languageDesc")}</p>
        </div>
        ${renderCustomSelect(
          "lang-select",
          [
            { value: "en", label: "English" },
            { value: "zh-TW", label: "繁體中文" },
          ],
          l,
        )}
      </div>
    </div>
    <div class="card">
      <div class="row">
        <div>
          <h2>${t(l, "closeToTrayTitle")}</h2>
          <p class="muted" style="margin:0;">${t(l, "closeToTrayDesc")}</p>
        </div>
        <label class="switch">
          <input type="checkbox" id="toggle-close-to-tray" ${snapshot.close_to_tray ? "checked" : ""} />
          <span class="slider"></span>
        </label>
      </div>
      <div class="row" style="margin-top:16px; padding-top:16px; border-top:1px solid var(--border);">
        <div>
          <h2>${t(l, "launchAtLoginTitle")}</h2>
          <p class="muted" style="margin:0;">${t(l, "launchAtLoginDesc")}</p>
        </div>
        <label class="switch">
          <input type="checkbox" id="toggle-launch-at-login" ${snapshot.launch_at_login ? "checked" : ""} />
          <span class="slider"></span>
        </label>
      </div>
    </div>
    <div class="card">
      <h2>${t(l, "deviceNameTitle")}</h2>
      <p class="muted">${t(l, "deviceNameDesc")}</p>
      <div class="form-row">
        <input type="text" id="device-name-input" value="${escapeHtml(snapshot.device_name)}" />
        <button class="btn btn-primary" id="btn-save-name">${t(l, "save")}</button>
      </div>
      <p class="muted" style="margin-top:10px; font-size:0.8rem;">
        ${t(l, "deviceIdLabel")}: <code>${escapeHtml(snapshot.device_id)}</code>
      </p>
    </div>
  `;

  bindCustomSelect("lang-select", async (val) => {
    snapshot = await invoke<AppSnapshot>("set_language", { language: val });
    renderAll();
  });

  document
    .getElementById("toggle-close-to-tray")
    ?.addEventListener("change", async (e) => {
      const checked = (e.target as HTMLInputElement).checked;
      snapshot = await invoke<AppSnapshot>("set_close_to_tray", { enabled: checked });
      renderAll();
    });

  document
    .getElementById("toggle-launch-at-login")
    ?.addEventListener("change", async (e) => {
      const checked = (e.target as HTMLInputElement).checked;
      snapshot = await invoke<AppSnapshot>("set_launch_at_login", { enabled: checked });
      renderAll();
    });

  document.getElementById("btn-save-name")?.addEventListener("click", async () => {
    const input = document.getElementById("device-name-input") as HTMLInputElement;
    const val = input.value.trim();
    if (!val) return;
    snapshot = await invoke<AppSnapshot>("set_device_name", { name: val });
    renderAll();
  });
}

function syncCountdown() {
  if (countdownTimer !== null) {
    window.clearInterval(countdownTimer);
    countdownTimer = null;
  }
  if (!snapshot?.pairing.active) return;

  countdownTimer = window.setInterval(async () => {
    const el = document.getElementById("pin-countdown");
    if (!snapshot?.pairing.active) {
      syncCountdown();
      return;
    }
    if (snapshot.pairing.remaining_secs > 0) {
      snapshot.pairing.remaining_secs -= 1;
      if (el) el.textContent = String(snapshot.pairing.remaining_secs);
    } else {
      snapshot = await invoke<AppSnapshot>("get_snapshot");
      renderAll();
    }
  }, 1000);
}

function renderAll() {
  renderNav();
  if (activeTab === "modules") renderModules();
  if (activeTab === "pairing") renderPairing();
  if (activeTab === "settings") renderSettings();
  syncCountdown();
}

async function init() {
  document.addEventListener("click", () => {
    document.querySelectorAll(".cselect.open").forEach((el) => el.classList.remove("open"));
  });

  document.querySelectorAll<HTMLButtonElement>(".nav-pill").forEach((btn) => {
    btn.addEventListener("click", () => {
      setTab(btn.dataset.tab as TabId);
    });
  });

  snapshot = await invoke<AppSnapshot>("get_snapshot");
  renderAll();

  await listen("state-changed", async () => {
    snapshot = await invoke<AppSnapshot>("get_snapshot");
    renderAll();
  });
}

init();
