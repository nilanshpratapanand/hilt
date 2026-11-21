import { invoke } from '@tauri-apps/api/core';

export type Kind = 'ref_plugin' | 'ref_script' | 'ref_data' | 'pak' | 'natives' | 'root_dll' | 'loose';
export type Group = 'reframework' | 'pak' | 'natives' | 'other';

export interface GameSummary {
  id: string;
  name: string;
  dir: string;
  mods: number;
  enabled: number;
}

export interface Overview {
  games: GameSummary[];
  selected: string | null;
}

export interface Frameworks {
  reframework: boolean;
  reframework_revision: string | null;
  reshade: boolean;
  fluffy_version: string | null;
  vortex_files: number;
  storage_dir: boolean;
  loose_file_loader: boolean | null;
  load_pak_directory: boolean | null;
  re_engine: boolean;
  /** Release tag when Hilt installed REFramework ('local' for a picked zip). */
  hilt_reframework: string | null;
}

export interface ModView {
  id: string;
  name: string;
  version: string | null;
  author: string | null;
  description: string | null;
  category: string | null;
  nexus_id: number | null;
  source: string;
  kinds: Kind[];
  kind_label: string;
  group: Group;
  enabled: boolean;
  files: string[];
  warnings: string[];
  conflicts: string[];
  options: string[];
  option: string | null;
  needs_option: boolean;
  screenshot: string | null;
}

export interface GameView {
  id: string;
  name: string;
  dir: string;
  exe: string;
  running: boolean;
  frameworks: Frameworks;
  mods: ModView[];
}

export type Engine = 're-engine' | 'unreal' | 'unity-mono' | 'unity-il2cpp' | 'rpg-maker' | 'unknown';
export type DetectSource = 'steam' | 'epic' | 'gog' | 'ubisoft' | 'game-bar' | 'scan' | 'manual';

export interface Detected {
  name: string;
  /** Empty when no exe was found in the folder. */
  exe: string;
  dir: string;
  engine: Engine;
  sources: DetectSource[];
  steamAppId: number | null;
  antiCheat: string[];
  added: boolean;
}

export interface ReshadePreset {
  name: string;
  rel: string;
  effects: string[];
  missing: string[];
  active: boolean;
}

export interface ReshadeView {
  installed: boolean;
  dll: string | null;
  shader_count: number;
  presets: ReshadePreset[];
  by_hilt: boolean;
  nexus_url: string | null;
  running: boolean;
}

export interface ReshadeImport {
  view: ReshadeView;
  imported: { presets: string[]; shaders_added: number; shaders_kept: number };
}

export interface Art {
  wallpaper: string | null;
  logo: string | null;
  cover: string | null;
  header: string | null;
}

export interface ImportOutcome {
  source: string;
  ok: boolean;
  mod_id: string | null;
  name: string | null;
  needs_option: boolean;
  error: string | null;
}

export interface InstallCheck {
  files: number;
  conflicts: string[];
  vortex: number;
}

export interface FoundArchive {
  path: string;
  name: string;
}

export type Readout =
  | { type: 'gauge'; key: string }
  | { type: 'counter'; key: string; text: string }
  | { type: 'number'; key: string; text: string };

export interface CheatRow {
  id: string;
  label: string;
  key: string;
  help: string;
  category: string;
  verified: boolean;
  notes: string;
  readout: Readout | null;
  control: 'toggle' | 'number' | 'slider' | 'button';
  args: { min: number; max: number; step: number; default: number; unit: string } | null;
  /** Toggle 0/1, number/slider value, button press count. */
  value: number;
  on: boolean;
}

export interface CheatState {
  supported: boolean;
  framework: string;
  framework_ok: boolean;
  script_path: string;
  reload_hint: string;
  menu_hint: string;
  installed: boolean;
  outdated: boolean;
  live: boolean;
  in_game: boolean;
  hotkeys: boolean;
  cheats: CheatRow[];
  values: Record<string, unknown> | null;
  counters: Record<string, number> | null;
  problems: string[];
}


export interface TrainerOption { key: string; name: string; help: string | null; category: string }
export interface TrainerRelease { name: string; url: string; date: string; size: string }
export interface TrainerInstalled { release: string; file: string; sha256: string; bytes: number; at: number }
export interface TrainerView {
  blocked: string | null;
  found: boolean;
  title: string | null;
  page: string | null;
  options: TrainerOption[];
  latest: TrainerRelease | null;
  installed: TrainerInstalled | null;
  update: boolean;
  offline: boolean;
  error: string | null;
  picked: boolean;
  running: boolean;
  states: boolean[];
}
export interface TrainerEntry { title: string; page: string }

export const api = {
  overview: () => invoke<Overview>('overview'),
  selectGame: (id: string | null) => invoke<void>('select_game', { id }),
  detectGames: (rescan = false) => invoke<Detected[]>('detect_games', { rescan }),
  cancelDetect: () => invoke<void>('cancel_detect'),
  addGame: (exe: string, name?: string) => invoke<string>('add_game', { exe, name: name ?? null }),
  removeGame: (id: string) => invoke<void>('remove_game', { id }),
  gameView: (id: string) => invoke<GameView>('game_view', { id }),
  gameArt: (id: string) => invoke<Art>('game_art', { id }),
  importMods: (id: string, paths: string[]) => invoke<ImportOutcome[]>('import_mods', { id, paths }),
  setModOption: (id: string, modId: string, option: string) =>
    invoke<GameView>('set_mod_option', { id, modId, option }),
  checkInstall: (id: string, modId: string) => invoke<InstallCheck>('check_install', { id, modId }),
  setModEnabled: (id: string, modId: string, enabled: boolean) =>
    invoke<GameView>('set_mod_enabled', { id, modId, enabled }),
  deleteMod: (id: string, modId: string) => invoke<GameView>('delete_mod', { id, modId }),
  trainerState: (id: string, refresh = false) => invoke<TrainerView>('trainer_state', { id, refresh }),
  trainerDownload: (id: string) => invoke<TrainerView>('trainer_download', { id }),
  trainerLaunch: (id: string) => invoke<void>('trainer_launch', { id }),
  trainerFolder: (id: string) => invoke<void>('trainer_folder', { id }),
  trainerSearch: (query: string) => invoke<TrainerEntry[]>('trainer_search', { query }),
  trainerPick: (id: string, page: string | null) => invoke<TrainerView>('trainer_pick', { id, page }),
  trainerStop: (id: string) => invoke<void>('trainer_stop', { id }),
  trainerToggle: (index: number, on: boolean) => invoke<boolean>('trainer_toggle', { index, on }),
  trainerPress: (key: string) => invoke<void>('trainer_press', { key }),
  openTrainerPage: (url: string) => invoke<void>('open_trainer_page', { url }),
  reshadeState: (id: string) => invoke<ReshadeView>('reshade_state', { id }),
  reshadeImport: (id: string, path: string) => invoke<ReshadeImport>('reshade_import', { id, path }),
  reshadeUse: (id: string, rel: string) => invoke<ReshadeView>('reshade_use', { id, rel }),
  reshadeInstall: (id: string, setup: string) => invoke<ReshadeView>('reshade_install', { id, setup }),
  reshadeRemove: (id: string) => invoke<ReshadeView>('reshade_remove', { id }),
  openNexus: (url: string) => invoke<void>('open_nexus', { url }),
  frameworkInstall: (id: string, zip?: string) => invoke<GameView>('framework_install', { id, zip: zip ?? null }),
  frameworkRemove: (id: string) => invoke<GameView>('framework_remove', { id }),
  setRefOption: (id: string, key: string, value: boolean) =>
    invoke<GameView>('set_ref_option', { id, key, value }),
  launchGame: (id: string) => invoke<void>('launch_game', { id }),
  openGameFolder: (id: string) => invoke<void>('open_game_folder', { id }),
  openModFolder: (id: string, modId: string) => invoke<void>('open_mod_folder', { id, modId }),
  fluffyArchives: (id: string) => invoke<FoundArchive[]>('fluffy_archives', { id }),
  cheatState: (id: string) => invoke<CheatState>('cheat_state', { id }),
  installCheats: (id: string) => invoke<CheatState>('install_cheats', { id }),
  removeCheats: (id: string) => invoke<CheatState>('remove_cheats', { id }),
  setCheat: (id: string, key: string, on: boolean) => invoke<CheatState>('set_cheat', { id, key, on }),
  setCheatValue: (id: string, key: string, value: number) => invoke<CheatState>('set_cheat_value', { id, key, value }),
};
