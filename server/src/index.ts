import { handle, nightly, type Env } from './api.ts';
import { d1 } from './db.ts';
import { recomputeAccuracy } from './trust.ts';

interface WorkerEnv extends Env { DB: Parameters<typeof d1>[0] }

export default {
  async fetch(req: Request, env: WorkerEnv): Promise<Response> {
    try {
      return await handle(req, d1(env.DB), env, Date.now());
    } catch {
      // Never leak internals; the client only needs to know to retry later.
      return new Response(JSON.stringify({ ok: false, error: 'server error' }), { status: 500, headers: { 'content-type': 'application/json' } });
    }
  },
  async scheduled(_e: unknown, env: WorkerEnv): Promise<void> {
    await nightly(d1(env.DB), Date.now(), recomputeAccuracy);
  },
};
