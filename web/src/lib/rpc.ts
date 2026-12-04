export const RPC_URL =
  process.env.NEXT_PUBLIC_RPC_URL ?? "http://127.0.0.1:8545";

/** Optional bearer token for mutating calls when the node is not loopback-only. */
function rpcToken(): string | null {
  const configured = process.env.NEXT_PUBLIC_RPC_TOKEN;
  if (configured) return configured;
  if (typeof window === "undefined") return null;
  return window.localStorage.getItem("nocturne.rpc.token");
}

/** Fetch JSON from the local node, returning null when it is unreachable. */
export async function getJson<T>(path: string, timeoutMs = 1200): Promise<T | null> {
  if (typeof window === "undefined") return null;
  try {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    const response = await fetch(`${RPC_URL}${path}`, {
      signal: controller.signal,
      cache: "no-store",
    });
    clearTimeout(timer);
    if (!response.ok) return null;
    return (await response.json()) as T;
  } catch {
    return null;
  }
}

export async function postJson<T>(path: string, body: unknown): Promise<T | null> {
  if (typeof window === "undefined") return null;
  try {
    const response = await fetch(`${RPC_URL}${path}`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        ...(rpcToken() ? { authorization: `Bearer ${rpcToken()}` } : {}),
      },
      body: JSON.stringify(body),
    });
    if (!response.ok) return null;
    return (await response.json()) as T;
  } catch {
    return null;
  }
}
