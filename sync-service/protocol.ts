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

export function validate(op: unknown): Op {
  if (typeof op !== "object" || op === null) throw new InvalidOp("an operation isn't an object");
  const o = op as Partial<Op>;
  if (typeof o.opId !== "string" || !ID.test(o.opId)) throw new InvalidOp("bad opId");
  if (typeof o.kind !== "string" || !Object.hasOwn(KINDS, o.kind))
    throw new InvalidOp("unknown kind");
  if (typeof o.id !== "string" || !ID.test(o.id)) throw new InvalidOp("bad record id");
  if (typeof o.fields !== "object" || o.fields === null) throw new InvalidOp("no fields");
  const allowed = KINDS[o.kind] ?? [];
  const entries = Object.entries(o.fields);
  const fields: Fields = {};
  if (entries.length === 0) throw new InvalidOp("no fields");
  for (const [name, f] of entries) {
    if (!allowed.includes(name)) throw new InvalidOp(`unknown field ${name}`);
    if (typeof f !== "object" || f === null || typeof f.hlc !== "string" || !HLC.test(f.hlc))
      throw new InvalidOp(`bad clock on ${name}`);
    if (!("v" in f)) throw new InvalidOp(`no value for ${name}`);
    if (name === "deleted" && typeof f.v !== "boolean") throw new InvalidOp("bad tombstone");
    if (name === "core" && (o.kind === "session" || o.kind === "break")) {
      const value = f.v as { outcome?: unknown; endedAt?: unknown } | null;
      if (
        o.kind === "break"
          ? !Number.isSafeInteger(value?.endedAt)
          : value?.outcome !== "completed" && value?.outcome !== "partial"
      )
        throw new InvalidOp("unfinished timer");
    }
    if (new TextEncoder().encode(JSON.stringify(f.v)).length > MAX_FIELD_BYTES)
      throw new InvalidOp(`${name} is too large`);
    fields[name] = { v: f.v, hlc: f.hlc };
  }
  return { opId: o.opId, kind: o.kind, id: o.id, fields };
}
