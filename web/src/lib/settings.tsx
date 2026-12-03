"use client";

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
} from "react";

export type Protocol = "nocturne/1" | "socks5" | "http";

export type Settings = {
  killSwitch: boolean;
  autoConnect: boolean;
  autoConnectUntrusted: boolean;
  protocol: Protocol;
  dns: "relay" | "system" | "custom";
  dnsCustom: string;
  ipv6: boolean;
  lanAccess: boolean;
  obfuscation: boolean;
  splitTunnel: string[];
  relayWhenDisconnected: boolean;
  relayBandwidthMbps: number;
  allowDirectPeers: boolean;
  relayRegion: string;
  autoClaim: boolean;
  autoClaimThreshold: number;
  boostAmount: number;
  reducedMotion: boolean;
};

export const DEFAULTS: Settings = {
  killSwitch: true,
  autoConnect: false,
  autoConnectUntrusted: false,
  protocol: "nocturne/1",
  dns: "relay",
  dnsCustom: "",
  ipv6: false,
  lanAccess: true,
  obfuscation: false,
  splitTunnel: [],
  relayWhenDisconnected: true,
  relayBandwidthMbps: 25,
  allowDirectPeers: true,
  relayRegion: "auto",
  autoClaim: true,
  autoClaimThreshold: 25,
  boostAmount: 100,
  reducedMotion: false,
};

const KEY = "nocturne.settings";

type SettingsApi = {
  settings: Settings;
  update: (patch: Partial<Settings>) => void;
  reset: () => void;
};

const SettingsContext = createContext<SettingsApi | null>(null);

function read(): Settings {
  try {
    const raw = window.localStorage.getItem(KEY);
    if (!raw) return DEFAULTS;
    return { ...DEFAULTS, ...(JSON.parse(raw) as Partial<Settings>) };
  } catch {
    return DEFAULTS;
  }
}

export function SettingsProvider({ children }: { children: React.ReactNode }) {
  const [settings, setSettings] = useState<Settings>(DEFAULTS);

  useEffect(() => {
    setSettings(read());
  }, []);

  const update = useCallback((patch: Partial<Settings>) => {
    setSettings((current) => {
      const next = { ...current, ...patch };
      window.localStorage.setItem(KEY, JSON.stringify(next));
      return next;
    });
  }, []);

  const reset = useCallback(() => {
    window.localStorage.setItem(KEY, JSON.stringify(DEFAULTS));
    setSettings(DEFAULTS);
  }, []);

  const value = useMemo<SettingsApi>(
    () => ({ settings, update, reset }),
    [settings, update, reset]
  );

  return (
    <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>
  );
}

export function useSettings(): SettingsApi {
  const context = useContext(SettingsContext);
  if (!context) {
    throw new Error("useSettings must be used inside SettingsProvider");
  }
  return context;
}
