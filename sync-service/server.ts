/**
 * Work Time sync service (TRD §6.3): stores each account's synced records and hands them to
 * the account's other computers. It holds no tokens of its own; every request carries a Clerk
 * access token that is verified with Clerk before anything is read or written.
 */
import { InvalidOp, MAX_OPS, SyncStore } from "./store";
import { clerkVerifier, type Verifier } from "./verify";

const MAX_BODY_BYTES = 4 * 1024 * 1024;
const MAX_PAGE = 500;

const json = (body: unknown, status = 200) =>
  Response.json(body, { status, headers: { "cache-control": "no-store" } });

export function createHandler(store: SyncStore, verify: Verifier) {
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
      const current = store.epoch(account);
      if (epoch !== undefined && epoch !== current) return gone(current);
      return json({ ...store.changes(account, after, Math.min(limit, MAX_PAGE)), epoch: current });
    }

    if (route === "GET /v1/account") {
      return json(store.accountInfo(account));
    }

    const length = Number(req.headers.get("content-length") ?? "0");
    if (length > MAX_BODY_BYTES) return json({ error: "too large" }, 413);
    const text = await req.text();
    if (text.length > MAX_BODY_BYTES) return json({ error: "too large" }, 413);
    let body: { ops?: unknown; epoch?: unknown; requestId?: unknown };
    try {
      body = JSON.parse(text) as { ops?: unknown; epoch?: unknown; requestId?: unknown };
    } catch {
      return json({ error: "not json" }, 400);
    }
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
      const done = store.deleteAccount(account, body.requestId, epoch);
      return done.ok ? json({ deleted: true, epoch: done.epoch }) : gone(done.epoch);
    }

    if (!Array.isArray(body.ops) || body.ops.length > MAX_OPS) {
      return json({ error: "bad ops" }, 400);
    }
    try {
      const pushed = store.pushAt(account, epoch, body.ops);
      return pushed.ok ? json({ acked: pushed.acked, epoch: pushed.epoch }) : gone(pushed.epoch);
    } catch (e) {
      if (e instanceof InvalidOp) return json({ error: e.message }, 400);
      throw e;
    }
  };
}

function loopback(u: URL) {
  return u.hostname === "127.0.0.1" || u.hostname === "localhost" || u.hostname === "[::1]";
}

/** Starts the service from environment variables. CLERK_SECRET_KEY is required. */
export function startFromEnv(env = process.env) {
  const secretKey = env.CLERK_SECRET_KEY;
  if (!secretKey) throw new Error("CLERK_SECRET_KEY is required");
  const apiUrl = new URL(env.CLERK_API_URL ?? "https://api.clerk.com/v1");
  if (apiUrl.protocol !== "https:" && !(apiUrl.protocol === "http:" && loopback(apiUrl))) {
    throw new Error("CLERK_API_URL must use https");
  }
  const store = new SyncStore(env.SYNC_DB ?? ":memory:");
  const handler = createHandler(store, clerkVerifier({ apiUrl: apiUrl.toString(), secretKey }));
  const server = Bun.serve({
    hostname: env.SYNC_HOST ?? "127.0.0.1",
    port: Number(env.SYNC_PORT ?? "8787"),
    fetch: handler,
  });
  return { server, store };
}

if (import.meta.main) {
  const { server } = startFromEnv();
  console.log(`work-time sync service on ${server.url}`);
}
