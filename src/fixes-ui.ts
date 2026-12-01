import { invoke } from '@tauri-apps/api/core';
import type { Ui } from './ui-kit';

type Outcome = 'worked' | 'no_effect' | 'broke';
interface Crowd { ok?: boolean; verdict?: string; counts?: { worked: number; no_effect: number; broke: number }; trusted_successes?: number }
interface FixRow {
  id: string; title: string; problem: string; notes: string; risk: string; status: string; source: string; checked: string;
  kind: string; steps?: string[]; link?: string;
  state: 'off' | 'on' | 'partial' | 'manual'; mine: Outcome | null; crowd: Crowd | null;
}

const fx = {
  list: (id: string) => invoke<FixRow[]>('game_fixes', { id }),
  set: (id: string, fixId: string, on: boolean) => invoke<string>('fix_set', { id, fixId, on }),
  outcome: (id: string, fixId: string, outcome: Outcome) => invoke<void>('fix_outcome', { id, fixId, outcome }),
  sharing: (enable: boolean | null) => invoke<boolean>('fix_sharing', { enable }),
  sync: (id: string) => invoke<number>('fix_sync', { id }),
};

const BADGE: Record<string, string> = {
  verified: 'Verified by players', likely: 'Likely works', reported: 'Few reports', disputed: 'Disputed', broken: 'Reported broken', untested: 'Untested',
};
const MINE: Record<Outcome, string> = { worked: 'It worked for you', no_effect: 'No effect for you', broke: 'It broke things for you' };

function crowdLine(ui: Ui, c: Crowd | null): string {
  const v = c?.verdict ?? 'untested';
  const n = c?.counts ? c.counts.worked + c.counts.no_effect + c.counts.broke : 0;
  const detail = n ? ` · ${c!.counts!.worked} of ${n} reports say it worked` : '';
  return `<span class="fx-badge fx-${ui.h(v)}">${ui.h(BADGE[v] ?? v)}</span>${ui.h(detail)}`;
}

function row(ui: Ui, f: FixRow): string {
  const guide = f.kind === 'guide';
  const steps = guide && f.steps ? `<ol>${f.steps.map((s) => `<li>${ui.h(s)}</li>`).join('')}</ol>` : '';
  const toggle = guide
    ? ''
    : `<button class="pill ${f.state === 'on' ? 'ghost' : 'primary'}" data-m="${f.state === 'on' ? 'off' : 'on'}:${ui.h(f.id)}">${f.state === 'on' ? 'Turn off' : f.state === 'partial' ? 'Finish turning on' : 'Turn on'}</button>`;
  const ask = !guide && f.state === 'on'
    ? `<div class="fx-ask">${f.mine ? ui.h(MINE[f.mine]) + ' · ' : 'Did it help? '}
        <button class="pill ghost" data-m="worked:${ui.h(f.id)}">Worked</button>
        <button class="pill ghost" data-m="no_effect:${ui.h(f.id)}">No effect</button>
        <button class="pill ghost" data-m="broke:${ui.h(f.id)}">Broke it</button></div>`
    : f.mine ? `<div class="fx-ask">${ui.h(MINE[f.mine])}</div>` : '';
  return `<div class="fx-row">
    <div><b>${ui.h(f.title)}</b> ${f.status === 'verified' ? '<span class="fx-badge fx-verified">Tested by Hilt</span>' : ''}</div>
    <p>${ui.h(f.problem)}</p>${steps}
    <p class="s">${crowdLine(ui, f.crowd)} · risk: ${ui.h(f.risk)}${f.source ? ` · source: ${ui.h(f.source)}` : ''}</p>
    ${f.notes ? `<p class="s">${ui.h(f.notes)}</p>` : ''}
    ${toggle}${ask}</div>`;
}

/** Fixes for one game: switch each on or off, say whether it worked, see what other players found. */
export async function gameFixes(ui: Ui, id: string, name: string): Promise<void> {
  let share = false;
  try {
    share = await fx.sharing(null);
    await Promise.race([fx.sync(id), new Promise<number>((res) => setTimeout(() => res(0), 6000))]);
  } catch {
    /* offline or server busy: show what is cached */
  }
  for (;;) {
    let rows: FixRow[];
    try {
      rows = await fx.list(id);
    } catch (e) {
      ui.toast(ui.errText(e), 'error');
      return;
    }
    const body = rows.length
      ? rows.map((f) => row(ui, f)).join('')
      : '<p>No fixes are listed for this game yet. They are added as they are tested; anything listed here can be switched off again.</p>';
    const r = await ui.modal(`Fixes · ${name}`, body + `<p class="s">Sharing your results helps other players see what works. Sharing is ${share ? 'on' : 'off'}; it sends only the fix, the game build, how it went and a rough hardware type, never paths or names.</p>`, [
      { label: 'Close', value: 'close' },
      { label: share ? 'Stop sharing results' : 'Share my results…', value: 'share' },
      { label: 'Refresh player results', value: 'sync' },
    ]);
    if (!r || r.value === 'close') return;
    try {
      if (r.value === 'share') {
        if (share) {
          share = await fx.sharing(false);
        } else {
          const ok = await ui.modal('Share fix results?', '<p>When you say whether a fix worked, Hilt sends the fix, the game build, the outcome, how long the game ran, a rough hardware type such as “nvidia-win11”, and play time rounded to half an hour, signed with a random key made on this PC. No file paths, names or IP addresses are kept. You can stop at any time.</p>', [
            { label: 'Not now', value: 'no' },
            { label: 'Share my results', value: 'yes', style: 'primary' },
          ]);
          if (ok?.value === 'yes') share = await fx.sharing(true);
        }
      } else if (r.value === 'sync') {
        await fx.sync(id);
      } else {
        const [action, fixId] = r.value.split(':');
        if (action === 'on' || action === 'off') {
          await fx.set(id, fixId, action === 'on');
          ui.toast(action === 'on' ? 'Fix turned on.' : 'Fix turned off.');
        } else if (action === 'worked' || action === 'no_effect' || action === 'broke') {
          await fx.outcome(id, fixId, action);
          ui.toast('Thanks, noted.');
          if (share) void fx.sync(id).catch(() => undefined);
        }
      }
    } catch (e) {
      ui.toast(ui.errText(e), 'error');
    }
  }
}
