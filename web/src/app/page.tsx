"use client";

import Link from "next/link";
import {
  ArrowRight,
  Coins,
  Cpu,
  Download,
  Gauge,
  Globe2,
  Layers,
  Lock,
  Radio,
  Server,
  TrendingUp,
  Zap,
} from "lucide-react";
import { ConnectPanel } from "@/components/ConnectPanel";
import { PageShell } from "@/components/PageShell";
import { Sparkline } from "@/components/Sparkline";
import { StatCard } from "@/components/StatCard";
import { useConnection } from "@/lib/connection";
import { demoAccount } from "@/lib/demo";
import {
  formatNoct,
  formatNumber,
  formatRate,
  shortAddress,
  timeAgo,
} from "@/lib/format";
import { useNocturne } from "@/lib/useNocturne";

export default function OverviewPage() {
  const { status, blocks, live } = useNocturne();
  const { stats, samples, state } = useConnection();
  const account = demoAccount();
  const connected = state === "connected";

  return (
    <PageShell
      title="Overview"
      subtitle="Private connectivity, settled on chain."
    >
      <div className="grid gap-5 lg:grid-cols-3">
        <div className="space-y-5 lg:col-span-2">
          <ConnectPanel />

          <div className="grid grid-cols-2 gap-4 xl:grid-cols-4">
            <StatCard
              label="Exit relays"
              value={formatNumber(status.relays)}
              hint={`${status.validators} validators securing`}
              icon={Server}
            />
            <StatCard
              label="Finalized"
              value={formatNumber(status.finalized_height)}
              hint={`head ${formatNumber(status.height)}`}
              icon={Layers}
              accent="cyan"
            />
            <StatCard
              label="Reward pool"
              value={`${formatNoct(status.reward_pool, 0)}`}
              hint="NOCT reserved for relays"
              icon={Coins}
              accent="emerald"
            />
            <StatCard
              label="Latency"
              value={connected ? `${stats.latency} ms` : "—"}
              hint={connected ? "to exit relay" : "not connected"}
              icon={Gauge}
              accent="amber"
            />
          </div>

          <div className="panel p-5">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <div className="text-sm font-semibold text-white">Throughput</div>
                <div className="text-[11px] text-white/35">last 60 seconds</div>
              </div>
              <div className="flex items-center gap-4 text-[11px]">
                <span className="flex items-center gap-1.5 text-white/50">
                  <span className="h-1.5 w-4 rounded-full bg-violet-400" />
                  download
                  <span className="mono text-white/80">
                    {connected ? formatRate(stats.down) : "idle"}
                  </span>
                </span>
                <span className="flex items-center gap-1.5 text-white/50">
                  <span className="h-1.5 w-4 rounded-full bg-cyan-400" />
                  upload
                  <span className="mono text-white/80">
                    {connected ? formatRate(stats.up) : "idle"}
                  </span>
                </span>
              </div>
            </div>
            <div className="mt-4">
              <Sparkline samples={samples} />
            </div>
            <div className="mt-3 flex items-center justify-between border-t border-white/[0.05] pt-3 text-[11px] text-white/35">
              <span className="mono">
                ↓ {formatRate(connected ? stats.down : 0)} · ↑{" "}
                {formatRate(connected ? stats.up : 0)}
              </span>
              <span className="mono">
                total {connected ? formatRate(stats.totalDown / Math.max(1, stats.uptime)) : "0 B/s"} avg
              </span>
            </div>
          </div>

          <div className="grid gap-4 sm:grid-cols-3">
            {[
              {
                icon: Lock,
                title: "End to end",
                body: "X25519 handshake, ChaCha20-Poly1305 frames. Relays forward ciphertext only.",
              },
              {
                icon: Radio,
                title: "Peer to peer",
                body: "Anyone can run a relay. Clients pin relay keys from the on-chain registry.",
              },
              {
                icon: Coins,
                title: "Paid in NOCT",
                body: "Countersigned bandwidth receipts settle to relays every epoch.",
              },
            ].map((item) => (
              <div key={item.title} className="panel p-4">
                <item.icon size={18} className="text-violet-300" />
                <div className="mt-2.5 text-[13px] font-semibold text-white">
                  {item.title}
                </div>
                <p className="mt-1 text-[12px] leading-relaxed text-white/40">
                  {item.body}
                </p>
              </div>
            ))}
          </div>
        </div>

        <div className="space-y-5">
          <div className="panel relative overflow-hidden p-5">
            <div className="pointer-events-none absolute -right-10 -top-10 h-32 w-32 rounded-full bg-violet-600/20 blur-2xl" />
            <div className="relative flex items-start justify-between">
              <div>
                <div className="stat-label">Your balance</div>
                <div className="mt-2 flex items-baseline gap-1.5">
                  <span className="font-mono text-[30px] font-semibold leading-none text-white">
                    {formatNoct(account.balance)}
                  </span>
                  <span className="text-xs font-medium text-white/40">NOCT</span>
                </div>
              </div>
              <span className="flex h-8 w-8 items-center justify-center rounded-lg border border-violet-400/20 bg-violet-500/10 text-violet-300">
                <Coins size={15} />
              </span>
            </div>

            <div className="mt-3 inline-flex items-center gap-1.5 rounded-lg border border-emerald-400/20 bg-emerald-400/[0.07] px-2 py-1 text-[11px] text-emerald-300">
              <TrendingUp size={12} />
              +42.80 this epoch
            </div>

            <div className="mt-4 grid grid-cols-2 gap-3">
              <div className="rounded-xl border border-white/[0.05] bg-black/20 p-3">
                <div className="stat-label">Relayed</div>
                <div className="mt-1 font-mono text-sm text-white">3.42 TB</div>
              </div>
              <div className="rounded-xl border border-white/[0.05] bg-black/20 p-3">
                <div className="stat-label">Claims</div>
                <div className="mt-1 font-mono text-sm text-white">128</div>
              </div>
            </div>

            <Link href="/earn/" className="btn-primary mt-4 w-full">
              Claim rewards
              <ArrowRight size={15} />
            </Link>
            <p className="mt-2.5 text-center text-[10.5px] text-white/30">
              claims require a countersigned receipt
            </p>
          </div>

          <div className="panel p-5">
            <div className="flex items-center justify-between">
              <div className="text-sm font-semibold text-white">Recent blocks</div>
              <span className="chip">{live ? "live" : "preview"}</span>
            </div>
            <div className="mt-3 divide-y divide-white/[0.05]">
              {blocks.slice(0, 6).map((block) => (
                <Link
                  key={block.height}
                  href="/explorer/"
                  className="flex items-center justify-between py-2.5 text-[12px] transition-colors hover:text-white"
                >
                  <div className="flex items-center gap-2.5">
                    <span className="flex h-6 w-6 items-center justify-center rounded-md border border-white/[0.06] bg-white/[0.02] text-white/40">
                      <Cpu size={12} />
                    </span>
                    <div>
                      <div className="mono text-white/85">
                        #{formatNumber(block.height)}
                      </div>
                      <div className="mono text-[10px] text-white/30">
                        {block.txs} tx · {shortAddress(block.proposer, 8, 4)}
                      </div>
                    </div>
                  </div>
                  <span className="text-[10.5px] text-white/30">
                    {timeAgo(block.timestamp)}
                  </span>
                </Link>
              ))}
            </div>
          </div>

          <div className="panel p-5">
            <div className="flex items-center gap-2 text-sm font-semibold text-white">
              <Zap size={15} className="text-amber-300" />
              Network health
            </div>
            <div className="mt-3 space-y-2.5">
              {[
                { label: "Finality", value: "2/3 stake", pct: 100 },
                { label: "Relay capacity", value: "14.9 Gbps", pct: 74 },
                { label: "Stake ratio", value: "91.7%", pct: 92 },
              ].map((row) => (
                <div key={row.label}>
                  <div className="flex justify-between text-[11px] text-white/45">
                    <span>{row.label}</span>
                    <span className="mono text-white/70">{row.value}</span>
                  </div>
                  <div className="mt-1.5 h-1 overflow-hidden rounded-full bg-white/[0.06]">
                    <div
                      className="h-full rounded-full bg-gradient-to-r from-violet-500 to-cyan-400"
                      style={{ width: `${row.pct}%` }}
                    />
                  </div>
                </div>
              ))}
            </div>
            <div className="mt-4 flex items-center gap-2 text-[11px] text-white/30">
              <Globe2 size={12} />
              {status.validators} validators · {status.relays} relays
              <Download size={12} className="ml-auto" />
            </div>
          </div>
        </div>
      </div>
    </PageShell>
  );
}
