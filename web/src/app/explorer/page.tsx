"use client";

import { useMemo, useState } from "react";
import {
  Activity,
  Boxes,
  ChevronDown,
  Flame,
  Hash,
  Layers,
  Search,
  ShieldCheck,
  Timer,
} from "lucide-react";
import { PageShell } from "@/components/PageShell";
import { StatCard } from "@/components/StatCard";
import {
  formatNoct,
  formatNumber,
  shortAddress,
  shortHash,
  timeAgo,
} from "@/lib/format";
import { useNocturne } from "@/lib/useNocturne";

const RPC_METHODS = [
  ["GET", "/v1/status", "chain head, pools, proposer"],
  ["GET", "/v1/blocks", "recent block summaries"],
  ["GET", "/v1/blocks/:height", "full signed block"],
  ["GET", "/v1/account/:address", "balance, nonce, stake"],
  ["GET", "/v1/relays", "relay registry"],
  ["POST", "/v1/tx", "submit a signed transaction"],
  ["POST", "/v1/vote", "submit a validator vote"],
  ["POST", "/v1/block", "submit a signed block"],
];

export default function ExplorerPage() {
  const { status, blocks, live } = useNocturne();
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState<number | null>(blocks[0]?.height ?? null);

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle) return blocks;
    return blocks.filter(
      (block) =>
        block.height.toString() === needle ||
        block.hash.includes(needle) ||
        block.proposer.toLowerCase().includes(needle)
    );
  }, [blocks, query]);

  return (
    <PageShell
      title="Explorer"
      subtitle="Every block is signed, every state transition is reproducible."
    >
      <div className="grid grid-cols-2 gap-4 xl:grid-cols-4">
        <StatCard
          label="Head"
          value={`#${formatNumber(status.height)}`}
          hint={shortHash(status.head_hash)}
          icon={Boxes}
        />
        <StatCard
          label="Finalized"
          value={`#${formatNumber(status.finalized_height)}`}
          hint="2/3 stake signed"
          icon={ShieldCheck}
          accent="cyan"
        />
        <StatCard
          label="Supply"
          value={formatNoct(status.total_supply, 0)}
          hint={`${formatNoct(status.total_staked, 0)} staked`}
          icon={Layers}
          accent="emerald"
        />
        <StatCard
          label="Burned"
          value={formatNoct(status.burned)}
          hint="slashed stake"
          icon={Flame}
          accent="amber"
        />
      </div>

      <div className="mt-5 flex flex-wrap items-center gap-3">
        <div className="relative min-w-[240px] flex-1">
          <Search
            size={15}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-white/30"
          />
          <input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search height, hash or proposer"
            className="w-full rounded-xl border border-white/[0.07] bg-white/[0.02] py-2.5 pl-9 pr-3 text-[13px] text-white placeholder:text-white/25 focus:border-violet-400/40 focus:outline-none focus:ring-2 focus:ring-violet-500/20"
          />
        </div>
        <span className="chip">
          <Activity size={11} />
          {live ? "connected to node" : "sample data"}
        </span>
        <span className="chip">
          <Timer size={11} />
          12s target block time
        </span>
      </div>

      <div className="mt-5 panel overflow-hidden">
        <div className="grid grid-cols-[1.1fr_1.6fr_1.2fr_0.6fr_0.8fr] gap-3 border-b border-white/[0.05] px-5 py-3 text-[10.5px] uppercase tracking-[0.14em] text-white/30">
          <span>Height</span>
          <span>Hash</span>
          <span>Proposer</span>
          <span className="text-right">Txns</span>
          <span className="text-right">Age</span>
        </div>
        <div className="divide-y divide-white/[0.04]">
          {filtered.map((block) => {
            const expanded = open === block.height;
            return (
              <div key={block.height}>
                <button
                  onClick={() => setOpen(expanded ? null : block.height)}
                  className="grid w-full grid-cols-[1.1fr_1.6fr_1.2fr_0.6fr_0.8fr] items-center gap-3 px-5 py-3 text-left text-[12px] transition-colors hover:bg-white/[0.02]"
                >
                  <span className="flex items-center gap-2">
                    <ChevronDown
                      size={13}
                      className={`text-white/25 transition-transform ${
                        expanded ? "rotate-180" : ""
                      }`}
                    />
                    <span className="mono text-white/85">
                      #{formatNumber(block.height)}
                    </span>
                  </span>
                  <span className="mono text-white/45">{shortHash(block.hash)}</span>
                  <span className="mono text-white/45">
                    {shortAddress(block.proposer, 10, 4)}
                  </span>
                  <span className="mono text-right text-white/60">
                    {block.txs}
                  </span>
                  <span className="text-right text-[11px] text-white/30">
                    {timeAgo(block.timestamp)}
                  </span>
                </button>
                {expanded && (
                  <div className="grid gap-3 bg-black/20 px-5 pb-4 pt-1 sm:grid-cols-2 lg:grid-cols-4">
                    {[
                      ["Parent", shortHash(block.parent)],
                      ["State root", shortHash(status.state_root)],
                      ["Fees", `${formatNumber(block.fee_total)} uNOCT`],
                      ["Transactions", `${block.txs} included`],
                    ].map(([label, value]) => (
                      <div
                        key={label}
                        className="rounded-lg border border-white/[0.05] bg-white/[0.02] px-3 py-2"
                      >
                        <div className="stat-label">{label}</div>
                        <div className="mono mt-1 text-[11.5px] text-white/70">
                          {value}
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>

      <div className="mt-5 grid gap-5 lg:grid-cols-2">
        <div className="panel p-5">
          <div className="flex items-center gap-2 text-sm font-semibold text-white">
            <Hash size={15} className="text-violet-300" />
            Node RPC
          </div>
          <p className="mt-1 text-[12px] text-white/35">
            The daemon speaks plain JSON over HTTP on localhost. No accounts, no
            telemetry.
          </p>
          <div className="mt-3 space-y-1.5">
            {RPC_METHODS.map(([method, path, description]) => (
              <div
                key={path}
                className="flex items-center gap-3 rounded-lg border border-white/[0.04] bg-black/20 px-3 py-2"
              >
                <span
                  className={`mono w-11 shrink-0 rounded px-1.5 py-0.5 text-center text-[9.5px] font-semibold ${
                    method === "GET"
                      ? "bg-cyan-400/10 text-cyan-300"
                      : "bg-violet-400/10 text-violet-300"
                  }`}
                >
                  {method}
                </span>
                <span className="mono shrink-0 text-[11.5px] text-white/75">
                  {path}
                </span>
                <span className="truncate text-[10.5px] text-white/25">
                  {description}
                </span>
              </div>
            ))}
          </div>
        </div>

        <div className="panel p-5">
          <div className="text-sm font-semibold text-white">Consensus at a glance</div>
          <div className="mt-3 space-y-3 text-[12px]">
            {[
              ["Proposer selection", "stake weighted, parent hash seeded"],
              ["Finality", "two thirds of active stake"],
              ["Double signing", "stake slashed to zero"],
              ["Block limit", "1,024 transactions"],
              ["Reward split", "80% proposer · 20% relay pool"],
              ["Unbonding", "100 blocks"],
            ].map(([label, value]) => (
              <div
                key={label}
                className="flex items-center justify-between border-b border-white/[0.04] pb-2 last:border-0"
              >
                <span className="text-white/40">{label}</span>
                <span className="mono text-[11.5px] text-white/75">{value}</span>
              </div>
            ))}
          </div>
          <div className="mt-4 rounded-xl border border-white/[0.05] bg-black/20 p-3">
            <div className="stat-label">Next proposer</div>
            <div className="mono mt-1 truncate text-[11.5px] text-violet-200/80">
              {status.next_proposer ?? "—"}
            </div>
          </div>
        </div>
      </div>
    </PageShell>
  );
}
