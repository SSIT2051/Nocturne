"use client";

import { useMemo, useState } from "react";
import {
  ArrowUpDown,
  Check,
  Gauge,
  Globe2,
  Search,
  Server,
  ShieldCheck,
  Wallet,
} from "lucide-react";
import { MarketPanel } from "@/components/MarketPanel";
import { PageShell } from "@/components/PageShell";
import { StatCard } from "@/components/StatCard";
import { useConnection } from "@/lib/connection";
import { formatNoctCompact, formatNumber, shortAddress } from "@/lib/format";
import { useNocturne } from "@/lib/useNocturne";
import type { Relay } from "@/lib/types";

const REGIONS: Record<string, { city: string; code: string }> = {
  fra: { city: "Frankfurt", code: "DE" },
  ams: { city: "Amsterdam", code: "NL" },
  tyo: { city: "Tokyo", code: "JP" },
  sin: { city: "Singapore", code: "SG" },
  yyz: { city: "Toronto", code: "CA" },
  gru: { city: "São Paulo", code: "BR" },
  syd: { city: "Sydney", code: "AU" },
  kef: { city: "Reykjavík", code: "IS" },
  lon: { city: "London", code: "GB" },
  nyc: { city: "New York", code: "US" },
};

function describe(relay: Relay) {
  const prefix = relay.endpoint.slice(0, 3).toLowerCase();
  return REGIONS[prefix] ?? { city: relay.endpoint.split(":")[0], code: "NET" };
}

type Sort = "price" | "capacity" | "earned";

export default function NetworkPage() {
  const { relays, status } = useNocturne();
  const { preferredRelay, setPreferredRelay } = useConnection();
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<Sort>("price");

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const list = relays.filter((relay) => {
      if (!needle) return true;
      return (
        relay.endpoint.toLowerCase().includes(needle) ||
        relay.address.toLowerCase().includes(needle) ||
        describe(relay).city.toLowerCase().includes(needle)
      );
    });
    return [...list].sort((a, b) => {
      if (sort === "capacity") return b.capacity_mbps - a.capacity_mbps;
      if (sort === "earned") return b.earned - a.earned;
      return a.price_per_mb - b.price_per_mb;
    });
  }, [relays, query, sort]);

  const medianPrice = useMemo(() => {
    if (relays.length === 0) return 0;
    const prices = relays.map((relay) => relay.price_per_mb).sort((a, b) => a - b);
    return prices[Math.floor(prices.length / 2)];
  }, [relays]);

  const capacity = relays.reduce((total, relay) => total + relay.capacity_mbps, 0);

  return (
    <PageShell
      title="Relays"
      subtitle="Every relay is staked, priced and verifiable on chain."
    >
      <div className="grid grid-cols-2 gap-4 xl:grid-cols-4">
        <StatCard
          label="Online"
          value={formatNumber(relays.length)}
          hint={`${status.validators} validators`}
          icon={Server}
        />
        <StatCard
          label="Median price"
          value={`${medianPrice} / MB`}
          hint="base units of NOCT"
          icon={Wallet}
          accent="cyan"
        />
        <StatCard
          label="Aggregate capacity"
          value={`${(capacity / 1000).toFixed(1)} Gbps`}
          hint="advertised"
          icon={Gauge}
          accent="emerald"
        />
        <StatCard
          label="Registry"
          value="on chain"
          hint={`height ${formatNumber(status.height)}`}
          icon={ShieldCheck}
          accent="amber"
        />
      </div>

      <div className="mt-6 grid gap-4 lg:grid-cols-[1.1fr_0.9fr]">
        <MarketPanel relay={filtered[0]} />
        <div className="card p-5">
          <h2 className="text-[14px] font-semibold text-fg">How boosting works</h2>
          <ul className="mt-2 space-y-2 text-[12px] leading-relaxed text-fg/50">
            <li>
              Lock NOCT behind a relay and its selection weight rises, up to 4×. The
              lock is escrowed on chain for one epoch and returned automatically.
            </li>
            <li>
              Boosters earn 40% of the extra revenue the boost creates, paid from the
              relay&apos;s own receipts. A boost can never take more than half.
            </li>
            <li>
              Bids reserve capacity for the epoch. The chain clears them against
              advertised bandwidth, so the price moves with real demand.
            </li>
          </ul>
        </div>
      </div>

      <div className="mt-6 flex flex-wrap items-center gap-3">
        <div className="relative min-w-[220px] flex-1">
          <Search
            size={15}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-fg/30"
          />
          <input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search city, endpoint or address"
            className="w-full rounded-md border border-fg/[0.07] bg-fg/[0.02] py-2.5 pl-9 pr-3 text-[13px] text-fg placeholder:text-fg/25 focus:border-violet-400/40 focus:outline-none focus:ring-2 focus:ring-violet-500/20"
          />
        </div>
        <div className="flex items-center gap-1 rounded-md border border-fg/[0.07] bg-fg/[0.02] p-1">
          <ArrowUpDown size={13} className="ml-2 mr-1 text-fg/30" />
          {(
            [
              ["price", "Cheapest"],
              ["capacity", "Capacity"],
              ["earned", "Top earners"],
            ] as [Sort, string][]
          ).map(([value, label]) => (
            <button
              key={value}
              onClick={() => setSort(value)}
              className={`rounded-lg px-2.5 py-1.5 text-[11.5px] font-medium transition-colors ${
                sort === value
                  ? "bg-fg/[0.08] text-fg"
                  : "text-fg/40 hover:text-fg/70"
              }`}
            >
              {label}
            </button>
          ))}
        </div>
      </div>

      <div className="mt-5 grid gap-4 md:grid-cols-2 xl:grid-cols-3">
        {filtered.map((relay) => {
          const region = describe(relay);
          const active = preferredRelay === relay.endpoint;
          return (
            <div
              key={relay.address}
              className={`panel panel-hover p-5 ${
                active ? "border-violet-400/30 bg-violet-500/[0.06]" : ""
              }`}
            >
              <div className="flex items-start justify-between">
                <div className="flex items-center gap-3">
                  <span className="mono flex h-10 w-10 items-center justify-center rounded-md border border-fg/12 bg-fg/[0.04] text-[11px] font-semibold tracking-wider text-violet-400">
                    {region.code}
                  </span>
                  <div>
                    <div className="text-[14px] font-semibold text-fg">
                      {region.city}
                    </div>
                    <div className="mono text-[10.5px] text-fg/30">
                      {shortAddress(relay.address, 12, 6)}
                    </div>
                  </div>
                </div>
                {active && (
                  <span className="chip border-violet-400/25 bg-violet-500/10 text-violet-400">
                    <Check size={11} /> selected
                  </span>
                )}
              </div>

              <div className="mono mt-4 truncate rounded-lg border border-fg/[0.05] bg-black/25 px-2.5 py-1.5 text-[11px] text-fg/45">
                {relay.endpoint}
              </div>

              <div className="mt-4 grid grid-cols-3 gap-2 text-center">
                <div>
                  <div className="stat-label">Price</div>
                  <div className="mono mt-1 text-[13px] text-fg">
                    {relay.price_per_mb}
                  </div>
                </div>
                <div>
                  <div className="stat-label">Capacity</div>
                  <div className="mono mt-1 text-[13px] text-fg">
                    {relay.capacity_mbps} M
                  </div>
                </div>
                <div>
                  <div className="stat-label">Earned</div>
                  <div className="mono mt-1 text-[13px] text-fg">
                    {formatNoctCompact(relay.earned)}
                  </div>
                </div>
              </div>

              <div className="mt-4 h-1 overflow-hidden rounded-full bg-fg/[0.06]">
                <div
                  className="h-full rounded-full"
                  style={{
                    width: `${Math.min(100, (relay.capacity_mbps / 3200) * 100)}%`,
                  }}
                />
              </div>

              <button
                onClick={() => setPreferredRelay(relay.endpoint)}
                className={`mt-4 w-full ${active ? "btn-ghost" : "btn-primary"}`}
              >
                {active ? "Using this relay" : "Route through here"}
              </button>
            </div>
          );
        })}
      </div>

      {filtered.length === 0 && (
        <div className="panel mt-5 flex flex-col items-center justify-center p-12 text-center">
          <Globe2 size={22} className="text-fg/25" />
          <div className="mt-3 text-sm text-fg/60">No relays match</div>
          <p className="mt-1 text-[12px] text-fg/30">
            Try a different city or endpoint.
          </p>
        </div>
      )}

      <div className="panel mt-6 flex flex-wrap items-center justify-between gap-4 p-5">
        <div className="flex items-center gap-3">
          <span className="flex h-9 w-9 items-center justify-center rounded-md border border-violet-400/20 bg-violet-500/10 text-violet-400">
            <Server size={16} />
          </span>
          <div>
            <div className="text-[13px] font-semibold text-fg">
              Run a relay, earn NOCT
            </div>
            <div className="text-[11.5px] text-fg/35">
              Stake {formatNumber(1_000)} NOCT, publish your endpoint, serve traffic.
            </div>
          </div>
        </div>
        <code className="mono rounded-lg border border-fg/[0.06] bg-black/30 px-3 py-2 text-[11px] text-violet-400/80">
          nocturne relay --price-per-mb 120
        </code>
      </div>
    </PageShell>
  );
}
