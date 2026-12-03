"use client";

import { ArrowDownToLine, ArrowUpFromLine, Loader2, Power, ShieldCheck } from "lucide-react";
import { useConnection } from "@/lib/connection";
import { formatDuration, formatRate } from "@/lib/format";

function Orbital({ active }: { active: boolean }) {
  return (
    <div className="relative mx-auto flex h-[236px] w-[236px] items-center justify-center">
      <div
        className="absolute inset-0 rounded-full transition-opacity duration-700"
        style={{
          opacity: active ? 1 : 0.45,
          background:
            "radial-gradient(circle at 50% 45%, rgba(139,92,246,0.28), rgba(139,92,246,0.06) 52%, transparent 72%)",
        }}
      />
      <svg viewBox="0 0 240 240" className="absolute inset-0 h-full w-full">
        <circle cx="120" cy="120" r="104" stroke="rgba(255,255,255,0.12)" />
        <circle
          cx="120"
          cy="120"
          r="78"
          stroke="rgba(196,181,253,0.22)"
          strokeDasharray="2 8"
        />
        <circle cx="120" cy="120" r="52" stroke="rgba(255,255,255,0.1)" />
        <g
          style={{
            transformOrigin: "120px 120px",
            animation: active ? "spin 16s linear infinite" : "none",
          }}
        >
          <circle cx="120" cy="16" r="3.4" fill="#a78bfa" className={active ? "ring-glow" : ""} />
          <circle cx="120" cy="16" r="7" fill="#a78bfa" opacity="0.15" />
        </g>
        <g
          style={{
            transformOrigin: "120px 120px",
            animation: active ? "spin 24s linear infinite reverse" : "none",
          }}
        >
          <circle cx="198" cy="120" r="2.6" fill="#22d3ee" />
          <circle cx="198" cy="120" r="5.6" fill="#22d3ee" opacity="0.14" />
        </g>
        {active && (
          <circle
            cx="120"
            cy="120"
            r="60"
            fill="none"
            stroke="rgba(139,92,246,0.35)"
            strokeWidth="1"
            className="animate-pulseRing"
            style={{ transformOrigin: "120px 120px" }}
          />
        )}
      </svg>
      <div
        className={`relative flex h-[86px] w-[86px] items-center justify-center rounded-full border transition-all duration-700 ${
          active
            ? "border-violet-400/40 bg-violet-500/15 shadow-[0_0_50px_-6px_rgba(139,92,246,0.8)]"
            : "border-white/10 bg-white/[0.03]"
        }`}
      >
        <ShieldCheck
          size={34}
          className={active ? "text-violet-200" : "text-white/35"}
          strokeWidth={1.6}
        />
      </div>
    </div>
  );
}

export function ConnectPanel() {
  const { state, stats, connect, disconnect, isDesktop, preferredRelay } =
    useConnection();
  const connected = state === "connected";
  const connecting = state === "connecting";

  const title = connected
    ? "You are private"
    : connecting
    ? "Establishing tunnel"
    : "Your connection is exposed";

  const subtitle = connected
    ? `Traffic is wrapped in ChaCha20-Poly1305 and relayed through ${
        preferredRelay ?? "the fastest relay"
      }.`
    : connecting
    ? "Pinning the relay keys, negotiating ephemeral session keys, opening the exit."
    : "Your ISP can see every domain you visit. Connect to route traffic through a volunteer relay and earn NOCT for running one.";

  return (
    <div className="panel grid-overlay relative overflow-hidden p-6 md:p-8">
      <div className="pointer-events-none absolute -right-24 -top-24 h-64 w-64 rounded-full bg-violet-600/20 blur-3xl" />
      <div className="relative z-10 grid items-center gap-8 md:grid-cols-[1.15fr_0.85fr]">
        <div>
          <div className="flex items-center gap-2">
            <span
              className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] font-medium ${
                connected
                  ? "border-emerald-400/25 bg-emerald-400/10 text-emerald-300"
                  : connecting
                  ? "border-amber-400/25 bg-amber-400/10 text-amber-300"
                  : "border-white/10 bg-white/[0.03] text-white/50"
              }`}
            >
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  connected
                    ? "bg-emerald-400"
                    : connecting
                    ? "animate-pulse bg-amber-400"
                    : "bg-white/30"
                }`}
              />
              {connected ? "protected" : connecting ? "connecting" : "unprotected"}
            </span>
            {!isDesktop && (
              <span className="chip border-amber-400/20 bg-amber-400/5 text-amber-200/80">
                desktop agent not detected
              </span>
            )}
          </div>

          <h2 className="mt-4 text-[30px] font-semibold leading-tight tracking-tight text-white md:text-[34px]">
            {title}
          </h2>
          <p className="mt-2 max-w-[46ch] text-[13.5px] leading-relaxed text-white/45">
            {subtitle}
          </p>

          <div className="mt-6 flex flex-wrap items-center gap-3">
            <button
              onClick={connected ? disconnect : connect}
              disabled={connecting}
              className={connected ? "btn-ghost" : "btn-primary"}
            >
              {connecting ? (
                <Loader2 size={16} className="animate-spin" />
              ) : (
                <Power size={16} />
              )}
              {connected ? "Disconnect" : connecting ? "Connecting" : "Connect"}
            </button>

            {connected && (
              <div className="flex items-center gap-4 rounded-xl border border-white/[0.06] bg-black/20 px-3.5 py-2">
                <span className="flex items-center gap-1.5 font-mono text-[12px] text-white/70">
                  <ArrowDownToLine size={13} className="text-violet-300" />
                  {formatRate(stats.down)}
                </span>
                <span className="h-3 w-px bg-white/10" />
                <span className="flex items-center gap-1.5 font-mono text-[12px] text-white/70">
                  <ArrowUpFromLine size={13} className="text-cyan-300" />
                  {formatRate(stats.up)}
                </span>
                <span className="h-3 w-px bg-white/10" />
                <span className="font-mono text-[12px] text-white/45">
                  {stats.latency} ms
                </span>
              </div>
            )}
          </div>

          {connected && (
            <div className="mt-5 flex items-center gap-5 text-[11px] text-white/35">
              <span className="mono">session {formatDuration(stats.uptime)}</span>
              <span className="mono">exit {preferredRelay ?? "auto · nearest"}</span>
              <span className="mono">wireguard-class aead</span>
            </div>
          )}
        </div>

        <Orbital active={connected} />
      </div>
    </div>
  );
}
