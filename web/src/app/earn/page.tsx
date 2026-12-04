"use client";

import { useState } from "react";
import {
  ArrowDownToLine,
  BadgeCheck,
  Coins,
  FileSignature,
  Landmark,
  Lock,
  RefreshCw,
  Receipt as ReceiptIcon,
  Wallet,
} from "lucide-react";
import { PageShell } from "@/components/PageShell";
import { StatCard } from "@/components/StatCard";
import { formatNoct } from "@/lib/format";
import { useEarnings, useSession } from "@/lib/session";
import { useNocturne } from "@/lib/useNocturne";

const STEPS = [
  {
    icon: ArrowDownToLine,
    title: "Serve traffic",
    body: "Clients route bytes through your relay. Each session is measured in both directions.",
  },
  {
    icon: FileSignature,
    title: "Settle on chain",
    body: "Free receipts are claimed from the reward pool. Paid sessions settle cumulative vouchers at 85/10/5.",
  },
  {
    icon: Landmark,
    title: "Durable submission",
    body: "The relay node writes every claim and settlement to a WAL and retries after an RPC outage.",
  },
];

export default function EarnPage() {
  const { status } = useNocturne();
  const { session } = useSession();
  const earnings = useEarnings(session?.address ?? null);
  const [refreshing, setRefreshing] = useState(false);

  if (!session) {
    return (
      <PageShell
        title="Earnings"
        subtitle="Bandwidth is work. Work is paid in NOCT."
      >
        <div className="panel p-8 text-center">
          <div className="mx-auto flex h-12 w-12 items-center justify-center rounded-full border border-violet-400/20 bg-violet-500/10 text-violet-400">
            <Wallet size={20} />
          </div>
          <h2 className="mt-4 text-lg font-semibold text-fg">
            Unlock to see on-chain earnings
          </h2>
          <p className="mx-auto mt-2 max-w-[46ch] text-[12.5px] leading-relaxed text-fg/40">
            The earnings view reads your relay account, stake and escrow
            channels directly from the node. Unlock the account that hosts the
            relay to see real settlement data.
          </p>
        </div>
      </PageShell>
    );
  }

  const channels = earnings?.channels ?? [];
  const settled = channels.reduce((sum, channel) => sum + channel.settled, 0);
  const relayed = earnings?.earned ?? 0;

  return (
    <PageShell
      title="Earnings"
      subtitle="Bandwidth is work. Work is paid in NOCT."
    >
      <div className="mb-4 flex items-center justify-between">
        <div className="mono text-[11px] text-fg/35">{session.address}</div>
        <button
          type="button"
          className="btn-ghost"
          onClick={() => {
            setRefreshing(true);
            setTimeout(() => setRefreshing(false), 600);
          }}
        >
          <RefreshCw size={14} className={refreshing ? "animate-spin" : ""} />
          Refresh
        </button>
      </div>

      <div className="grid grid-cols-2 gap-4 xl:grid-cols-4">
        <StatCard
          label="Balance"
          value={formatNoct(earnings?.balance ?? 0)}
          hint="NOCT available"
          icon={Wallet}
        />
        <StatCard
          label="Staked"
          value={formatNoct(earnings?.stake ?? 0, 0)}
          hint="validator + relay stake"
          icon={Lock}
          accent="cyan"
        />
        <StatCard
          label="Settled escrow"
          value={formatNoct(settled)}
          hint={`${channels.length} channels`}
          icon={ReceiptIcon}
          accent="emerald"
        />
        <StatCard
          label="Reward pool"
          value={formatNoct(status.reward_pool, 0)}
          hint="unclaimed network rewards"
          icon={Coins}
          accent="amber"
        />
      </div>

      <div className="mt-5 grid gap-5 lg:grid-cols-3">
        <div className="panel relative overflow-hidden p-6 lg:col-span-2">
          <div className="pointer-events-none absolute -right-16 -top-16 h-48 w-48 rounded-full bg-violet-600/20 blur-3xl" />
          <div className="relative flex flex-wrap items-start justify-between gap-6">
            <div>
              <div className="stat-label">Lifetime relay earnings</div>
              <div className="mt-2 flex items-baseline gap-2">
                <span className="font-mono text-[40px] font-semibold leading-none text-fg">
                  {formatNoct(relayed)}
                </span>
                <span className="text-sm font-medium text-fg/40">NOCT</span>
              </div>
              <p className="mt-3 max-w-[46ch] text-[12.5px] leading-relaxed text-fg/40">
                This figure is read from the chain. The relay node submits
                claims and settlements automatically; a durable WAL retries
                them if the node is briefly offline.
              </p>
            </div>
            <div className="flex flex-col items-stretch gap-2">
              <span className="chip border-emerald-400/20 bg-emerald-400/10 text-emerald-300">
                <BadgeCheck size={13} /> on-chain
              </span>
              <span className="text-center text-[10.5px] text-fg/30">
                epoch {earnings?.epoch ?? status.epoch ?? 0}
              </span>
            </div>
          </div>

          <div className="mt-6 grid grid-cols-3 gap-3">
            {[
              {
                label: "Reputation",
                value: `${earnings?.reputation_score ?? 0} / 1000`,
              },
              {
                label: "Weight",
                value: `${earnings?.reputation_weight_pct ?? 0}%`,
              },
              {
                label: "This epoch",
                value: formatNoct(earnings?.claimed_this_epoch ?? 0),
              },
            ].map((item) => (
              <div
                key={item.label}
                className="rounded-md border border-fg/[0.05] bg-black/20 p-3"
              >
                <div className="stat-label">{item.label}</div>
                <div className="mono mt-1.5 text-[15px] text-fg">
                  {item.value}
                </div>
              </div>
            ))}
          </div>
        </div>

        <div className="panel p-6">
          <div className="flex items-center gap-2 text-sm font-semibold text-fg">
            <Lock size={15} className="text-violet-400" />
            Settlement
          </div>
          <p className="mt-1.5 text-[12px] leading-relaxed text-fg/40">
            Tier-2 channels split every settled voucher 85% to the relay, 10%
            burned and 5% to the reward pool.
          </p>
          <div className="mt-4 space-y-2.5">
            <div className="flex justify-between text-[12px]">
              <span className="text-fg/40">Active stake</span>
              <span className="mono text-fg">
                {formatNoct(earnings?.stake ?? 0, 0)} NOCT
              </span>
            </div>
            <div className="flex justify-between text-[12px]">
              <span className="text-fg/40">Boosted</span>
              <span className="mono text-fg">
                {formatNoct(earnings?.boosts ?? 0, 0)} NOCT
              </span>
            </div>
            <div className="flex justify-between text-[12px]">
              <span className="text-fg/40">Bids</span>
              <span className="mono text-fg">{earnings?.bids ?? 0}</span>
            </div>
            <div className="flex justify-between text-[12px]">
              <span className="text-fg/40">Samples</span>
              <span className="mono text-fg">
                {earnings?.reputation_samples ?? 0}
              </span>
            </div>
          </div>
        </div>
      </div>

      <div className="mt-5 panel overflow-hidden">
        <div className="flex items-center justify-between border-b border-fg/[0.05] px-5 py-4">
          <div className="text-sm font-semibold text-fg">Escrow channels</div>
          <span className="chip">{channels.length} total</span>
        </div>
        <div className="overflow-x-auto">
          <table className="w-full text-left text-[12px]">
            <thead>
              <tr className="text-[10.5px] uppercase tracking-[0.14em] text-fg/30">
                <th className="px-5 py-3 font-medium">Channel</th>
                <th className="px-5 py-3 font-medium">Region</th>
                <th className="px-5 py-3 font-medium">Deposit</th>
                <th className="px-5 py-3 font-medium">Settled</th>
                <th className="px-5 py-3 font-medium">Seq</th>
                <th className="px-5 py-3 font-medium">Status</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-fg/[0.04]">
              {channels.map((channel) => (
                <tr key={channel.id} className="transition-colors hover:bg-fg/[0.02]">
                  <td className="mono px-5 py-3 text-fg/70">
                    {channel.id.slice(0, 16)}
                  </td>
                  <td className="px-5 py-3 text-fg/60">{channel.region}</td>
                  <td className="mono px-5 py-3 text-fg/60">
                    {formatNoct(channel.deposit)}
                  </td>
                  <td className="mono px-5 py-3 text-fg">
                    {formatNoct(channel.settled)}
                  </td>
                  <td className="mono px-5 py-3 text-fg/60">
                    {channel.last_seq}
                  </td>
                  <td className="px-5 py-3">
                    <span
                      className={
                        channel.closed
                          ? "chip border-fg/10 bg-fg/[0.03] text-fg/40"
                          : "chip border-emerald-400/20 bg-emerald-400/10 text-emerald-300"
                      }
                    >
                      {channel.closed ? "closed" : "open"}
                    </span>
                  </td>
                </tr>
              ))}
              {channels.length === 0 && (
                <tr>
                  <td colSpan={6} className="px-5 py-10 text-center text-fg/30">
                    No escrow channels are settled to this address yet.
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </div>

      <div className="mt-5 grid gap-4 md:grid-cols-3">
        {STEPS.map((step, index) => (
          <div key={step.title} className="panel p-5">
            <div className="flex items-center gap-3">
              <span className="flex h-9 w-9 items-center justify-center rounded-md border border-violet-400/20 bg-violet-500/10 text-violet-400">
                <step.icon size={16} />
              </span>
              <span className="mono text-[11px] text-fg/25">
                0{index + 1}
              </span>
            </div>
            <div className="mt-3 text-[13px] font-semibold text-fg">
              {step.title}
            </div>
            <p className="mt-1 text-[12px] leading-relaxed text-fg/40">
              {step.body}
            </p>
          </div>
        ))}
      </div>
    </PageShell>
  );
}
