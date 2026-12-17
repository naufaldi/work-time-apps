import { Database } from "bun:sqlite";

/** One field value with the hybrid logical clock of the edit that set it. */
export interface FieldValue {
  v: unknown;
  hlc: string;
}

export type Fields = Record<string, FieldValue>;

export interface Op {
  opId: string;
  kind: string;
  id: string;
  fields: Fields;
}

export interface StoredRecord {
  seq: number;
  kind: string;
  id: string;
  fields: Fields;
}

const KINDS: Record<string, readonly string[]> = {
  task: ["title", "estimate", "done_at", "deleted", "created_at", "archived_at"],
  session: ["core", "extra_min", "link", "category"],
  break: ["core"],
  water: ["core", "deleted"],
};
const ID = /^[A-Za-z0-9_-]{1,64}$/;
const HLC = /^\d{13}-[0-9a-f]{4}-[A-Za-z0-9_-]{1,64}$/;
const MAX_FIELD_BYTES = 64 * 1024;
export const MAX_OPS = 500;

export class InvalidOp extends Error {}

function validate(op: unknown): Op {
  if (typeof op !== "object" || op === null) throw new InvalidOp("an operation isn't an object");
  const o = op as Partial<Op>;
  if (typeof o.opId !== "string" || !ID.test(o.opId)) throw new InvalidOp("bad opId");
  if (typeof o.kind !== "string" || !(o.kind in KINDS)) throw new InvalidOp("unknown kind");
  if (typeof o.id !== "string" || !ID.test(o.id)) throw new InvalidOp("bad record id");
  if (typeof o.fields !== "object" || o.fields === null) throw new InvalidOp("no fields");
  const allowed = KINDS[o.kind] ?? [];
  const entries = Object.entries(o.fields);
  if (entries.length === 0) throw new InvalidOp("no fields");
  for (const [name, f] of entries) {
    if (!allowed.includes(name)) throw new InvalidOp(`unknown field ${name}`);
    if (typeof f !== "object" || f === null || typeof f.hlc !== "string" || !HLC.test(f.hlc))
      throw new InvalidOp(`bad clock on ${name}`);
    if (!("v" in f)) throw new InvalidOp(`no value for ${name}`);
    if (JSON.stringify(f.v).length > MAX_FIELD_BYTES) throw new InvalidOp(`${name} is too large`);
  }
  return o as Op;
}

/** Per-field last-writer-wins by clock; a tombstone is sticky, so a delete beats any edit. */
export function mergeFields(
  current: Fields,
  incoming: Fields,
): { fields: Fields; changed: boolean } {
  const fields: Fields = { ...current };
  let changed = false;
  for (const [name, f] of Object.entries(incoming)) {
    const old = fields[name];
    if (name === "deleted") {
      const v = old?.v === true || f.v === true;
      const hlc = !old || f.hlc > old.hlc ? f.hlc : old.hlc;
      if (!old || old.v !== v || old.hlc !== hlc) {
        fields[name] = { v, hlc };
        changed = true;
      }
      continue;
    }
    if (!old || f.hlc > old.hlc) {
      fields[name] = { v: f.v, hlc: f.hlc };
      changed = true;
    }
  }
  return { fields, changed };
}

/**
 * The service's storage. Every query is scoped by the account id taken from the verified
 * token, never from the request body.
 */
export class SyncStore {
  readonly db: Database;

  constructor(path = ":memory:") {
    this.db = new Database(path, { create: true, strict: true });
    this.db.exec("PRAGMA journal_mode = WAL");
    this.db.exec(`
      CREATE TABLE IF NOT EXISTS records (
        account_id TEXT NOT NULL, kind TEXT NOT NULL, id TEXT NOT NULL,
        fields TEXT NOT NULL, seq INTEGER NOT NULL,
        PRIMARY KEY (account_id, kind, id)
      );
      CREATE INDEX IF NOT EXISTS records_by_seq ON records (account_id, seq);
      CREATE TABLE IF NOT EXISTS ops (
        account_id TEXT NOT NULL, op_id TEXT NOT NULL,
        PRIMARY KEY (account_id, op_id)
      );
      CREATE TABLE IF NOT EXISTS counter (id INTEGER PRIMARY KEY CHECK (id = 1), seq INTEGER NOT NULL);
      INSERT OR IGNORE INTO counter (id, seq) VALUES (1, 0);
      CREATE TABLE IF NOT EXISTS accounts (
        account_id TEXT PRIMARY KEY, epoch INTEGER NOT NULL,
        delete_id TEXT, deleted_at INTEGER
      );
    `);
  }

  /** The account's data generation: it starts at 0 and moves on with every deletion. */
  epoch(accountId: string): number {
    return this.accountRow(accountId)?.epoch ?? 0;
  }

  /** When the account's data was last deleted, or null while it never was. */
  deletedAt(accountId: string): number | null {
    return this.accountRow(accountId)?.deleted_at ?? null;
  }

  /** What a computer asks before it uploads or deletes: the epoch it must bind to, and when
   * the account was last deleted, so work older than a deletion is never uploaded as new. */
  accountInfo(accountId: string): { epoch: number; deletedAt: number | null } {
    const row = this.accountRow(accountId);
    return { epoch: row?.epoch ?? 0, deletedAt: row?.deleted_at ?? null };
  }

  private accountRow(
    accountId: string,
  ): { epoch: number; delete_id: string | null; deleted_at: number | null } | null {
    return (
      this.db
        .query<{ epoch: number; delete_id: string | null; deleted_at: number | null }, [string]>(
          "SELECT epoch, delete_id, deleted_at FROM accounts WHERE account_id = ?",
        )
        .get(accountId) ?? null
    );
  }

  /**
   * Deletes every record and remembered operation of the account in one transaction and moves
   * its epoch on, so computers still holding the old data can't upload it again. A retry with
   * the request id of the last deletion, still at that deletion's epoch, returns that
   * deletion's result; any other request from an older epoch is refused, so a delayed retry
   * can't erase work uploaded after a later deletion.
   */
  deleteAccount(
    accountId: string,
    requestId: string,
    epoch: number,
    now = Date.now(),
  ): { ok: true; epoch: number } | { ok: false; epoch: number } {
    const run = this.db.transaction(() => {
      const row = this.accountRow(accountId);
      const current = row?.epoch ?? 0;
      if (row?.delete_id === requestId && epoch === current - 1) {
        return { ok: true as const, epoch: current };
      }
      if (epoch !== current) return { ok: false as const, epoch: current };
      this.db.query("DELETE FROM records WHERE account_id = ?").run(accountId);
      this.db.query("DELETE FROM ops WHERE account_id = ?").run(accountId);
      this.db
        .query(
          `INSERT INTO accounts (account_id, epoch, delete_id, deleted_at) VALUES (?, ?, ?, ?)
           ON CONFLICT (account_id) DO UPDATE SET epoch = excluded.epoch,
             delete_id = excluded.delete_id, deleted_at = excluded.deleted_at`,
        )
        .run(accountId, current + 1, requestId, now);
      return { ok: true as const, epoch: current + 1 };
    });
    return run();
  }

  /** Applies each operation at most once per account and returns the ids it has seen. */
  push(accountId: string, raw: unknown[]): string[] {
    const ops = raw.map(validate);
    const seen = this.db.query<{ one: number }, [string, string]>(
      "SELECT 1 AS one FROM ops WHERE account_id = ? AND op_id = ?",
    );
    const read = this.db.query<{ fields: string }, [string, string, string]>(
      "SELECT fields FROM records WHERE account_id = ? AND kind = ? AND id = ?",
    );
    const bump = this.db.query<{ seq: number }, []>(
      "UPDATE counter SET seq = seq + 1 WHERE id = 1 RETURNING seq",
    );
    const write = this.db.query(
      `INSERT INTO records (account_id, kind, id, fields, seq) VALUES (?, ?, ?, ?, ?)
       ON CONFLICT (account_id, kind, id) DO UPDATE SET fields = excluded.fields, seq = excluded.seq`,
    );
    const remember = this.db.query("INSERT INTO ops (account_id, op_id) VALUES (?, ?)");
    const run = this.db.transaction(() => {
      const acked: string[] = [];
      for (const op of ops) {
        if (!seen.get(accountId, op.opId)) {
          const row = read.get(accountId, op.kind, op.id);
          const current = row ? (JSON.parse(row.fields) as Fields) : {};
          const { fields, changed } = mergeFields(current, op.fields);
          if (changed) {
            const seq = bump.get()?.seq ?? 0;
            write.run(accountId, op.kind, op.id, JSON.stringify(fields), seq);
          }
          remember.run(accountId, op.opId);
        }
        acked.push(op.opId);
      }
      return acked;
    });
    return run();
  }

  /**
   * Pushes only while the caller's epoch is current, checked in the same transaction as the
   * writes, so an upload racing a deletion either lands before it and is deleted with it, or
   * is refused. A push without an epoch is a computer that never bound one: it is accepted
   * only while the account has never been deleted, so a lost first reply can't be replayed
   * into a new generation.
   */
  pushAt(
    accountId: string,
    epoch: number | undefined,
    raw: unknown[],
  ): { ok: true; acked: string[]; epoch: number } | { ok: false; epoch: number } {
    const run = this.db.transaction(() => {
      const row = this.accountRow(accountId);
      const current = row?.epoch ?? 0;
      if (epoch === undefined) {
        if (row && row.deleted_at !== null) return { ok: false as const, epoch: current };
      } else if (epoch !== current) {
        return { ok: false as const, epoch: current };
      }
      return { ok: true as const, acked: this.push(accountId, raw), epoch: current };
    });
    return run();
  }

  /** Records changed after the cursor, oldest first. */
  changes(accountId: string, after: number, limit: number) {
    const rows = this.db
      .query<{ kind: string; id: string; fields: string; seq: number }, [string, number, number]>(
        "SELECT kind, id, fields, seq FROM records WHERE account_id = ? AND seq > ? ORDER BY seq LIMIT ?",
      )
      .all(accountId, after, limit + 1);
    const more = rows.length > limit;
    const page = rows.slice(0, limit);
    const records: StoredRecord[] = page.map((r) => ({
      seq: r.seq,
      kind: r.kind,
      id: r.id,
      fields: JSON.parse(r.fields) as Fields,
    }));
    return { records, cursor: page.at(-1)?.seq ?? after, more };
  }
}
