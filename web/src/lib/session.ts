"use client";

import { useCallback, useEffect, useState } from "react";

import { getJson, postJson, RPC_URL } from "./rpc";

const TOKEN_KEY = "nocturne.session.token";
const ADDRESS_KEY = "nocturne.session.address";

export type Session = {
  address: string;
  expiresAt: number;
};

export type SessionState = {
  session: Session | null;
  busy: boolean;
  error: string | null;
};

/**
 * The unlock flow. A phrase is stretched on the local node into a key, the node
 * hands back a short lived token, and the tab only ever holds the token.
 */
export function useSession() {
  const [session, setSession] = useState<Session | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const token = window.localStorage.getItem(TOKEN_KEY);
    if (!token) return;
    let cancelled = false;
    (async () => {
      const who = await fetch(`${RPC_URL}/v1/auth/session`, {
        headers: { authorization: `Bearer ${token}` },
        cache: "no-store",
      })
        .then((response) => (response.ok ? response.json() : null))
        .catch(() => null);
      if (cancelled) return;
      if (who?.address) {
        setSession({ address: who.address, expiresAt: who.expires_at });
      } else {
        window.localStorage.removeItem(TOKEN_KEY);
        window.localStorage.removeItem(ADDRESS_KEY);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const unlock = useCallback(async (phrase: string, account: string) => {
    setBusy(true);
    setError(null);
    const result = await postJson<{
      token: string;
      address: string;
      expires_at: number;
    }>("/v1/auth/unlock", { phrase, account: account || "default" });
    setBusy(false);
    if (!result?.token) {
      setError("The local node did not accept that phrase.");
      return false;
    }
    window.localStorage.setItem(TOKEN_KEY, result.token);
    window.localStorage.setItem(ADDRESS_KEY, result.address);
    setSession({ address: result.address, expiresAt: result.expires_at });
    return true;
  }, []);

  const lock = useCallback(async () => {
    const token = window.localStorage.getItem(TOKEN_KEY);
    if (token) {
      await fetch(`${RPC_URL}/v1/auth/lock`, {
        method: "POST",
        headers: { authorization: `Bearer ${token}` },
      }).catch(() => null);
    }
    window.localStorage.removeItem(TOKEN_KEY);
    window.localStorage.removeItem(ADDRESS_KEY);
    setSession(null);
  }, []);

  return { session, busy, error, unlock, lock };
}

export function sessionToken(): string | null {
  if (typeof window === "undefined") return null;
  return window.localStorage.getItem(TOKEN_KEY);
}

/** Post a transaction as the unlocked account. */
export async function postAsSession<T>(
  path: string,
  body: unknown,
): Promise<T | null> {
  const token = sessionToken();
  if (!token) return null;
  try {
    const response = await fetch(`${RPC_URL}${path}`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        authorization: `Bearer ${token}`,
      },
      body: JSON.stringify(body),
    });
    if (!response.ok) return null;
    return (await response.json()) as T;
  } catch {
    return null;
  }
}

export function useEarnings(address: string | null, refreshMs = 4000) {
  const [earnings, setEarnings] = useState<import("./types").Earnings | null>(null);
  useEffect(() => {
    if (!address) {
      setEarnings(null);
      return;
    }
    let cancelled = false;
    const load = async () => {
      try {
        const next = await getJson<import("./types").Earnings>(
          `/v1/earnings/${address}`,
        );
        if (!cancelled) setEarnings(next);
      } catch {
        if (!cancelled) setEarnings(null);
      }
    };
    load();
    const timer = setInterval(load, refreshMs);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [address, refreshMs]);
  return earnings;
}

export type Market = {
  clearing_price_per_mb: number;
  floor_price_per_mb: number;
  demand_mb: number;
  supply_mb: number;
  bids: number;
  epoch: number;
  utilisation_pct: number;
};

export function useMarket(refreshMs = 4000) {
  const [market, setMarket] = useState<Market | null>(null);
  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      const next = await getJson<Market>("/v1/market");
      if (!cancelled && next) setMarket(next);
    };
    load();
    const timer = setInterval(load, refreshMs);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [refreshMs]);
  return market;
}
