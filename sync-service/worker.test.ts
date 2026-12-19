import { expect, test } from "bun:test";
import { startFakeClerk } from "../e2e/fake-clerk";
import { localWorker } from "../e2e/local-worker";

test("D1 fences retries, concurrent edits and deletion by verified account", async () => {
  const clerk = startFakeClerk(0);
  const worker = await localWorker(clerk);
  try {
    const ana = clerk.mint({ sub: "user_ana", email: "" }).access_token;
    const ben = clerk.mint({ sub: "user_ben", email: "" }).access_token;
    const call = async (path: string, body?: unknown, token = ana) =>
      fetch(`${worker.url}v1/${path}`, {
        method: body ? "POST" : "GET",
        headers: { authorization: `Bearer ${token}` },
        body: JSON.stringify(body),
      });
    const op = (n: number, name: string, v: unknown) => ({
      opId: `upload-${n}`,
      kind: "task",
      id: "shared",
      fields: { [name]: { v, hlc: `171000000000${n}-0000-mac` } },
    });
    const initial = { accountId: "user_ben", ops: [op(1, "title", "draft")] };
    expect(
      (
        await call("push", {
          ops: [...initial.ops, { ...op(2, "title", "bad"), kind: "activity" }],
        })
      ).status,
    ).toBe(400);
    expect(
      (await call("push", { ops: [{ ...op(1, "core", { outcome: "running" }), kind: "session" }] }))
        .status,
    ).toBe(400);
    expect((await (await call("changes")).json()).records).toEqual([]);
    expect((await (await call("push", initial)).json()).acked).toEqual(["upload-1"]);
    const first = await (await call("changes")).json();
    await call("push", initial);
    expect(await (await call("changes")).json()).toEqual(first);
    expect((await (await call("changes", undefined, ben)).json()).records).toEqual([]);
    await call("push", initial, ben);
    await Promise.all(
      [
        op(4, "title", "final"),
        op(2, "title", "old"),
        op(3, "done_at", 100),
        op(5, "deleted", true),
        op(6, "deleted", false),
      ].map(async (edit) => {
        expect((await call("push", { ops: [edit] })).status).toBe(200);
      }),
    );
    const page = await (await call(`changes?after=${first.cursor}`)).json();
    expect(page.records).toMatchObject([
      { fields: { title: { v: "final" }, done_at: { v: 100 }, deleted: { v: true } } },
    ]);
    const del = { epoch: 0, requestId: "erase" };
    expect(await (await call("account/delete", del)).json()).toEqual({ deleted: true, epoch: 1 });
    expect((await call("push", initial)).status).toBe(410);
    expect((await call("changes?epoch=0")).status).toBe(410);
    expect((await (await call("changes")).json()).records).toEqual([]);
    await call("push", { ...initial, epoch: 1 });
    expect((await call("account/delete", del)).status).toBe(200);
    expect((await (await call("changes")).json()).records).toHaveLength(1);
    expect((await (await call("changes", undefined, ben)).json()).records).toHaveLength(1);
    const ops = Array.from({ length: 500 }, (_, i) => ({
      ...op(1, "title", "sample"),
      id: `task-${i}`,
      opId: `op-${i}`,
    }));
    expect((await (await call("push", { epoch: 1, ops })).json()).acked).toHaveLength(500);
    const start = await (await call("changes?limit=2")).json();
    expect(start.more).toBe(true);
    expect(start.records.map((r: { id: string }) => r.id)).toEqual(["shared", "task-0"]);
    const next = await (await call(`changes?after=${start.cursor}&limit=1`)).json();
    expect(next.records).toMatchObject([{ id: "task-1" }]);
    clerk.expire(ana);
    expect((await call("account")).status).toBe(401);
  } finally {
    await worker.close();
    clerk.stop();
  }
}, 30000);
