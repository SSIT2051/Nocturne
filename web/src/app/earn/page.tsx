"use client";

import { useState } from "react";
import {
  ArrowDownToLine,
  BadgeCheck,
  Coins,
  FileSignature,
  Landmark,
  Lock,
  Receipt as ReceiptIcon,
  Sparkles,
  Wallet,
} from "lucide-react";
import { PageShell } from "@/components/PageShell";
import { StatCard } from "@/components/StatCard";
import { demoAccount, demoReceipts } from "@/lib/demo";
import { formatBytes, formatNoct, formatNumber, timeAgo } from "@/lib/format";
import { useNocturne } from "@/lib/useNocturne";

const STEPS = [
  {
    icon: ArrowDownToLine,
    title: "Serve traffic",
    body: "Clients route bytes through your relay. Each session is measured in both directions.",
  },
  {
    icon: FileSignature,
    title: "Countersign a receipt",
    body: "At teardown both sides sign the byte counters. Neither can forge the other's signature.",
  },
  {
    icon: Landmark,
    title: "Claim on chain",
    body: "The receipt is submitted as a claim and paid from the epoch reward pool, once.",
  },
];

export default function EarnPage() {
  const { status } = useNocturne();
  const account = demoAccount();
  const receipts = demoReceipts();
  const [claimed, setClaimed] = useState(false);
  const pending = 42.8 * 100_000_000;

  return (
    <PageShell
      title="Earnings"
      subtitle="Bandwidth is work. Work is paid in NOCT."
    >
      <div className="grid grid-cols-2 gap-4 xl:grid-cols-4">
        <StatCard
          label="Balance"
          value={formatNoct(account.balance)}
          hint="NOCT available"
          icon={Wallet}
        />
        <StatCard
          label="Staked"
          value={formatNoct(account.stake, 0)}
          hint="validator + relay stake"
          icon={Lock}
          accent="cyan"
        />
        <StatCard
          label="Pending claims"
          value={formatNoct(pending)}
          hint={`${receipts.length} receipts this epoch`}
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
              <div className="stat-label">Claimable now</div>
              <div className="mt-2 flex items-baseline gap-2">
                <span className="font-mono text-[40px] font-semibold leading-none text-white">
                  {formatNoct(pending)}
                </span>
                <span className="text-sm font-medium text-white/40">NOCT</span>
              </div>
              <p className="mt-3 max-w-[42ch] text-[12.5px] leading-relaxed text-white/40">
                Claims settle from the reward pool. Each receipt is single use and
                capped per relay per epoch, so the pool cannot be drained by replay.
              </p>
            </div>
            <div className="flex flex-col items-stretch gap-2">
              <button
                onClick={() => setClaimed(true)}
                disabled={claimed}
                className="btn-primary"
              >
                {claimed ? (
                  <>
                    <BadgeCheck size={16} />
                    Claim submitted
                  </>
                ) : (
                  <>
                    <Sparkles size={16} />
                    Claim {formatNoct(pending)} NOCT
                  </>
                )}
              </button>
              <span className="text-center text-[10.5px] text-white/30">
                {claimed ? "awaiting next block" : "no fee to claim"}
              </span>
            </div>
          </div>

          <div className="mt-6 grid grid-cols-3 gap-3">
            {[
              { label: "Sessions", value: "1,284" },
              { label: "Data relayed", value: "3.42 TB" },
              { label: "Lifetime", value: "8,940 NOCT" },
            ].map((item) => (
              <div
                key={item.label}
                className="rounded-xl border border-white/[0.05] bg-black/20 p-3"
              >
                <div className="stat-label">{item.label}</div>
                <div className="mono mt-1.5 text-[15px] text-white">
                  {item.value}
                </div>
              </div>
            ))}
          </div>
        </div>

        <div className="panel p-6">
          <div className="flex items-center gap-2 text-sm font-semibold text-white">
            <Lock size={15} className="text-violet-300" />
            Stake
          </div>
          <p className="mt-1.5 text-[12px] leading-relaxed text-white/40">
            Validators need 10,000 NOCT. Relays need 1,000 NOCT. Unstaking takes
            100 blocks to unbond.
          </p>
          <div className="mt-4 space-y-2.5">
            <div className="flex justify-between text-[12px]">
              <span className="text-white/40">Active stake</span>
              <span className="mono text-white">
                {formatNoct(account.stake, 0)} NOCT
              </span>
            </div>
            <div className="flex justify-between text-[12px]">
              <span className="text-white/40">Unbonding</span>
              <span className="mono text-white">
                {formatNoct(account.unbonding, 0)} NOCT
              </span>
            </div>
            <div className="flex justify-between text-[12px]">
              <span className="text-white/40">Status</span>
              <span className="chip border-emerald-400/20 bg-emerald-400/10 text-emerald-300">
                validator
              </span>
            </div>
          </div>
          <button className="btn-ghost mt-4 w-full">Manage stake</button>
        </div>
      </div>

      <div className="mt-5 panel overflow-hidden">
        <div className="flex items-center justify-between border-b border-white/[0.05] px-5 py-4">
          <div className="text-sm font-semibold text-white">Recent receipts</div>
          <span className="chip">{receipts.length} this epoch</span>
        </div>
        <div className="overflow-x-auto">
          <table className="w-full text-left text-[12px]">
            <thead>
              <tr className="text-[10.5px] uppercase tracking-[0.14em] text-white/30">
                <th className="px-5 py-3 font-medium">Receipt</th>
                <th className="px-5 py-3 font-medium">Relay</th>
                <th className="px-5 py-3 font-medium">Bytes</th>
                <th className="px-5 py-3 font-medium">Amount</th>
                <th className="px-5 py-3 font-medium">Age</th>
                <th className="px-5 py-3 font-medium">Status</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-white/[0.04]">
              {receipts.map((receipt) => (
                <tr key={receipt.id} className="transition-colors hover:bg-white/[0.02]">
                  <td className="mono px-5 py-3 text-white/70">{receipt.id}</td>
                  <td className="px-5 py-3 text-white/60">{receipt.relay}</td>
                  <td className="mono px-5 py-3 text-white/60">
                    {formatBytes(receipt.bytes)}
                  </td>
                  <td className="mono px-5 py-3 text-white">
                    {formatNumber(receipt.amount)}
                  </td>
                  <td className="px-5 py-3 text-white/35">{timeAgo(receipt.at)}</td>
                  <td className="px-5 py-3">
                    <span className="chip border-emerald-400/20 bg-emerald-400/10 text-emerald-300">
                      settled
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>

      <div className="mt-5 grid gap-4 md:grid-cols-3">
        {STEPS.map((step, index) => (
          <div key={step.title} className="panel p-5">
            <div className="flex items-center gap-3">
              <span className="flex h-9 w-9 items-center justify-center rounded-xl border border-violet-400/20 bg-violet-500/10 text-violet-300">
                <step.icon size={16} />
              </span>
              <span className="mono text-[11px] text-white/25">
                0{index + 1}
              </span>
            </div>
            <div className="mt-3 text-[13px] font-semibold text-white">
              {step.title}
            </div>
            <p className="mt-1 text-[12px] leading-relaxed text-white/40">
              {step.body}
            </p>
          </div>
        ))}
      </div>
    </PageShell>
  );
}
