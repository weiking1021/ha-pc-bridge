export interface PairingStatus {
  active: boolean;
  pin: string | null;
  remaining_secs: number;
  failed_attempts: number;
  max_attempts: number;
  locked: boolean;
  port: number;
}

export interface HaConnectionStatus {
  ha_uuid: string;
  ha_name: string;
  ws_url: string;
  resolved_ws_url: string | null;
  state: "connected" | "connecting" | "disconnected" | string;
  last_error: string | null;
  paired_at: number;
}

export interface ModuleInfo {
  id: string;
  name: string;
  description: string;
  enabled: boolean;
  supported: boolean;
  entities: string[];
}

export interface MediaPlayerConfig {
  mode: "built_in" | "custom" | string;
  custom_command: string;
  auto_resume_on_disconnect: boolean;
  output_device: string | null;
}

export interface AppSnapshot {
  device_id: string;
  device_name: string;
  language: string;
  close_to_tray: boolean;
  launch_at_login: boolean;
  idle_threshold_secs: number;
  idle_report_interval_secs: number;
  pairing: PairingStatus;
  pairings: HaConnectionStatus[];
  modules: ModuleInfo[];
  media_player: MediaPlayerConfig;
}
