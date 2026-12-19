import { describe, expect, test } from "bun:test";
import { createHandler } from "./server";
import { mergeFields, SyncStore } from "./store";
import { clerkVerifier, type Verifier } from "./verify";

const hlc = (ms: number, device = "dev1", counter = 0) =>
  `${String(ms).padStart(13, "0")}-${counter.toString(16).padStart(4, "0")}-${device}`;

const taskOp = (opId: string, id: string, title: string, at: number, device = "dev1") => ({
  opId,
  kind: "task",
  id,
  fields: {
    title: { v: title, hlc: hlc(at, device) },
    created_at: { v: at, hlc: hlc(at, device) },
    deleted: { v: false, hlc: hlc(at, device) },
  },
});

const tokens: Record<string, string> = { "at-ana": "user_ana", "at-ben": "user_ben" };
const fakeVerify: Verifier = async (t) =>
  t in tokens
    ? { ok: true, accountId: tokens[t] as string }
    : { ok: false, status: 401, reason: "no" };

function service(verify = fakeVerify) {
  const store = new SyncStore();
  const handle = createHandler(store, verify);
  const call = (method: string, path: string, token?: string, body?: unknown) =>
    handle(
      new Request(`http://sync.test${path}`, {
        method,
        headers: token ? { authorization: `Bearer ${token}` } : {},
        body: body === undefined ? undefined : JSON.stringify(body),
      }),
    );
  return { store, call };
}

describe("sync service", () => {
  test("a replayed upload is applied once and acknowledged again", async () => {
    const { call } = service();
    const op = taskOp("op-1", "t1", "Write spec", 1_000);
    const first = await (await call("POST", "/v1/push", "at-ana", { ops: [op] })).json();
    const again = await (await call("POST", "/v1/push", "at-ana", { ops: [op] })).json();
    expect(first.acked).toEqual(["op-1"]);
    expect(again.acked).toEqual(["op-1"]);
    const page = await (await call("GET", "/v1/changes?after=0", "at-ana")).json();
    expect(page.records).toHaveLength(1);
    expect(page.records[0].seq).toBe(1);
  });

  test("one account never reads or overwrites another account's records", async () => {
    const { call } = service();
    await call("POST", "/v1/push", "at-ana", { ops: [taskOp("op-1", "t1", "Ana's task", 1_000)] });
    const benSees = await (await call("GET", "/v1/changes?after=0", "at-ben")).json();
    expect(benSees.records).toEqual([]);
    await call("POST", "/v1/push", "at-ben", { ops: [taskOp("op-1", "t1", "Ben's task", 9_000)] });
    const ana = await (await call("GET", "/v1/changes?after=0", "at-ana")).json();
    const ben = await (await call("GET", "/v1/changes?after=0", "at-ben")).json();
    expect(ana.records[0].fields.title.v).toBe("Ana's task");
    expect(ben.records[0].fields.title.v).toBe("Ben's task");
  });

  test("requests without a token Clerk accepts are refused before any read", async () => {
    const { call } = service();
    expect((await call("GET", "/v1/changes?after=0")).status).toBe(401);
    expect((await call("GET", "/v1/changes?after=0", "at-stolen")).status).toBe(401);
    const down: Verifier = async () => ({ ok: false, status: 503, reason: "down" });
    expect((await service(down).call("GET", "/v1/changes?after=0", "at-ana")).status).toBe(503);
  });

  test("the later edit wins per field, and a delete beats a later edit", () => {
    const a = mergeFields(
      {},
      { title: { v: "A", hlc: hlc(1) }, deleted: { v: false, hlc: hlc(1) } },
    );
    const renamed = mergeFields(a.fields, { title: { v: "B", hlc: hlc(3, "dev2") } });
    const older = mergeFields(renamed.fields, { title: { v: "C", hlc: hlc(2) } });
    expect(older.fields.title?.v).toBe("B");
    expect(older.changed).toBe(false);
    const deleted = mergeFields(older.fields, { deleted: { v: true, hlc: hlc(4) } });
    const undelete = mergeFields(deleted.fields, { deleted: { v: false, hlc: hlc(9, "dev2") } });
    expect(undelete.fields.deleted?.v).toBe(true);
  });

  test("water logs accept the sticky deleted tombstone field", async () => {
    const { call } = service();
    const pushed = await call("POST", "/v1/push", "at-ana", {
      ops: [
        {
          opId: "op-w1",
          kind: "water",
          id: "w1",
          fields: {
            core: { v: { at: 1_000, kind: "drank" }, hlc: hlc(1_000) },
            deleted: { v: true, hlc: hlc(1_001) },
          },
        },
      ],
    });
    expect(pushed.status).toBe(200);
    const page = await (await call("GET", "/v1/changes?after=0", "at-ana")).json();
    expect(page.records).toHaveLength(1);
    expect(page.records[0].kind).toBe("water");
    expect(page.records[0].fields.core.v).toEqual({ at: 1_000, kind: "drank" });
    expect(page.records[0].fields.deleted.v).toBe(true);
  });

  test("a to-do's archive and later restore sync as one last-writer-wins field", async () => {
    const { call } = service();
    await call("POST", "/v1/push", "at-ana", { ops: [taskOp("op-1", "t1", "Old plan", 1_000)] });
    const archive = {
      opId: "op-2",
      kind: "task",
      id: "t1",
      fields: { archived_at: { v: 5_000, hlc: hlc(5_000) } },
    };
    expect((await call("POST", "/v1/push", "at-ana", { ops: [archive] })).status).toBe(200);
    const restore = {
      opId: "op-3",
      kind: "task",
      id: "t1",
      fields: { archived_at: { v: null, hlc: hlc(6_000, "dev2") } },
    };
    expect((await call("POST", "/v1/push", "at-ana", { ops: [restore] })).status).toBe(200);
    const page = await (await call("GET", "/v1/changes?after=0", "at-ana")).json();
    expect(page.records).toHaveLength(1);
    expect(page.records[0].fields.archived_at).toEqual({ v: null, hlc: hlc(6_000, "dev2") });
    expect(page.records[0].fields.title.v).toBe("Old plan");
  });

  test("pages follow the cursor without gaps or repeats", async () => {
    const { call } = service();
    const ops = Array.from({ length: 5 }, (_, i) =>
      taskOp(`op-${i}`, `t${i}`, `Task ${i}`, 1_000 + i),
    );
    await call("POST", "/v1/push", "at-ana", { ops });
    const seen: string[] = [];
    let after = 0;
    for (;;) {
      const page = await (await call("GET", `/v1/changes?after=${after}&limit=2`, "at-ana")).json();
      seen.push(...page.records.map((r: { id: string }) => r.id));
      after = page.cursor;
      if (!page.more) break;
    }
    expect(seen).toEqual(["t0", "t1", "t2", "t3", "t4"]);
  });

  test("a session's link and category are stored, and a field outside the allow-list is refused", async () => {
    const { call } = service();
    const session = {
      opId: "op-1",
      kind: "session",
      id: "s1",
      fields: {
        core: { v: { outcome: "completed" }, hlc: hlc(1_000) },
        extra_min: { v: 7, hlc: hlc(1_001) },
        link: { v: "t1", hlc: hlc(1_002) },
        category: { v: "Study", hlc: hlc(1_003) },
      },
    };
    const pushed = await (await call("POST", "/v1/push", "at-ana", { ops: [session] })).json();
    expect(pushed.acked).toEqual(["op-1"]);
    const page = await (await call("GET", "/v1/changes?after=0", "at-ana")).json();
    expect(page.records[0].fields.link.v).toBe("t1");
    expect(page.records[0].fields.category.v).toBe("Study");
    const outside = [
      { ...session, opId: "op-2", fields: { secret: { v: "x", hlc: hlc(2_000) } } },
      { opId: "op-3", kind: "task", id: "t9", fields: { link: { v: "t1", hlc: hlc(3_000) } } },
    ];
    for (const op of outside) {
      expect((await call("POST", "/v1/push", "at-ana", { ops: [op] })).status).toBe(400);
    }
    const after = await (await call("GET", "/v1/changes?after=0", "at-ana")).json();
    expect(after.records).toHaveLength(1);
  });

  test("malformed operations are refused and change nothing", async () => {
    const { call } = service();
    const bad = [
      { ...taskOp("op-1", "t1", "x", 1), kind: "meeting" },
      { ...taskOp("op-2", "../etc", "x", 1) },
      { opId: "op-3", kind: "task", id: "t3", fields: { owner: { v: "user_ben", hlc: hlc(1) } } },
      { opId: "op-4", kind: "task", id: "t4", fields: { title: { v: "x", hlc: "tomorrow" } } },
    ];
    for (const op of bad) {
      expect((await call("POST", "/v1/push", "at-ana", { ops: [op] })).status).toBe(400);
    }
    const page = await (await call("GET", "/v1/changes?after=0", "at-ana")).json();
    expect(page.records).toEqual([]);
  });
});

describe("Clerk verifier", () => {
  const backend = (reply: Response | Error) =>
    (async () => {
      if (reply instanceof Error) throw reply;
      return reply.clone();
    }) as unknown as typeof fetch;

  test("accepts a live token and names its user", async () => {
    const verify = clerkVerifier({
      apiUrl: "https://api.clerk.test/v1",
      secretKey: "sk",
      fetch: backend(Response.json({ subject: "user_ana", revoked: false, expired: false })),
    });
    expect(await verify("at")).toEqual({ ok: true, accountId: "user_ana" });
  });

  test("a token for another OAuth client cannot access this app's records", async () => {
    const verify = clerkVerifier({
      apiUrl: "https://api.clerk.test/v1",
      secretKey: "fixture",
      clientId: "desktop",
      fetch: backend(
        Response.json({ subject: "user_ana", client_id: "other", revoked: false, expired: false }),
      ),
    });
    expect(await verify("at")).toMatchObject({ ok: false, status: 401 });
  });

  test("a revoked token is refused, and an unreachable Clerk is not mistaken for revocation", async () => {
    const revoked = clerkVerifier({
      apiUrl: "https://api.clerk.test/v1",
      secretKey: "sk",
      fetch: backend(Response.json({ subject: "user_ana", revoked: true })),
    });
    expect((await revoked("at")).ok).toBe(false);
    const down = clerkVerifier({
      apiUrl: "https://api.clerk.test/v1",
      secretKey: "sk",
      fetch: backend(new Error("offline")),
    });
    expect(await down("at")).toMatchObject({ ok: false, status: 503 });
  });
});
