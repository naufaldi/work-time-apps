import { InvalidOp, MAX_OPS } from "./protocol";
import type { SyncStore } from "./store";
import type { Verifier } from "./verify";

type Awaitable<T> = T | Promise<T>;
type Storage = {
  [K in "accountInfo" | "deleteAccount" | "pushAt"]: (
    ...args: Parameters<SyncStore[K]>
  ) => Awaitable<ReturnType<SyncStore[K]>>;
} & {
  page(
    account: string,
    after: number,
    limit: number,
  ): Awaitable<ReturnType<SyncStore["changes"]> & { epoch: number }>;
};

const MAX_BODY_BYTES = 4 * 1024 * 1024;
const MAX_PAGE = 500;

const json = (body: unknown, status = 200) =>
  Response.json(body, { status, headers: { "cache-control": "no-store" } });

export function createHandler(store: Storage, verify: Verifier) {
  return async (req: Request): Promise<Response> => {
    const url = new URL(req.url);
    if (url.pathname === "/v1/health") return json({ ok: true });
    const route = `${req.method} ${url.pathname}`;
    if (
      route !== "POST /v1/push" &&
      route !== "GET /v1/changes" &&
      route !== "GET /v1/account" &&
      route !== "POST /v1/account/delete"
    ) {
      return json({ error: "not found" }, 404);
    }
    const header = req.headers.get("authorization") ?? "";
    const token = header.startsWith("Bearer ") ? header.slice(7).trim() : "";
    if (!token) return json({ error: "unauthorized" }, 401);
    const verdict = await verify(token);
    if (!verdict.ok) {
      return json(
        { error: verdict.status === 401 ? "unauthorized" : "unavailable" },
        verdict.status,
      );
    }
    const account = verdict.accountId;
    const gone = (epoch: number) => json({ error: "account deleted", epoch }, 410);

    if (route === "GET /v1/changes") {
      const sent = url.searchParams.get("epoch");
      const epoch = sent === null ? undefined : Number(sent);
      if (epoch !== undefined && !Number.isSafeInteger(epoch)) {
        return json({ error: "bad epoch" }, 400);
      }
      const after = Number(url.searchParams.get("after") ?? "0");
      const limit = Number(url.searchParams.get("limit") ?? "200");
      if (!Number.isSafeInteger(after) || after < 0 || !Number.isSafeInteger(limit) || limit < 1) {
        return json({ error: "bad cursor" }, 400);
      }
      const page = await store.page(account, after, Math.min(limit, MAX_PAGE));
      const current = page.epoch;
      if (epoch !== undefined && epoch !== current) return gone(current);
      return json(page);
    }

    if (route === "GET /v1/account") {
      return json(await store.accountInfo(account));
    }

    const length = Number(req.headers.get("content-length") ?? "0");
    if (length > MAX_BODY_BYTES) return json({ error: "too large" }, 413);
    const reader = req.body?.getReader();
    const decoder = new TextDecoder();
    let text = "";
    let size = 0;
    while (reader) {
      const { value, done } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > MAX_BODY_BYTES) {
        await reader.cancel();
        return json({ error: "too large" }, 413);
      }
      text += decoder.decode(value, { stream: true });
    }
    text += decoder.decode();
    let body: { ops?: unknown; epoch?: unknown; requestId?: unknown };
    try {
      body = JSON.parse(text) as { ops?: unknown; epoch?: unknown; requestId?: unknown };
    } catch {
      return json({ error: "not json" }, 400);
    }
    if (!body || typeof body !== "object") return json({ error: "bad body" }, 400);
    if (body.epoch !== undefined && !Number.isSafeInteger(body.epoch)) {
      return json({ error: "bad epoch" }, 400);
    }
    const epoch = body.epoch as number | undefined;

    if (route === "POST /v1/account/delete") {
      if (typeof body.requestId !== "string" || !/^[A-Za-z0-9_-]{1,64}$/.test(body.requestId)) {
        return json({ error: "bad request id" }, 400);
      }
      // A deletion must name the generation it was confirmed against: without it a delayed
      // retry from an old computer could erase work uploaded after a later deletion.
      if (epoch === undefined) return json({ error: "epoch required" }, 400);
      const done = await store.deleteAccount(account, body.requestId, epoch);
      return done.ok ? json({ deleted: true, epoch: done.epoch }) : gone(done.epoch);
    }

    if (!Array.isArray(body.ops) || body.ops.length > MAX_OPS) {
      return json({ error: "bad ops" }, 400);
    }
    try {
      const pushed = await store.pushAt(account, epoch, body.ops);
      return pushed.ok ? json({ acked: pushed.acked, epoch: pushed.epoch }) : gone(pushed.epoch);
    } catch (e) {
      if (e instanceof InvalidOp) return json({ error: e.message }, 400);
      throw e;
    }
  };
}
