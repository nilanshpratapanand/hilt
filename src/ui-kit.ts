/** What the game-page helpers need from main.ts, passed in so they stay independent of it. */
export interface Ui {
  modal(title: string, body: string, actions: { label: string; value: string; style?: 'primary' | 'danger' | 'ghost' }[]): Promise<{ value: string; form: HTMLElement } | null>;
  toast(msg: string, kind?: 'ok' | 'warn' | 'error'): void;
  errText(e: unknown): string;
  h(s: unknown): string;
}
