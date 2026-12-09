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
  /** Unity game running C# (Mono): BepInEx plugins work. */
  unity_mono: boolean;
  bepinex: boolean;
  /** BepInEx version when Hilt installed it. */
  hilt_bepinex: string | null;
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
  mod_sources: { key: string; label: string }[];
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
  /** The player's own mark after trying it in game. */
  report: 'works' | 'broken' | null;
  /** That mark was made on a different game build. */
  report_old_build: boolean;
}

export interface CheatState {
  supported: boolean;
  framework: string;
  framework_ok: boolean;
  /** Hilt runs these cheats itself (memory engine): nothing is installed into the game. */
  in_hilt: boolean;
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



export const api = {
  overview: () => invoke<Overview>('overview'),
  recoverInstalls: () =>
    invoke<{ game: string; mod_id: string; restored: number; removed: number; problems: string[] }[]>('recover_installs'),
  selectGame: (id: string | null) => invoke<void>('select_game', { id }),
  detectGames: (rescan = false) => invoke<Detected[]>('detect_games', { rescan }),
  cancelDetect: () => invoke<void>('cancel_detect'),
  addGame: (exe: string, name?: string) => invoke<string>('add_game', { exe, name: name ?? null }),
  removeGame: (id: string) => invoke<void>('remove_game', { id }),
  uninstallInfo: (id: string) =>
    invoke<{ name: string; folder: string; plan: { kind: 'steam'; app_id: number } | { kind: 'uninstaller'; exe: string; path: string } | { kind: 'folder'; path: string; bytes: number; download: boolean } }>('uninstall_info', { id }),
  uninstallGame: (id: string) => invoke<string>('uninstall_game', { id }),
  gameView: (id: string) => invoke<GameView>('game_view', { id }),
  gameArt: (id: string) => invoke<Art>('game_art', { id }),
  inspectArchives: (paths: string[]) => invoke<{ source: string; files: number; programs: string[] }[]>('inspect_archives', { paths }),
  importMods: (id: string, paths: string[]) => invoke<ImportOutcome[]>('import_mods', { id, paths }),
  setModOption: (id: string, modId: string, option: string) =>
    invoke<GameView>('set_mod_option', { id, modId, option }),
  checkInstall: (id: string, modId: string) => invoke<InstallCheck>('check_install', { id, modId }),
  setModEnabled: (id: string, modId: string, enabled: boolean) =>
    invoke<GameView>('set_mod_enabled', { id, modId, enabled }),
  deleteMod: (id: string, modId: string) => invoke<GameView>('delete_mod', { id, modId }),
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
  smoothCap: (id: string, fps?: number) => invoke<number>('smooth_cap', { id, fps: fps ?? null }),
  launchGame: (id: string) => invoke<void>('launch_game', { id }),
  saves: (id:string, action:'list'|'backup'|'restore', backup?:string) =>
    invoke<{name:string;when:string}[]>('game_saves',{id,action,backup:backup??null}),
  gameRunning: (id: string) => invoke<boolean>('game_running', { id }),
  stopGame: (id: string) => invoke<void>('stop_game', { id }),
  openGameFolder: (id: string) => invoke<void>('open_game_folder', { id }),
  openModFolder: (id: string, modId: string) => invoke<void>('open_mod_folder', { id, modId }),
  fluffyArchives: (id: string) => invoke<FoundArchive[]>('fluffy_archives', { id }),
  cheatState: (id: string) => invoke<CheatState>('cheat_state', { id }),
  installCheats: (id: string) => invoke<CheatState>('install_cheats', { id }),
  removeCheats: (id: string) => invoke<CheatState>('remove_cheats', { id }),
  setCheat: (id: string, key: string, on: boolean) => invoke<CheatState>('set_cheat', { id, key, on }),
  setCheatValue: (id: string, key: string, value: number) => invoke<CheatState>('set_cheat_value', { id, key, value }),
  reportCheat: (id: string, key: string, result: 'works' | 'broken' | null) => invoke<CheatState>('report_cheat', { id, key, result }),
};
