/** A minimal W3C WebDriver client for tauri-driver, enough for the real-flow check. */
const ELEMENT = "element-6066-11e4-a52e-4f735466cecf";

export interface Session {
  id: string;
  base: string;
}

async function call<T>(base: string, method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(`${base}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(60_000),
  });
  const json = (await res.json()) as { value: T & { error?: string; message?: string } };
  if (!res.ok) throw new Error(`${method} ${path}: ${json.value?.error} ${json.value?.message}`);
  return json.value;
}

export async function connect(base: string, application: string): Promise<Session> {
  const value = await call<{ sessionId: string }>(base, "POST", "/session", {
    capabilities: { alwaysMatch: { "tauri:options": { application } } },
  });
  return { id: value.sessionId, base };
}

export const close = (s: Session) =>
  call(s.base, "DELETE", `/session/${s.id}`).catch(() => undefined);

const sp = (s: Session, path: string) => `/session/${s.id}${path}`;

export async function find(s: Session, css: string): Promise<string> {
  const v = await call<Record<string, string>>(s.base, "POST", sp(s, "/element"), {
    using: "css selector",
    value: css,
  });
  const id = v[ELEMENT];
  if (!id) throw new Error(`no element for ${css}`);
  return id;
}

export async function findAll(s: Session, css: string): Promise<string[]> {
  const v = await call<Record<string, string>[]>(s.base, "POST", sp(s, "/elements"), {
    using: "css selector",
    value: css,
  });
  return v.map((e) => e[ELEMENT] as string);
}

export const click = async (s: Session, css: string) =>
  call(s.base, "POST", sp(s, `/element/${await find(s, css)}/click`), {});

export const text = async (s: Session, css: string) =>
  call<string>(s.base, "GET", sp(s, `/element/${await find(s, css)}/text`));

export const type = async (s: Session, css: string, value: string) =>
  call(s.base, "POST", sp(s, `/element/${await find(s, css)}/value`), { text: value });

export const clear = async (s: Session, css: string) =>
  call(s.base, "POST", sp(s, `/element/${await find(s, css)}/clear`), {});

export const exec = <T>(s: Session, script: string, args: unknown[] = []) =>
  call<T>(s.base, "POST", sp(s, "/execute/sync"), { script, args });

export const execAsync = <T>(s: Session, script: string, args: unknown[] = []) =>
  call<T>(s.base, "POST", sp(s, "/execute/async"), { script, args });

export async function keys(s: Session, ...values: string[]) {
  const actions = values.flatMap((v) => [
    { type: "keyDown", value: v },
    { type: "keyUp", value: v },
  ]);
  await call(s.base, "POST", sp(s, "/actions"), {
    actions: [{ type: "key", id: "kb", actions }],
  });
  await call(s.base, "DELETE", sp(s, "/actions"));
}

export async function screenshot(s: Session): Promise<Uint8Array> {
  const b64 = await call<string>(s.base, "GET", sp(s, "/screenshot"));
  return Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
}

export const KEY = { Escape: "\uE00C", Space: " ", Enter: "\uE007", Tab: "\uE004" };

export const windowHandles = (s: Session) =>
  call<string[]>(s.base, "GET", sp(s, "/window/handles"));

export const currentWindow = (s: Session) => call<string>(s.base, "GET", sp(s, "/window"));

export const switchTo = (s: Session, handle: string) =>
  call(s.base, "POST", sp(s, "/window"), { handle });

export const setWindowSize = (s: Session, width: number, height: number) =>
  call(s.base, "POST", sp(s, "/window/rect"), { width, height });
