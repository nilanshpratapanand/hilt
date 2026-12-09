import { invoke } from '@tauri-apps/api/core';
import './account.css';

type View = { configured: boolean; email: string | null; pro: boolean; pro_until: number; auto_backup: boolean; note: string | null };
type Toast = (m: string, kind?: 'error' | 'warn') => void;

const esc = (s: string) => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
let code = '';
let waiting = 0;

export async function mountAccount(toast: Toast) {
  const main = document.querySelector<HTMLElement>('#main')!;
  main.innerHTML = '<section class="account-page" data-account><h1>Account</h1></section>';
  await draw(toast);
}

async function draw(toast: Toast, given?: View) {
  const v = given ?? (await invoke<View>('account_status'));
  const root = document.querySelector<HTMLElement>('[data-account]');
  if (!root) return;
  const button = (act: string, label: string, style = 'ghost') => `<button class="pill ${style}" data-acc="${act}">${label}</button>`;
  const until = new Date(v.pro_until * 1000).toLocaleDateString();
  root.innerHTML = `<h1>Account</h1>
    <div class="card account-card">${
      !v.configured
        ? '<p>Accounts are not set up in this build.</p>'
        : v.email
          ? `<p><b>${esc(v.email)}</b></p><p>${v.pro ? `Hilt Pro until ${until}` : 'Free plan'}</p>
             <div class="account-row">${button('buy', v.pro ? 'Add 45 days · ₹60' : 'Get Pro · ₹60 for 45 days', 'primary')}${button('refresh', 'Refresh')}${button('signout', 'Sign out')}</div>`
          : code
            ? `<p>Type this code in the browser page:</p><p class="account-code">${esc(code)}</p>`
            : `<p>Sign in to get Hilt Pro. Everything else works without an account.</p><div class="account-row">${button('signin', 'Continue with Google', 'primary')}</div>`
    }${v.note ? `<p class="account-note">${esc(v.note)}</p>` : ''}</div>
    <div class="card account-card"><h2>Pro: automatic cloud backup</h2>
      <p>Backs up a game's saves to your cloud folder when you close the game, while Hilt is running. These copies are not passphrase-encrypted. Manual backup and restore stay free.</p>
      <label><input type="checkbox" data-auto ${v.auto_backup ? 'checked' : ''} ${v.pro ? '' : 'disabled'}> Back up after I play</label></div>`;

  root.querySelectorAll<HTMLButtonElement>('[data-acc]').forEach((b) => (b.onclick = () => void act(b.dataset.acc!, toast)));
  root.querySelector<HTMLInputElement>('[data-auto]')!.onchange = async (e) => {
    try {
      await draw(toast, await invoke<View>('account_set_auto_backup', { on: (e.target as HTMLInputElement).checked }));
    } catch (err) {
      toast(String(err), 'error');
    }
  };
}

async function act(what: string, toast: Toast) {
  try {
    if (what === 'buy') {
      await invoke('account_buy');
      toast('Finish paying in your browser, then press Refresh.');
    } else if (what === 'signin') {
      const s = await invoke<{ id: string; code: string; verifier: string }>('account_start');
      code = s.code;
      clearInterval(waiting);
      const started = Date.now();
      let busy = false;
      const stop = () => { clearInterval(waiting); code = ''; };
      waiting = window.setInterval(async () => {
        if (busy) return;
        busy = true;
        try {
          const v = await invoke<View | null>('account_poll', { id: s.id, verifier: s.verifier });
          if (v) { stop(); await draw(toast, v); }
          else if (Date.now() - started > 600_000) { stop(); await draw(toast); }
        } catch (e) {
          stop();
          toast(String(e), 'error');
          await draw(toast);
        }
        busy = false;
      }, 3000);
      await draw(toast);
    } else {
      await draw(toast, await invoke<View>(what === 'refresh' ? 'account_refresh' : 'account_signout'));
    }
  } catch (e) {
    toast(String(e), 'error');
  }
}

/** Renews the licence at start-up, and backs up saves when a game closes (Pro, if switched on). */
export function initAccount(games: () => { id: string; name: string }[], toast: Toast) {
  void invoke('account_refresh').catch(() => {});
  const running = new Set<string>();
  let busy = false;
  setInterval(async () => {
    if (busy) return;
    busy = true;
    try {
      const v = await invoke<View>('account_status');
      if (v.pro && v.auto_backup) {
        for (const g of games()) {
          const now = await invoke<boolean>('game_running', { id: g.id }).catch(() => false);
          if (now) running.add(g.id);
          else if (running.delete(g.id)) {
            await invoke<boolean>('cloud_saves_auto_backup', { id: g.id })
              .then((made) => { if (made) toast(`${g.name}: saves backed up`); })
              .catch((e) => toast(`${g.name}: ${String(e)}`, 'warn'));
          }
        }
      } else running.clear();
    } finally {
      busy = false;
    }
  }, 20_000);
}
