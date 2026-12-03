"use client";

import { useEffect, useState } from "react";
import { DEMO_NOW, demoBlocks, demoRelays, demoStatus } from "./demo";
import { getJson } from "./rpc";
import type { Block, Relay, Status } from "./types";

type Snapshot = {
  status: Status;
  relays: Relay[];
  blocks: Block[];
  live: boolean;
};

/**
 * Poll the local node. When it is unreachable the interface falls back to
 * deterministic sample data so the product can be previewed without a daemon.
 */
export function useNocturne(): Snapshot {
  const [tick, setTick] = useState(0);
  const [live, setLive] = useState(false);
  const [remote, setRemote] = useState<Snapshot | null>(null);
  const [now, setNow] = useState(DEMO_NOW);

  useEffect(() => {
    setNow(Math.floor(Date.now() / 1000));
    const timer = setInterval(() => setNow(Math.floor(Date.now() / 1000)), 5000);
    return () => clearInterval(timer);
  }, []);

  useEffect(() => {
    let cancelled = false;

    const load = async () => {
      const [status, relays, blocks] = await Promise.all([
        getJson<Status>("/v1/status"),
        getJson<Relay[]>("/v1/relays"),
        getJson<Block[]>("/v1/blocks"),
      ]);
      if (cancelled) return;
      if (status && relays && blocks) {
        setRemote({ status, relays, blocks, live: true });
        setLive(true);
      } else {
        setLive(false);
        setTick((value) => value + 1);
      }
    };

    load();
    const timer = setInterval(load, 3000);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, []);

  if (live && remote) return remote;

  return {
    status: demoStatus(tick),
    relays: demoRelays(),
    blocks: demoBlocks(tick, now),
    live: false,
  };
}
