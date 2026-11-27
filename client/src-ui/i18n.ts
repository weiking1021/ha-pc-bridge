export type Lang = "en" | "zh-TW";

const DICT = {
  en: {
    appTitle: "HA PC Bridge",
    tabModules: "Modules",
    tabPairing: "Pairing",
    tabSettings: "Settings",
    modulesTitle: "Modules",
    modulesDesc: "Enable or configure capabilities exposed to Home Assistant.",
    moduleDetails: "Details",
    moduleBack: "← Back to Modules",
    moduleStatus: "Module Enabled",
    moduleUnsupported: "Not supported on this device/OS",
    moduleEntities: "Exposed Home Assistant Entities",
    moduleNoExtraSettings: "No additional parameters required for this module yet.",
    idleSettingsTitle: "Idle Detection",
    idleThresholdLabel: "Idle Threshold (seconds)",
    idleThresholdHint: "Mark the PC as idle when no keyboard or mouse input occurs for this many seconds.",
    idleReportIntervalLabel: "Report Interval (seconds)",
    idleReportIntervalHint: "How often to report idle time to Home Assistant (default 5s).",
    mediaPlayerSettingsTitle: "Playback Engine",
    mediaPlayerModeLabel: "Player Mode",
    mediaModeBuiltIn: "Built-in Simple Player (Default)",
    mediaModeCustom: "Custom External Player",
    mediaCustomCmdLabel: "Custom Player Command",
    mediaCustomCmdPlaceholder: 'e.g. mpv --no-video "{url}" or "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe" "{url}"',
    mediaCustomCmdHint: "Use {url} where the media URL should be inserted (if omitted, the URL is appended at the end).",
    mediaAutoResumeLabel: "Auto-Resume on Abnormal Disconnect",
    mediaAutoResumeHint: "Automatically retry or resume streaming when playback is interrupted by a network drop (applies to both built-in and external players).",
    savedMsg: "Saved",
    pairedTitle: "Paired Home Assistant Servers",
    addPairing: "+ Add Pairing",
    noPairings: "No Home Assistant instances paired yet. Click '+ Add Pairing' to connect one.",
    pairingTitle: "New Pairing Session",
    pairingDesc:
      "Advertising this PC over mDNS. Enter this 4-digit PIN in Home Assistant.",
    cancelPairing: "Cancel",
    restartPairing: "Generate New PIN",
    pinExpiresIn: "Expires in",
    seconds: "s",
    attemptsLeft: "Failed attempts",
    lockedMsg: "Too many failed attempts. Generate a new PIN to try again.",
    mdnsPort: "mDNS pairing port",
    unpair: "Unpair",
    statusConnected: "Connected",
    statusConnecting: "Connecting...",
    statusDisconnected: "Disconnected",
    settingsTitle: "Settings",
    languageTitle: "Language",
    languageDesc: "Display language for the desktop interface.",
    closeToTrayTitle: "Hide to System Tray on Close",
    closeToTrayDesc: "Keep running in the system tray instead of exiting when closing the window.",
    launchAtLoginTitle: "Start with System",
    launchAtLoginDesc: "Automatically launch minimized in the system tray at login.",
    deviceNameTitle: "Device Name",
    deviceNameDesc: "Shown in Home Assistant and mDNS discovery.",
    save: "Save",
    deviceIdLabel: "Device ID",
  },
  "zh-TW": {
    appTitle: "HA PC Bridge",
    tabModules: "模組",
    tabPairing: "配對",
    tabSettings: "設定",
    modulesTitle: "功能模組",
    modulesDesc: "啟用或進入設定各項提供給 Home Assistant 的電腦功能。",
    moduleDetails: "詳細",
    moduleBack: "← 返回模組",
    moduleStatus: "啟用此模組",
    moduleUnsupported: "此裝置或作業系統不支援",
    moduleEntities: "宣告至 Home Assistant 的實體",
    moduleNoExtraSettings: "此模組目前沒有額外參數需要調整。",
    idleSettingsTitle: "閒置偵測設定",
    idleThresholdLabel: "閒置門檻（秒）",
    idleThresholdHint: "超過指定秒數沒有鍵盤或滑鼠操作時，回報為閒置狀態（建議 60～600 秒）。",
    idleReportIntervalLabel: "閒置時間回報間隔（秒）",
    idleReportIntervalHint: "每隔幾秒向 Home Assistant 更新一次閒置秒數（預設 5 秒）。",
    mediaPlayerSettingsTitle: "播放引擎設定",
    mediaPlayerModeLabel: "播放器模式",
    mediaModeBuiltIn: "內建簡易播放器（預設）",
    mediaModeCustom: "自訂外部播放器",
    mediaCustomCmdLabel: "自訂播放器指令",
    mediaCustomCmdPlaceholder: '例如：mpv --no-video "{url}" 或 "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe" "{url}"',
    mediaCustomCmdHint: "可使用 {url} 代表媒體網址（若未填寫 {url}，會自動附加在指令最後）。",
    mediaAutoResumeLabel: "異常斷線自動續播",
    mediaAutoResumeHint: "當網路中斷導致串流異常中止時自動重連續播（內建與第三方播放器皆適用）。",
    savedMsg: "已儲存",
    pairedTitle: "已配對的 Home Assistant",
    addPairing: "+ 新增配對",
    noPairings: "尚未配對任何 Home Assistant，點擊右上角「+ 新增配對」即可開始。",
    pairingTitle: "等待配對中",
    pairingDesc: "正在透過 mDNS 廣播此電腦，請在 Home Assistant 輸入下方 4 位數配對碼。",
    cancelPairing: "取消",
    restartPairing: "重新產生 PIN",
    pinExpiresIn: "有效時間剩餘",
    seconds: "秒",
    attemptsLeft: "失敗次數",
    lockedMsg: "錯誤次數過多已鎖定，請重新產生 PIN 碼。",
    mdnsPort: "mDNS 配對連接埠",
    unpair: "解除配對",
    statusConnected: "已連線",
    statusConnecting: "連線中...",
    statusDisconnected: "已斷線",
    settingsTitle: "系統設定",
    languageTitle: "顯示語系",
    languageDesc: "設定桌面端介面的顯示語言。",
    closeToTrayTitle: "關閉視窗時隱藏至系統匣",
    closeToTrayDesc: "點擊視窗關閉按鈕時縮進系統匣背景執行，而非結束程式。",
    launchAtLoginTitle: "開機時自動啟動",
    launchAtLoginDesc: "登入系統時自動在背景啟動並常駐於系統匣。",
    deviceNameTitle: "裝置名稱",
    deviceNameDesc: "顯示於 Home Assistant 與 mDNS 探索名稱。",
    save: "儲存",
    deviceIdLabel: "裝置識別碼",
  },
} as const;

export type I18nKey = keyof (typeof DICT)["en"];

export function t(lang: string, key: I18nKey): string {
  const table = lang === "zh-TW" ? DICT["zh-TW"] : DICT.en;
  return table[key];
}

const MODULE_DICT: Record<
  Lang,
  Record<string, { name: string; desc: string; tip: string }>
> = {
  en: {
    notify: {
      name: "Desktop Notifications",
      desc: "Display Home Assistant notifications as native desktop toasts.",
      tip: "Supports plain text via notify.send_message, or images via notify.<device> with data.image.",
    },
    media_player: {
      name: "Media Player",
      desc: "Control system media playback and master volume from HA.",
      tip: "Uses system media keys and master volume control without needing admin rights.",
    },
    idle: {
      name: "Activity & Idle",
      desc: "Report whether the PC is actively in use or idle.",
      tip: "Ideal for automations like keeping study lights on while you are at your PC.",
    },
    screen_lock: {
      name: "Screen Lock",
      desc: "Report screen lock status and expose a Lock Screen button.",
      tip: "Disabled by default. Enable if you want HA to monitor lock state or lock your screen.",
    },
    battery: {
      name: "Battery",
      desc: "Report laptop battery percentage and charging status.",
      tip: "Automatically detects battery on laptops; desktops without a battery report no values.",
    },
    power: {
      name: "Power Controls",
      desc: "Expose Sleep, Reboot, and Shutdown buttons to Home Assistant.",
      tip: "Disabled by default to prevent accidental shutdowns or reboots.",
    },
  },
  "zh-TW": {
    notify: {
      name: "桌面通知接收器",
      desc: "將 Home Assistant 推播訊息顯示為系統原生通知。",
      tip: "支援標準 notify.send_message 純文字，也支援 notify.<裝置名> 夾帶圖片。",
    },
    media_player: {
      name: "媒體播放器",
      desc: "從 Home Assistant 控制電腦媒體播放、切換曲目與音量。",
      tip: "在一般使用者權限下透過系統媒體鍵與主音量控制運作。",
    },
    idle: {
      name: "使用狀態偵測",
      desc: "回報電腦目前是否正在操作中或已閒置。",
      tip: "適合搭配 Home Assistant 自動化，例如人在電腦前不關燈、離開後自動關閉冷氣。",
    },
    screen_lock: {
      name: "螢幕鎖定",
      desc: "回報目前螢幕鎖定狀態，並提供鎖定螢幕按鈕。",
      tip: "預設關閉。開啟後 HA 可偵測鎖屏狀態並遠端鎖定螢幕。",
    },
    battery: {
      name: "電池電量",
      desc: "回報筆電剩餘電量百分比與充電狀態。",
      tip: "筆電會自動回報電量與充電狀態；無電池的桌機不會產生數據。",
    },
    power: {
      name: "電源控制",
      desc: "提供睡眠、重新啟動與關機按鈕給 Home Assistant。",
      tip: "具系統電源影響性，預設關閉，可依需求自行開啟。",
    },
  },
};

export function tModule(
  lang: string,
  id: string,
  fallbackName: string,
  fallbackDesc: string,
): { name: string; desc: string; tip: string } {
  const table = lang === "zh-TW" ? MODULE_DICT["zh-TW"] : MODULE_DICT.en;
  return (
    table[id] ?? {
      name: fallbackName,
      desc: fallbackDesc,
      tip: "",
    }
  );
}
