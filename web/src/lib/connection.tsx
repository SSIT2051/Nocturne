"use client";

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ConnectionState, Sample, SessionStats } from "./types";

type TauriInternals = {
  invoke?: (command: string, args?: Record<string, unknown>) => Promise<unknown>;
};

type Telemetry = {
  running: boolean;
  address?: string | null;
  socks?: string;
  bytesUp: number;
  bytesDown: number;
  sessions: number;
  startedAt: number;
  lastReceiptAt: number;
};

type ConnectionApi = {
  state: ConnectionState;
  stats: SessionStats;
  samples: Sample[];
  isDesktop: boolean;
  preferredRelay: string | null;
  connect: () => Promise<void>;
  disconnect: () => Promise<void>;
  setPreferredRelay: (relay: string) => void;
};

const ZERO: SessionStats = {
  down: 0,
  up: 0,
  latency: 0,
  uptime: 0,
  totalDown: 0,
  totalUp: 0,
};

function seededSamples(): Sample[] {
  return Array.from({ length: 64 }, (_, index) => ({
    t: index,
    down: 0,
    up: 0,
  }));
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

const ConnectionContext = createContext<ConnectionApi | null>(null);

function tauri(): TauriInternals | null {
  if (typeof window === "undefined") return null;
  return (window as unknown as { __TAURI_INTERNALS__?: TauriInternals })
    .__TAURI_INTERNALS__ ?? null;
}

export function ConnectionProvider({ children }: { children: React.ReactNode }) {
  const [state, setState] = useState<ConnectionState>("disconnected");
  const [stats, setStats] = useState<SessionStats>(ZERO);
  const [samples, setSamples] = useState<Sample[]>(seededSamples);
  const [isDesktop, setIsDesktop] = useState(false);
  const [preferredRelay, setPreferredRelayState] = useState<string | null>(null);
  const statsRef = useRef<SessionStats>(ZERO);
  const lastTelemetry = useRef<{
    up: number;
    down: number;
    at: number;
  } | null>(null);

  useEffect(() => {
    setIsDesktop(tauri() !== null);
    const stored = window.localStorage.getItem("nocturne.relay");
    if (stored) setPreferredRelayState(stored);
  }, []);

  useEffect(() => {
    if (state !== "connected") return;
    const bridge = tauri();

    if (bridge?.invoke) {
      const invoke = bridge.invoke;
      let cancelled = false;
      const poll = async () => {
        let telemetry: Telemetry | null = null;
        try {
          telemetry = (await invoke("tunnel_status")) as Telemetry;
        } catch {
          return;
        }
        if (cancelled || !telemetry) return;
        const now = Date.now();
        const previous = lastTelemetry.current;
        const elapsed = previous ? Math.max(1, (now - previous.at) / 1000) : 1;
        const down = previous
          ? Math.max(0, (telemetry.bytesDown - previous.down) / elapsed)
          : 0;
        const up = previous
          ? Math.max(0, (telemetry.bytesUp - previous.up) / elapsed)
          : 0;
        lastTelemetry.current = {
          up: telemetry.bytesUp,
          down: telemetry.bytesDown,
          at: now,
        };
        const next: SessionStats = {
          down,
          up,
          latency: 0,
          uptime: telemetry.startedAt
            ? Math.max(0, Math.floor(now / 1000) - telemetry.startedAt)
            : 0,
          totalDown: telemetry.bytesDown,
          totalUp: telemetry.bytesUp,
        };
        statsRef.current = next;
        setStats(next);
        setSamples((current) => [
          ...current.slice(-63),
          { t: now, down, up },
        ]);
        if (!telemetry.running) setState("disconnected");
      };
      poll();
      const timer = setInterval(poll, 1000);
      return () => {
        cancelled = true;
        clearInterval(timer);
      };
    }

    // Browser preview: no desktop agent can open a TCP tunnel, so show a
    // clearly labelled sample instead of pretending these are real bytes.
    const timer = setInterval(() => {
      const previous = statsRef.current;
      const next: SessionStats = {
        down: clamp(previous.down * 0.82 + Math.random() * 780_000, 90_000, 2_600_000),
        up: clamp(previous.up * 0.82 + Math.random() * 210_000, 24_000, 640_000),
        latency: Math.round(clamp(previous.latency + (Math.random() - 0.5) * 5, 11, 88)),
        uptime: previous.uptime + 1,
        totalDown: previous.totalDown + previous.down,
        totalUp: previous.totalUp + previous.up,
      };
      statsRef.current = next;
      setStats(next);
      setSamples((current) => [
        ...current.slice(-63),
        { t: Date.now(), down: next.down, up: next.up },
      ]);
    }, 1000);
    return () => clearInterval(timer);
  }, [state]);

  const connect = useCallback(async () => {
    if (state !== "disconnected") return;
    setState("connecting");
    const bridge = tauri();
    if (bridge?.invoke) {
      try {
        await bridge.invoke("start_tunnel", {
          relay: preferredRelay ?? undefined,
        });
        lastTelemetry.current = null;
        statsRef.current = { ...ZERO };
        setStats(statsRef.current);
        setState("connected");
      } catch {
        setState("disconnected");
      }
      return;
    }
    // Preview mode: there is no local agent to open a tunnel.
    setTimeout(() => {
      statsRef.current = { ...ZERO, latency: 24 };
      setStats(statsRef.current);
      setState("connected");
    }, 850);
  }, [state, preferredRelay]);

  const disconnect = useCallback(async () => {
    if (state === "disconnected") return;
    const bridge = tauri();
    try {
      if (bridge?.invoke) await bridge.invoke("stop_tunnel");
    } catch {
      // ignore bridge errors on shutdown
    }
    lastTelemetry.current = null;
    statsRef.current = ZERO;
    setStats(ZERO);
    setState("disconnected");
  }, [state]);

  const setPreferredRelay = useCallback((relay: string) => {
    setPreferredRelayState(relay);
    window.localStorage.setItem("nocturne.relay", relay);
  }, []);

  const value = useMemo<ConnectionApi>(
    () => ({
      state,
      stats,
      samples,
      isDesktop,
      preferredRelay,
      connect,
      disconnect,
      setPreferredRelay,
    }),
    [state, stats, samples, isDesktop, preferredRelay, connect, disconnect, setPreferredRelay]
  );

  return (
    <ConnectionContext.Provider value={value}>
      {children}
    </ConnectionContext.Provider>
  );
}

export function useConnection(): ConnectionApi {
  const context = useContext(ConnectionContext);
  if (!context) {
    throw new Error("useConnection must be used inside ConnectionProvider");
  }
  return context;
}
