"use client";

import { Gavel, Loader2, TrendingUp, Zap } from "lucide-react";
import { useState } from "react";

import { formatNumber } from "@/lib/format";
import { postAsSession, useMarket, useSession } from "@/lib/session";
import type { Relay } from "@/lib/types";

const UNITS = 100_000_000;

function price(units: number) {
  return (units / UNITS).toLocaleString("en-US", {
    minimumFractionDigits: 2,
    maximumFractionDigits: 6,
  });
}

export function MarketPanel({ relay }: { relay?: Relay }) {
  const market = useMarket();
  const { session } = useSession();
  const [boost, setBoost] = useState("100");
  const [bid, setBid] = useState("10");
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const send = async (kind: "boost" | "bid") => {
    if (!relay || !session) return;
    setBusy(kind);
    setNote(null);
    const body =
      kind === "boost"
        ? { relay: relay.address, amount: Math.round(Number(boost) * UNITS) }
        : {
            relay: relay.address,
            price_per_mb: Math.round(Number(bid) * UNITS),
            size_mb: 1000,
          };
    const result = await postAsSession<{ status?: string }>(`/v1/tx/${kind}`, body);
    setBusy(null);
    setNote(
      result?.status === "accepted"
        ? `${kind} accepted into the mempool`
        : `${kind} rejected — is the account funded?`,
    );
  };

  const utilisation = market?.utilisation_pct ?? 0;

  return (
    <section className="card p-5">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h2 className="flex items-center gap-2 text-[14px] font-semibold text-fg">
            <Gavel size={15} className="text-fg/40" />
            Bandwidth market
          </h2>
          <p className="mt-1 text-[12px] text-fg/40">
            Bids clear against advertised capacity every block, so the price of a
            mebibyte is discovered, not announced.
          </p>
        </div>
        <div className="text-right">
          <div className="font-mono text-[22px] font-semibold leading-none text-fg">
            {market ? price(market.clearing_price_per_mb) : "—"}
          </div>
          <div className="mt-1 text-[10px] uppercase tracking-[0.14em] text-fg/35">
            NOCT / MiB
          </div>
        </div>
      </div>

      <div className="mt-4 grid grid-cols-3 gap-2 text-[11px]">
        <div className="rounded border border-fg/[0.06] bg-fg/[0.02] px-2.5 py-2">
          <div className="text-fg/35">Demand</div>
          <div className="mt-0.5 font-mono text-fg/80">
            {market ? formatNumber(market.demand_mb) : "—"} MiB
          </div>
        </div>
        <div className="rounded border border-fg/[0.06] bg-fg/[0.02] px-2.5 py-2">
          <div className="text-fg/35">Capacity</div>
          <div className="mt-0.5 font-mono text-fg/80">
            {market ? formatNumber(market.supply_mb) : "—"} MiB
          </div>
        </div>
        <div className="rounded border border-fg/[0.06] bg-fg/[0.02] px-2.5 py-2">
          <div className="text-fg/35">Bids</div>
          <div className="mt-0.5 font-mono text-fg/80">
            {market ? market.bids : "—"}
          </div>
        </div>
      </div>

      <div className="mt-3">
        <div className="flex items-center justify-between text-[10px] uppercase tracking-[0.14em] text-fg/30">
          <span className="flex items-center gap-1">
            <TrendingUp size={11} /> utilisation
          </span>
          <span>{utilisation}%</span>
        </div>
        <div className="mt-1 h-1 w-full overflow-hidden rounded-full bg-fg/[0.06]">
          <div
            className="h-full bg-emerald-500 transition-all duration-700"
            style={{ width: `${Math.min(100, utilisation)}%` }}
          />
        </div>
      </div>

      <div className="mt-4 grid gap-2 sm:grid-cols-2">
        <div>
          <label className="block text-[10px] uppercase tracking-[0.14em] text-fg/35">
            Boost {relay ? `${relay.boost_multiplier_pct ?? 100}%` : ""}
          </label>
          <div className="mt-1 flex gap-1">
            <input
              value={boost}
              onChange={(event) => setBoost(event.target.value)}
              inputMode="decimal"
              className="w-full rounded border border-fg/10 bg-fg/[0.03] px-2 py-1 font-mono text-[12px] text-fg outline-none focus:border-fg/25"
            />
            <button
              type="button"
              disabled={!session || !relay || busy === "boost"}
              onClick={() => send("boost")}
              className="btn shrink-0 px-2 py-1 text-[11px] disabled:opacity-40"
              title={session ? "Lock NOCT behind this relay" : "Unlock first"}
            >
              {busy === "boost" ? (
                <Loader2 size={12} className="animate-spin" />
              ) : (
                <Zap size={12} />
              )}
              Lock
            </button>
          </div>
        </div>
        <div>
          <label className="block text-[10px] uppercase tracking-[0.14em] text-fg/35">
            Bid per MiB
          </label>
          <div className="mt-1 flex gap-1">
            <input
              value={bid}
              onChange={(event) => setBid(event.target.value)}
              inputMode="decimal"
              className="w-full rounded border border-fg/10 bg-fg/[0.03] px-2 py-1 font-mono text-[12px] text-fg outline-none focus:border-fg/25"
            />
            <button
              type="button"
              disabled={!session || !relay || busy === "bid"}
              onClick={() => send("bid")}
              className="btn shrink-0 px-2 py-1 text-[11px] disabled:opacity-40"
              title={session ? "Reserve 1000 MiB this epoch" : "Unlock first"}
            >
              {busy === "bid" ? (
                <Loader2 size={12} className="animate-spin" />
              ) : (
                <Gavel size={12} />
              )}
              Bid
            </button>
          </div>
        </div>
      </div>

      <p className="mt-2 text-[10.5px] text-fg/35">
        {note ??
          (session
            ? `Signed as ${session.address.slice(0, 12)}…`
            : "Unlock an account to lock a boost or place a bid.")}
      </p>
    </section>
  );
}
