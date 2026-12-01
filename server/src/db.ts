// A tiny database interface so the same code runs on Cloudflare D1 and, in tests, on node:sqlite.
export interface Db {
  run(sql: string, ...args: unknown[]): Promise<void>;
  all<T = Record<string, unknown>>(sql: string, ...args: unknown[]): Promise<T[]>;
  first<T = Record<string, unknown>>(sql: string, ...args: unknown[]): Promise<T | null>;
}

// Minimal shape of the D1 binding we use.
interface D1Like {
  prepare(sql: string): {
    bind(...args: unknown[]): {
      run(): Promise<unknown>;
      all(): Promise<{ results: unknown[] }>;
    };
  };
}

export function d1(db: D1Like): Db {
  return {
    async run(sql, ...args) {
      await db.prepare(sql).bind(...args).run();
    },
    async all<T>(sql: string, ...args: unknown[]) {
      return (await db.prepare(sql).bind(...args).all()).results as T[];
    },
    async first<T>(sql: string, ...args: unknown[]) {
      const rows = (await db.prepare(sql).bind(...args).all()).results as T[];
      return rows[0] ?? null;
    },
  };
}
