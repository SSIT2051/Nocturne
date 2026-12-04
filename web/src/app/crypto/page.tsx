"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import {
  ArrowUpRight,
  Coins,
  Flame,
  Gavel,
  Lock,
  TrendingUp,
  Wallet,
} from "lucide-react";

import { MarketPanel } from "@/components/MarketPanel";
import { PageShell } from "@/components/PageShell";
import { UnlockButton } from "@/components/UnlockButton";
import { formatNoct, shortAddress } from "@/lib/format";
import { getJson } from "@/lib/rpc";
import { postAsSession, useSession } from "@/lib/session";
import { useNocturne } from "@/lib/useNocturne";
import type { Account } from "@/lib/types";

export default function CryptoPage() {
  const { status, relays } = useNocturne();
  const { session } = useSession();
  const [account, setAccount] = useState<Account | null>(null);
  const [amount, setAmount] = useState("100");
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!session) {
      setAccount(null);
      return;
    }
    let cancelled = false;
    const load = async () => {
      const next = await getJson<Account>(`/v1/account/${session.address}`);
      if (!cancelled) setAccount(next ?? null);
    };
    load();
    const timer = setInterval(load, 5000);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [session]);

  const relay = relays[0];

  async function boost() {
    if (!relay) return;
    setBusy(true);
    setNote(null);
    const result = await postAsSession<{ status?: string }>("/v1/tx/boost", {
      relay: relay.address,
      amount: Math.round(Number(amount) * 100_000_000),
    });
    setBusy(false);
    setNote(
      result ? "Boost submitted. Weight updates on the next block." : "Unlock first to submit a boost."
    );
  }

  return (
    <PageShell
      title="Crypto"
      subtitle="Balance, boosts and the bandwidth market."
    >
      <div className="grid gap-5 lg:grid-cols-3">
        <div className="space-y-5 lg:col-span-2">
          <div className="panel relative overflow-hidden p-6">
            <div
              aria-hidden
              className="pointer-events-none absolute -right-24 -top-24 h-64 w-64 rounded-full bg-violet-500/15 blur-[90px]"
            />
            <div className="relative flex flex-wrap items-start justify-between gap-4">
              <div>
                <div className="flex items-center gap-2 text-[11px] uppercase tracking-[0.16em] text-fg/35">
                  <Wallet size={12} /> Your balance
                </div>
                <div className="mt-2 font-mono text-[34px] font-semibold leading-none tabular-nums">
                  {account ? formatNoct(account.balance, 4) : "—"}
                  <span className="ml-2 text-[14px] font-medium text-fg/35">
                    NOCT
                  </span>
                </div>
                <div className="mt-2 font-mono text-[11px] text-fg/30">
                  {session ? shortAddress(session.address, 16, 8) : "locked"}
                </div>
              </div>
              {!session && <UnlockButton />}
            </div>

            <div className="relative mt-6 grid grid-cols-3 gap-3">
              {[
                {
                  icon: TrendingUp,
                  label: "Staked",
                  value: account ? formatNoct(account.stake) : "—",
                },
                {
                  icon: Flame,
                  label: "Burned",
                  value: formatNoct(status.total_burned ?? status.burned, 2),
                },
                {
                  icon: Coins,
                  label: "Circulating",
                  value: formatNoct(
                    status.circulating_supply ?? status.total_supply,
                    0,
                  ),
                },
              ].map(({ icon: Icon, label, value }) => (
                <div
                  key={label}
                  className="rounded-md border border-fg/[0.06] bg-fg/[0.02] p-3"
                >
                  <div className="flex items-center gap-1.5 text-[10px] uppercase tracking-[0.14em] text-fg/35">
                    <Icon size={11} /> {label}
                  </div>
                  <div className="mt-1.5 font-mono text-[14px] tabular-nums">
                    {value}
                  </div>
                </div>
              ))}
            </div>
          </div>

          <div className="panel p-5">
            <div className="flex items-center justify-between">
              <div className="stat-label">Boost a relay</div>
              <Link
                href="/network"
                className="flex items-center gap-0.5 text-[11px] text-fg/40 hover:text-fg/70"
              >
                All relays <ArrowUpRight size={12} />
              </Link>
            </div>
            <p className="mt-2 text-[12px] leading-relaxed text-fg/40">
              Lock NOCT on a relay to raise its share of the daily reward pool.
              Boosters take up to half of that relay&apos;s receipts, and a
              boost can never capture more than 50%.
            </p>

            <div className="mt-4 flex flex-wrap items-center gap-2">
              <div className="relative">
                <input
                  value={amount}
                  onChange={(event) => setAmount(event.target.value)}
                  inputMode="decimal"
                  className="w-32 rounded-md border border-fg/10 bg-ink-900 px-3 py-2 pr-12 font-mono text-[13px] outline-none focus:border-violet-400/60"
                />
                <span className="absolute right-3 top-1/2 -translate-y-1/2 text-[10px] text-fg/30">
                  NOCT
                </span>
              </div>
              <button
                type="button"
                onClick={boost}
                disabled={busy || !relay}
                className="btn-primary"
              >
                <Gavel size={14} />
                {busy ? "Submitting…" : "Boost"}
              </button>
              {relay && (
                <span className="text-[11px] text-fg/30">
                  target {shortAddress(relay.address, 10, 4)} ·{" "}
                  {relay.boost_multiplier_pct ?? 100}% weight
                </span>
              )}
            </div>
            {note && (
              <p className="mt-3 rounded-md border border-fg/10 bg-fg/[0.02] px-3 py-2 text-[11px] text-fg/50">
                {note}
              </p>
            )}
            {!session && (
              <p className="mt-3 flex items-center gap-1.5 text-[11px] text-amber-500/80">
                <Lock size={11} /> Unlock with your phrase to sign transactions.
              </p>
            )}
          </div>

          <MarketPanel relay={relay} />
        </div>

        <div className="space-y-5">
          <div className="panel p-5">
            <div className="stat-label">Network</div>
            <div className="mt-3 space-y-2 text-[12px]">
              {[
                ["Height", status.height.toLocaleString("en-US")],
                ["Finalized", status.finalized_height.toLocaleString("en-US")],
                ["Relays", String(status.relays)],
                ["Validators", String(status.validators)],
                ["Staked", `${formatNoct(status.total_staked, 0)} NOCT`],
                ["Reward pool", `${formatNoct(status.reward_pool, 2)} NOCT`],
                [
                  "Epoch emission",
                  `${formatNoct(status.epoch_emission ?? 0, 2)} NOCT`,
                ],
                [
                  "Epoch burn",
                  `${formatNoct(status.epoch_burn ?? 0, 2)} NOCT`,
                ],
                ["Paid channels", String(status.channels ?? 0)],
              ].map(([label, value]) => (
                <div key={label} className="flex items-center justify-between">
                  <span className="text-fg/35">{label}</span>
                  <span className="font-mono tabular-nums text-fg/70">
                    {value}
                  </span>
                </div>
              ))}
            </div>
          </div>

          <div className="space-y-2">
            {[
              { href: "/earn", label: "Earnings", hint: "Claim relay payouts" },
              { href: "/network", label: "Relays", hint: "Browse and compare" },
              { href: "/explorer", label: "Explorer", hint: "Blocks and receipts" },
            ].map((item) => (
              <Link
                key={item.href}
                href={item.href}
                className="panel panel-hover flex items-center justify-between p-4"
              >
                <div>
                  <div className="text-[13px] font-medium">{item.label}</div>
                  <div className="text-[11px] text-fg/35">{item.hint}</div>
                </div>
                <ArrowUpRight size={15} className="text-fg/30" />
              </Link>
            ))}
          </div>
        </div>
      </div>
    </PageShell>
  );
}
