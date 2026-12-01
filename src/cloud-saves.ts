import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import type { Ui } from './ui-kit';

type Conf = 'Guess' | 'Likely' | 'Known' | 'Observed';
type State = 'NothingAnywhere' | 'NoBackupYet' | 'InSync' | 'LocalNewer' | 'CloudNewer' | 'Diverged';
interface Cand { path: string; confidence: Conf; source: string; files: number; bytes: number; selected: boolean }
interface Snap { id: string; created_ms: number; device: string; reason: string; encrypted: boolean; files: number }
interface Status { folder_set: boolean; selection: string[]; state: State | null; snapshots: Snap[]; encrypted_latest: boolean }
interface Folder { folder: string | null; device: string; keep: number }
interface Done { created: boolean; id: string }
interface Restored { restored: number; unchanged: number; safety_snapshot: string | null }

const cs = {
  folder: () => invoke<Folder>('cloud_saves_folder'),
  setFolder: (folder: string, device: string) => invoke<void>('cloud_saves_set_folder', { folder, device }),
  status: (id: string) => invoke<Status>('cloud_saves_status', { id }),
  detect: (id: string) => invoke<Cand[]>('cloud_saves_detect', { id }),
  select: (id: string, paths: string[]) => invoke<void>('cloud_saves_set_selection', { id, paths }),
  recStart: (id: string) => invoke<void>('cloud_saves_record_start', { id }),
  recStop: (id: string) => invoke<Cand[]>('cloud_saves_record_stop', { id }),
  backup: (id: string, passphrase: string | null) => invoke<Done>('cloud_saves_backup', { id, passphrase }),
  restore: (id: string, snapshot: string, passphrase: string | null) => invoke<Restored>('cloud_saves_restore', { id, snapshot, passphrase }),
};

const STATE: Record<State, string> = {
  NothingAnywhere: 'No saves found yet. Tick where this game keeps them, or record a play session.',
  NoBackupYet: 'Not backed up yet.',
  InSync: 'Backed up and up to date.',
  LocalNewer: 'You have newer progress than the backup.',
  CloudNewer: 'A backup exists that this PC does not have. Restore it to get your progress back.',
  Diverged: 'This PC and the backup have both changed. Pick the backup to restore, or back up to keep this PC’s version.',
};
const CONF: Record<Conf, string> = { Observed: 'Changed while you played', Known: 'Known location', Likely: 'Likely', Guess: 'Guess' };

function size(n: number): string {
  const i = Math.min(3, Math.floor(Math.log(Math.max(n, 1)) / Math.log(1024)));
  return (n / 1024 ** i).toFixed(i > 1 ? 1 : 0) + ' ' + ['B', 'KB', 'MB', 'GB'][i];
}

const recording = new Set<string>();

async function chooseFolder(ui: Ui, device: string): Promise<boolean> {
  const r = await ui.modal(
    'Where should Hilt keep your saves?',
    `<p>Pick a folder that OneDrive, Google Drive or Dropbox already syncs. Hilt copies saves into a “Hilt Saves” folder there; it never uploads anything itself, and nothing leaves your PC except through your own cloud app.</p>
     <label>Name for this PC <input id="cs-device" type="text" maxlength="40" value="${ui.h(device)}"></label>`,
    [{ label: 'Cancel', value: 'cancel' }, { label: 'Choose folder…', value: 'choose', style: 'primary' }],
  );
  if (!r || r.value !== 'choose') return false;
  const device2 = r.form.querySelector<HTMLInputElement>('#cs-device')?.value ?? device;
  const picked = await open({ directory: true, multiple: false, title: 'Choose your cloud folder' });
  if (typeof picked !== 'string') return false;
  await cs.setFolder(picked, device2);
  return true;
}

function candRow(ui: Ui, c: Cand): string {
  const meta = c.files ? `${c.files} file${c.files === 1 ? '' : 's'}, ${size(c.bytes)}` : '';
  return `<label class="cs-row"><input type="checkbox" data-cs-path="${ui.h(c.path)}" ${c.selected ? 'checked' : ''}>
    <span><b>${ui.h(CONF[c.confidence])}</b> · ${ui.h(c.source)}${meta ? ` · ${ui.h(meta)}` : ''}<br><code>${ui.h(c.path)}</code></span></label>`;
}

/** Cloud saves for one game: find the saves, back them up to the player's synced folder, and
 *  restore them after a reinstall or on a new PC. */
export async function cloudSaves(ui: Ui, id: string, name: string): Promise<void> {
  let found: Cand[] | null = null;
  try {
    const f = await cs.folder();
    if (!f.folder && !(await chooseFolder(ui, f.device))) return;
  } catch (e) {
    ui.toast(ui.errText(e), 'error');
    return;
  }
  for (;;) {
    let st: Status;
    try {
      st = await cs.status(id);
      if (!found && !st.selection.length) found = await cs.detect(id);
    } catch (e) {
      ui.toast(ui.errText(e), 'error');
      return;
    }
    const cands: Cand[] = found ?? st.selection.map((path) => ({ path, confidence: 'Known' as Conf, source: 'Chosen earlier', files: 0, bytes: 0, selected: true }));
    const rec = recording.has(id);
    const list = cands.length
      ? cands.map((c) => candRow(ui, c)).join('')
      : '<p>Hilt found nothing yet. Press “Record a play session”, play, close the game, then press “Stop and find saves”.</p>';
    const snaps = st.snapshots.length
      ? `<label>Backup to restore <select id="cs-snap">${st.snapshots.map((s) => `<option value="${ui.h(s.id)}">${ui.h(new Date(s.created_ms).toLocaleString())} · ${ui.h(s.device)}${s.reason === 'before restore' ? ' · safety copy' : ''}${s.encrypted ? ' · encrypted' : ''}</option>`).join('')}</select></label>`
      : '';
    const body = `<p>${st.state ? ui.h(STATE[st.state]) : ''}</p>
      ${rec ? '<p><b>Recording.</b> Play the game, close it, then press “Stop and find saves”.</p>' : ''}
      <div class="cs-list">${list}</div>
      ${snaps}
      <label>Passphrase (optional, encrypts the backup) <input id="cs-pass" type="password" autocomplete="off" ${st.encrypted_latest ? 'placeholder="needed to restore the latest backup"' : ''}></label>`;
    const r = await ui.modal(`Cloud saves · ${name}`, body, [
      { label: 'Close', value: 'close' },
      { label: 'Find saves', value: 'find' },
      { label: rec ? 'Stop and find saves' : 'Record a play session', value: 'record' },
      ...(st.snapshots.length ? [{ label: 'Restore…', value: 'restore', style: 'danger' as const }] : []),
      { label: 'Back up now', value: 'backup', style: 'primary' as const },
    ]);
    if (!r || r.value === 'close') return;
    const pass = r.form.querySelector<HTMLInputElement>('#cs-pass')?.value ?? '';
    const checked = [...r.form.querySelectorAll<HTMLInputElement>('input[data-cs-path]:checked')].map((i) => i.dataset.csPath!);
    try {
      if (r.value === 'find') {
        found = await cs.detect(id);
      } else if (r.value === 'record') {
        if (rec) {
          found = await cs.recStop(id);
          recording.delete(id);
          ui.toast(found.length ? 'Found what changed while you played.' : 'Nothing changed. Did the game save?', found.length ? 'ok' : 'warn');
        } else {
          await cs.recStart(id);
          recording.add(id);
          ui.toast('Recording. Play, close the game, then come back.');
        }
      } else if (r.value === 'backup') {
        if (!checked.length && !st.selection.length) {
          ui.toast('Tick at least one location first.', 'warn');
          continue;
        }
        if (checked.length) await cs.select(id, checked);
        ui.toast('Backing up saves…');
        const out = await cs.backup(id, pass || null);
        ui.toast(out.created ? 'Saves backed up.' : 'Nothing changed since the last backup.');
        found = null;
      } else if (r.value === 'restore') {
        const snap = r.form.querySelector<HTMLSelectElement>('#cs-snap');
        if (!snap?.value) continue;
        const sure = await ui.modal(`Restore saves for ${name}?`, `<p>The backup from ${ui.h(snap.selectedOptions[0]?.text)} will replace saves that differ. Hilt keeps a safety copy of what it replaces first.</p>`, [
          { label: 'Cancel', value: 'cancel' },
          { label: 'Restore saves', value: 'restore', style: 'danger' },
        ]);
        if (sure?.value !== 'restore') continue;
        const done = await cs.restore(id, snap.value, pass || null);
        ui.toast(done.restored ? `Restored ${done.restored} file${done.restored === 1 ? '' : 's'}.` : 'Your saves already match this backup.');
        found = null;
      }
    } catch (e) {
      ui.toast(ui.errText(e), 'error');
    }
  }
}
