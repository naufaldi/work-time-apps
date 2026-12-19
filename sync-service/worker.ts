import type { D1Database, D1PreparedStatement } from "@cloudflare/workers-types";
import { createHandler } from "./handler";
import { type Fields, validate } from "./protocol";
import { clerkVerifier } from "./verify";

interface Env {
  DB: D1Database;
  CLERK_SECRET_KEY: string;
  WORK_TIME_CLERK_CLIENT_ID: string;
}

interface Account {
  epoch: number;
  deletedAt: number | null;
  deleteId: string | null;
}

function required<T>(value: T | null | undefined): T {
  if (value == null) throw new Error("missing D1 result");
  return value;
}

class D1Store {
  constructor(private db: D1Database) {}

  private info(account: string) {
    return this.db
      .prepare(`SELECT coalesce(epoch,0) AS epoch, deleted_at AS deletedAt, delete_id AS deleteId
      FROM (SELECT 1) LEFT JOIN accounts ON account = ?`)
      .bind(account);
  }

  async accountInfo(account: string) {
    const { epoch, deletedAt } = required(await this.info(account).first<Account>());
    return { epoch, deletedAt };
  }

  async deleteAccount(account: string, requestId: string, epoch: number) {
    const [, , info] = await this.db.batch<Account>([
      this.db.prepare("INSERT OR IGNORE INTO accounts(account) VALUES (?)").bind(account),
      this.db
        .prepare(`UPDATE accounts SET epoch = epoch + 1, delete_id = ?, deleted_at = ?
        WHERE account = ? AND epoch = ?`)
        .bind(requestId, Date.now(), account, epoch),
      this.info(account),
    ]);
    const current = required(info?.results[0]);
    return {
      ok: current.epoch === epoch + 1 && current.deleteId === requestId,
      epoch: current.epoch,
    };
  }

  async pushAt(account: string, epoch: number | undefined, raw: unknown[]) {
    const ops = raw.map(validate);
    const expected = epoch ?? 0;
    const writes: D1PreparedStatement[] = [];
    let chunk: string[] = [];
    let bytes = 0;
    const flush = () => {
      writes.push(
        this.db
          .prepare(`INSERT INTO uploads(account,op_id,kind,id,fields)
        SELECT ?1, value ->> 'opId', value ->> 'kind', value ->> 'id', value -> 'fields'
        FROM json_each(?2) WHERE coalesce((SELECT epoch FROM accounts WHERE account = ?1),0) = ?3
        ON CONFLICT(account,op_id) DO NOTHING`)
          .bind(account, `[${chunk.join(",")}]`, expected),
      );
      chunk = [];
      bytes = 0;
    };
    for (const { opId, kind, id, fields } of ops) {
      const json = JSON.stringify({ opId, kind, id, fields });
      const size = new TextEncoder().encode(json).length;
      if (bytes + size > 1_000_000 && chunk.length) flush();
      chunk.push(json);
      bytes += size;
    }
    if (chunk.length) flush();
    const result = await this.db.batch<Account>([this.info(account), ...writes]);
    const current = required(result[0]?.results[0]).epoch;
    if (expected !== current) return { ok: false as const, epoch: current };
    return { ok: true as const, epoch: current, acked: ops.map((op) => op.opId) };
  }

  async page(account: string, after: number, limit: number) {
    limit = Math.min(limit, 20);
    const [info, rows] = await this.db.batch([
      this.info(account),
      this.db
        .prepare(`SELECT r.seq, r.kind, r.id,
        (SELECT json_group_object(name,json(field)) FROM fields f
          WHERE f.account=r.account AND f.kind=r.kind AND f.id=r.id) AS fields
        FROM records r WHERE r.account=? AND r.seq>? ORDER BY r.seq LIMIT ?`)
        .bind(account, after, limit + 1),
    ]);
    const data = required(rows).results as {
      seq: number;
      kind: string;
      id: string;
      fields: string;
    }[];
    const records = data
      .slice(0, limit)
      .map((row) => ({ ...row, fields: JSON.parse(row.fields) as Fields }));
    return {
      epoch: (required(info?.results[0]) as Account).epoch,
      records,
      cursor: records.at(-1)?.seq ?? after,
      more: data.length > limit,
    };
  }
}

export default {
  async fetch(request: Request, env: Env) {
    try {
      if (!env.CLERK_SECRET_KEY || !env.WORK_TIME_CLERK_CLIENT_ID || !env.DB)
        throw new Error("missing binding");
      const verify = clerkVerifier({
        apiUrl: "https://api.clerk.com/v1",
        secretKey: env.CLERK_SECRET_KEY,
        clientId: env.WORK_TIME_CLERK_CLIENT_ID,
      });
      return await createHandler(new D1Store(env.DB), verify)(request);
    } catch {
      return Response.json(
        { error: "unavailable" },
        { status: 503, headers: { "cache-control": "no-store" } },
      );
    }
  },
};
