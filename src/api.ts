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

export interface Detected {
  name: string;
  exe: string;
  added: boolean;
}

export interface Art {
  wallpaper: string | null;
  logo: string | null;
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

export const api = {
  overview: () => invoke<Overview>('overview'),
  selectGame: (id: string | null) => invoke<void>('select_game', { id }),
  detectGames: () => invoke<Detected[]>('detect_games'),
  addGame: (exe: string) => invoke<string>('add_game', { exe }),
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
};
