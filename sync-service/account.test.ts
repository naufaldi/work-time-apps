import { describe, expect, test } from "bun:test";
import { createHandler } from "./server";
import { SyncStore } from "./store";
import type { Verifier } from "./verify";

const hlc = (ms: number) => `${String(ms).padStart(13, "0")}-0000-dev1`;
const taskOp = (opId: string, id: string, title: string, at: number) => ({
  opId,
  kind: "task",
  id,
  fields: { title: { v: title, hlc: hlc(at) }, created_at: { v: at, hlc: hlc(at) } },
});

const tokens: Record<string, string> = { "at-ana": "user_ana", "at-ben": "user_ben" };
const verify: Verifier = async (t) =>
  t in tokens
    ? { ok: true, accountId: tokens[t] as string }
    : { ok: false, status: 401, reason: "no" };

function service() {
  const store = new SyncStore();
  const handle = createHandler(store, verify);
  const call = async (method: string, path: string, token?: string, body?: unknown) => {
    const res = await handle(
      new Request(`http://sync.test${path}`, {
        method,
        headers: token ? { authorization: `Bearer ${token}` } : {},
        body: body === undefined ? undefined : JSON.stringify(body),
      }),
    );
    return { status: res.status, body: (await res.json()) as Record<string, unknown> };
  };
  return { store, call };
}

describe("account deletion", () => {
  test("removes only the signed-in account's records and op ids", async () => {
    const { store, call } = service();
    await call("POST", "/v1/push", "at-ana", { ops: [taskOp("op-1", "t1", "Ana's plan", 1)] });
    await call("POST", "/v1/push", "at-ben", { ops: [taskOp("op-1", "t1", "Ben's plan", 1)] });
    const del = await call("POST", "/v1/account/delete", "at-ana", { epoch: 0, requestId: "rq-1" });
    expect(del.status).toBe(200);
    expect(del.body).toEqual({ deleted: true, epoch: 1 });
    const rows = store.db
      .query<{ n: number }, [string]>(
        "SELECT (SELECT COUNT(*) FROM records WHERE account_id = ?1) + (SELECT COUNT(*) FROM ops WHERE account_id = ?1) AS n",
      )
      .get("user_ana");
    expect(rows?.n).toBe(0);
    const ben = await call("GET", "/v1/changes?after=0", "at-ben");
    expect((ben.body.records as { fields: { title: { v: string } } }[])[0]?.fields.title.v).toBe(
      "Ben's plan",
    );
  });

  test("a retried delete with the same request id succeeds once, without a second bump", async () => {
    const { call } = service();
    const first = await call("POST", "/v1/account/delete", "at-ana", {
      epoch: 0,
      requestId: "rq-1",
    });
    const again = await call("POST", "/v1/account/delete", "at-ana", {
      epoch: 0,
      requestId: "rq-1",
    });
    expect(first.body).toEqual({ deleted: true, epoch: 1 });
    expect(again.status).toBe(200);
    expect(again.body).toEqual({ deleted: true, epoch: 1 });
  });

  test("a computer still on the old epoch can't upload or read after the delete", async () => {
    const { call } = service();
    await call("POST", "/v1/push", "at-ana", {
      epoch: 0,
      ops: [taskOp("op-1", "t1", "Ana's plan", 1)],
    });
    await call("POST", "/v1/account/delete", "at-ana", { epoch: 0, requestId: "rq-1" });
    const replay = await call("POST", "/v1/push", "at-ana", {
      epoch: 0,
      ops: [taskOp("op-1", "t1", "Ana's plan", 1), taskOp("op-2", "t2", "Offline work", 2)],
    });
    expect(replay.status).toBe(410);
    expect(replay.body.error).toBe("account deleted");
    expect((await call("GET", "/v1/changes?after=0&epoch=0", "at-ana")).status).toBe(410);
    const fresh = await call("GET", "/v1/changes?after=0&epoch=1", "at-ana");
    expect(fresh.status).toBe(200);
    expect(fresh.body.records).toEqual([]);
    expect(fresh.body.epoch).toBe(1);
  });

  // NAU-154 round 1 (H1): the old expectation here ("a never-synced computer learns the current
  // epoch from its first reply") was proved unsafe by the verifier: a replayed epochless push
  // resurrected deleted data. The epoch is now bound from GET /v1/account before any upload, and
  // an epochless push is refused once the account has ever been deleted.
  test("a computer that never synced is refused once the account was deleted", async () => {
    const { call } = service();
    await call("POST", "/v1/account/delete", "at-ana", { epoch: 0, requestId: "rq-1" });
    const push = await call("POST", "/v1/push", "at-ana", {
      ops: [taskOp("op-9", "t9", "After delete", 9)],
    });
    expect(push.status).toBe(410);
    expect(push.body.epoch).toBe(1);
    const bound = await call("POST", "/v1/push", "at-ana", {
      epoch: 1,
      ops: [taskOp("op-9", "t9", "After delete", 9)],
    });
    expect(bound.status).toBe(200);
    expect(bound.body.epoch).toBe(1);
  });

  test("a first push whose reply was lost can't be replayed after the account was deleted", async () => {
    const { store, call } = service();
    const op = taskOp("op-a", "t1", "Written before the delete", 1);
    const first = await call("POST", "/v1/push", "at-ana", { ops: [op] });
    expect(first.status).toBe(200);
    await call("POST", "/v1/account/delete", "at-ana", { epoch: 0, requestId: "rq-1" });

    const replay = await call("POST", "/v1/push", "at-ana", { ops: [op] });
    expect(replay.status).toBe(410);
    expect(replay.body).toEqual({ error: "account deleted", epoch: 1 });
    const left = store.db
      .query<{ n: number }, [string]>(
        "SELECT (SELECT COUNT(*) FROM records WHERE account_id = ?1) + (SELECT COUNT(*) FROM ops WHERE account_id = ?1) AS n",
      )
      .get("user_ana");
    expect(left?.n).toBe(0);
  });

  test("the account route tells a computer the epoch and when the account was last deleted", async () => {
    const { call } = service();
    expect((await call("GET", "/v1/account")).status).toBe(401);
    const fresh = await call("GET", "/v1/account", "at-ana");
    expect(fresh.status).toBe(200);
    expect(fresh.body).toEqual({ epoch: 0, deletedAt: null });

    await call("POST", "/v1/account/delete", "at-ana", { epoch: 0, requestId: "rq-1" });
    const after = await call("GET", "/v1/account", "at-ana");
    expect(after.status).toBe(200);
    expect(after.body.epoch).toBe(1);
    expect(typeof after.body.deletedAt).toBe("number");
    expect((await call("GET", "/v1/account", "at-ben")).body).toEqual({
      epoch: 0,
      deletedAt: null,
    });
  });

  test("a delayed delete retry from an older epoch can't erase newer work", async () => {
    const { call } = service();
    expect(
      (await call("POST", "/v1/account/delete", "at-ana", { epoch: 0, requestId: "rq-1" })).body,
    ).toEqual({ deleted: true, epoch: 1 });
    expect(
      (await call("POST", "/v1/account/delete", "at-ana", { epoch: 1, requestId: "rq-2" })).body,
    ).toEqual({ deleted: true, epoch: 2 });
    const pushed = await call("POST", "/v1/push", "at-ana", {
      epoch: 2,
      ops: [taskOp("op-new", "t9", "Work after both deletes", 9)],
    });
    expect(pushed.status).toBe(200);

    const replay = await call("POST", "/v1/account/delete", "at-ana", {
      epoch: 0,
      requestId: "rq-1",
    });
    expect(replay.status).toBe(410);
    expect(replay.body).toEqual({ error: "account deleted", epoch: 2 });
    const changes = await call("GET", "/v1/changes?after=0&epoch=2", "at-ana");
    expect((changes.body.records as unknown[]).length).toBe(1);
    expect((await call("GET", "/v1/account", "at-ana")).body.epoch).toBe(2);
  });

  test("a delete without a bound epoch is refused", async () => {
    const { call } = service();
    const res = await call("POST", "/v1/account/delete", "at-ana", { requestId: "rq-1" });
    expect(res.status).toBe(400);
    expect((await call("GET", "/v1/account", "at-ana")).body).toEqual({
      epoch: 0,
      deletedAt: null,
    });
  });

  test("delete needs a valid token and a request id, and a stale epoch is refused", async () => {
    const { call } = service();
    expect((await call("POST", "/v1/account/delete", undefined, { requestId: "x" })).status).toBe(
      401,
    );
    expect((await call("POST", "/v1/account/delete", "at-ana", { epoch: 0 })).status).toBe(400);
    await call("POST", "/v1/account/delete", "at-ana", { epoch: 0, requestId: "rq-1" });
    expect(
      (await call("POST", "/v1/account/delete", "at-ana", { epoch: 0, requestId: "rq-2" })).status,
    ).toBe(410);
  });
});
