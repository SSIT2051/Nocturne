"use client";

import Link from "next/link";
import {
  ArrowDownToLine,
  ArrowUpFromLine,
  Check,
  ChevronRight,
  Gauge,
  Radio,
  ShieldOff,
  Timer,
  Zap,
} from "lucide-react";

import { ConnectPanel } from "@/components/ConnectPanel";
import { PageShell } from "@/components/PageShell";
import { Sparkline } from "@/components/Sparkline";
import { useConnection } from "@/lib/connection";
import { useNocturne } from "@/lib/useNocturne";
import { useSettings } from "@/lib/settings";
import { formatDuration, formatRate, shortAddress } from "@/lib/format";

export default function VpnPage() {
  const { state, stats, samples, preferredRelay, setPreferredRelay } =
    useConnection();
  const { relays } = useNocturne();
  const { settings, update } = useSettings();
  const connected = state === "connected";

  const top = relays.slice(0, 5);

  return (
    <PageShell
      title="VPN"
      subtitle={
        connected
          ? "Your traffic is wrapped and relayed."
          : "One tap to a private connection."
      }
    >
      <div className="grid gap-5 lg:grid-cols-3">
        <div className="space-y-5 lg:col-span-2">
          <ConnectPanel />

          <div className="panel p-5">
            <div>
              <div className="stat-label">This session</div>
              <div className="mt-1 flex items-baseline gap-2 whitespace-nowrap">
                <span className="font-mono text-[26px] font-semibold tabular-nums">
                  {formatRate(stats.down)}
                </span>
                <span className="text-[11px] text-fg/35">download</span>
              </div>
            </div>
            <div className="mt-2 h-[110px] [&>svg]:h-full">
              <Sparkline samples={samples} />
            </div>

            <div className="mt-5 grid grid-cols-3 gap-3">
              <div className="rounded-md border border-fg/[0.06] bg-fg/[0.02] p-3">
                <div className="flex items-center gap-1.5 text-[10px] uppercase tracking-[0.14em] text-fg/35">
                  <ArrowUpFromLine size={11} /> Upload
                </div>
                <div className="mt-1.5 font-mono text-[15px] tabular-nums">
                  {formatRate(stats.up)}
                </div>
              </div>
              <div className="rounded-md border border-fg/[0.06] bg-fg/[0.02] p-3">
                <div className="flex items-center gap-1.5 text-[10px] uppercase tracking-[0.14em] text-fg/35">
                  <Gauge size={11} /> Latency
                </div>
                <div className="mt-1.5 font-mono text-[15px] tabular-nums">
                  {connected && stats.latency > 0 ? `${stats.latency} ms` : "—"}
                </div>
              </div>
              <div className="rounded-md border border-fg/[0.06] bg-fg/[0.02] p-3">
                <div className="flex items-center gap-1.5 text-[10px] uppercase tracking-[0.14em] text-fg/35">
                  <Timer size={11} /> Uptime
                </div>
                <div className="mt-1.5 font-mono text-[15px] tabular-nums">
                  {connected ? formatDuration(stats.uptime) : "00:00"}
                </div>
              </div>
            </div>
          </div>

          <div className="panel p-5">
            <div className="flex items-center justify-between">
              <div className="stat-label">Exit relay</div>
              <Link
                href="/settings"
                className="flex items-center gap-0.5 text-[11px] text-fg/40 hover:text-fg/70"
              >
                Manage <ChevronRight size={12} />
              </Link>
            </div>

            <div className="mt-3 space-y-1.5">
              {top.map((relay) => {
                const selected = preferredRelay === relay.address;
                return (
                  <button
                    key={relay.address}
                    type="button"
                    onClick={() => setPreferredRelay(relay.address)}
                    className={`flex w-full items-center gap-3 rounded-md border px-3 py-2.5 text-left transition-colors ${
                      selected
                        ? "border-violet-400/40 bg-violet-500/[0.08]"
                        : "border-fg/[0.06] bg-fg/[0.02] hover:border-fg/20"
                    }`}
                  >
                    <Radio
                      size={14}
                      className={selected ? "text-violet-400" : "text-fg/30"}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="truncate font-mono text-[12px] text-fg/70">
                        {shortAddress(relay.address, 14, 6)}
                      </div>
                      <div className="text-[11px] text-fg/30">
                        {relay.capacity_mbps} Mbps ·{" "}
                        {(relay.price_per_mb / 100_000_000).toFixed(4)} NOCT/MiB
                      </div>
                    </div>
                    {selected && <Check size={14} className="text-violet-400" />}
                  </button>
                );
              })}
              {top.length === 0 && (
                <p className="rounded-md border border-dashed border-fg/10 px-3 py-6 text-center text-[12px] text-fg/30">
                  No relays are visible yet. The node picks one automatically.
                </p>
              )}
            </div>
            <p className="mt-3 text-[11px] leading-relaxed text-fg/30">
              Leave this on automatic and Nocturne picks the cheapest healthy
              relay each time you connect.
            </p>
          </div>
        </div>

        <div className="space-y-5">
          <div className="panel p-5">
            <div className="stat-label">Quick controls</div>
            <div className="mt-3 space-y-1">
              <ToggleRow
                icon={ShieldOff}
                label="Kill switch"
                hint="Block traffic if the tunnel drops"
                value={settings.killSwitch}
                onChange={(value) => update({ killSwitch: value })}
              />
              <ToggleRow
                icon={Zap}
                label="Connect on launch"
                hint="Start protected when the app opens"
                value={settings.autoConnect}
                onChange={(value) => update({ autoConnect: value })}
              />
              <ToggleRow
                icon={ArrowDownToLine}
                label="Relay when idle"
                hint="Keep serving peers while disconnected"
                value={settings.relayWhenDisconnected}
                onChange={(value) => update({ relayWhenDisconnected: value })}
              />
            </div>
          </div>

          <div className="panel p-5">
            <div className="stat-label">How it works</div>
            <ol className="mt-3 space-y-3 text-[12px] leading-relaxed text-fg/45">
              {[
                "Your device opens an ephemeral X25519 session with a relay.",
                "Every frame is sealed with ChaCha20-Poly1305 before it leaves.",
                "The relay forwards bytes and never sees your keys.",
                "Receipts settle on chain, so relays are paid per megabyte.",
              ].map((line, index) => (
                <li key={line} className="flex gap-2.5">
                  <span className="mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-full border border-fg/15 font-mono text-[9px] text-fg/40">
                    {index + 1}
                  </span>
                  {line}
                </li>
              ))}
            </ol>
          </div>

          <Link
            href="/settings"
            className="panel panel-hover flex items-center justify-between p-4"
          >
            <div>
              <div className="text-[13px] font-medium">Advanced settings</div>
              <div className="text-[11px] text-fg/35">
                Protocol, DNS, split tunnelling, relay sharing
              </div>
            </div>
            <ChevronRight size={16} className="text-fg/30" />
          </Link>
        </div>
      </div>
    </PageShell>
  );
}

function ToggleRow({
  icon: Icon,
  label,
  hint,
  value,
  onChange,
}: {
  icon: typeof Zap;
  label: string;
  hint: string;
  value: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <button
      type="button"
      onClick={() => onChange(!value)}
      className="flex w-full items-center gap-3 rounded-md px-1 py-2.5 text-left transition-colors hover:bg-fg/[0.03]"
    >
      <Icon size={15} className="shrink-0 text-fg/40" />
      <span className="min-w-0 flex-1">
        <span className="block text-[13px] text-fg/80">{label}</span>
        <span className="block text-[11px] text-fg/30">{hint}</span>
      </span>
      <span
        className={`relative h-[18px] w-[32px] shrink-0 rounded-full transition-colors ${
          value ? "bg-violet-500" : "bg-fg/15"
        }`}
      >
        <span
          className={`absolute top-[2px] h-[14px] w-[14px] rounded-full bg-white transition-all ${
            value ? "left-[16px]" : "left-[2px]"
          }`}
        />
      </span>
    </button>
  );
}
