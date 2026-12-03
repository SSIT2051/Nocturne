"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import {
  ArrowRight,
  Coins,
  Globe2,
  KeyRound,
  Monitor,
  Network,
  Palette,
  Plus,
  Shield,
  Trash2,
  X,
} from "lucide-react";

import { PageShell } from "@/components/PageShell";
import { useProfile } from "@/lib/profile";
import { useSettings } from "@/lib/settings";
import { useSession } from "@/lib/session";

export default function SettingsPage() {
  const router = useRouter();
  const { profile, enableCrypto, disableCrypto, reset } = useProfile();
  const { settings, update, reset: resetSettings } = useSettings();
  const { session, lock } = useSession();
  const [exclusion, setExclusion] = useState("");
  const [theme, setTheme] = useState<"dark" | "light">(() => {
    if (typeof window === "undefined") return "dark";
    return window.localStorage.getItem("nocturne-theme") === "light"
      ? "light"
      : "dark";
  });

  function applyTheme(next: "dark" | "light") {
    setTheme(next);
    window.localStorage.setItem("nocturne-theme", next);
    document.documentElement.dataset.theme = next;
  }

  function addExclusion() {
    const value = exclusion.trim().toLowerCase();
    if (!value || settings.splitTunnel.includes(value)) return;
    update({ splitTunnel: [...settings.splitTunnel, value] });
    setExclusion("");
  }

  function signOut() {
    lock();
    reset();
    router.replace("/onboarding");
  }

  return (
    <PageShell title="Settings" subtitle="Everything is local and reversible.">
      <div className="mx-auto max-w-[820px] space-y-5">
        <Section
          icon={Shield}
          title="Connection"
          description="How the tunnel is built and when it starts."
        >
          <Row label="Protocol" hint="nocturne/1 is the native handshake">
            <Select
              value={settings.protocol}
              onChange={(value) =>
                update({ protocol: value as typeof settings.protocol })
              }
              options={[
                ["nocturne/1", "Nocturne v1"],
                ["socks5", "SOCKS5"],
                ["http", "HTTP proxy"],
              ]}
            />
          </Row>
          <Toggle
            label="Connect on launch"
            hint="Start the tunnel when the app opens"
            value={settings.autoConnect}
            onChange={(value) => update({ autoConnect: value })}
          />
          <Toggle
            label="Connect on untrusted Wi-Fi"
            hint="Public networks are treated as hostile"
            value={settings.autoConnectUntrusted}
            onChange={(value) => update({ autoConnectUntrusted: value })}
          />
          <Toggle
            label="Kill switch"
            hint="Block traffic the moment the tunnel drops"
            value={settings.killSwitch}
            onChange={(value) => update({ killSwitch: value })}
          />
          <Toggle
            label="IPv6 leak protection"
            hint="Send IPv6 through the tunnel instead of around it"
            value={settings.ipv6}
            onChange={(value) => update({ ipv6: value })}
          />
          <Toggle
            label="Allow local network"
            hint="Keep printers and NAS devices reachable"
            value={settings.lanAccess}
            onChange={(value) => update({ lanAccess: value })}
          />
          <Toggle
            label="Obfuscation"
            hint="Disguise the handshake on networks that block VPNs"
            value={settings.obfuscation}
            onChange={(value) => update({ obfuscation: value })}
          />
        </Section>

        <Section
          icon={Globe2}
          title="DNS"
          description="Whoever answers your DNS queries sees every site you open."
        >
          <Row label="Resolver">
            <Select
              value={settings.dns}
              onChange={(value) =>
                update({ dns: value as typeof settings.dns })
              }
              options={[
                ["relay", "Through the relay"],
                ["system", "System default"],
                ["custom", "Custom"],
              ]}
            />
          </Row>
          {settings.dns === "custom" && (
            <Row label="Custom resolver" hint="DoH endpoint or IP address">
              <input
                value={settings.dnsCustom}
                onChange={(event) => update({ dnsCustom: event.target.value })}
                placeholder="https://dns.example/dns-query"
                className="w-64 rounded-md border border-fg/10 bg-ink-900 px-3 py-1.5 text-[12px] outline-none focus:border-violet-400/60"
              />
            </Row>
          )}
        </Section>

        <Section
          icon={Monitor}
          title="Split tunnelling"
          description="Sites and apps that should skip the tunnel."
        >
          <div className="flex gap-2">
            <input
              value={exclusion}
              onChange={(event) => setExclusion(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") addExclusion();
              }}
              placeholder="bank.example.com"
              className="flex-1 rounded-md border border-fg/10 bg-ink-900 px-3 py-2 text-[12px] outline-none focus:border-violet-400/60"
            />
            <button type="button" onClick={addExclusion} className="btn-ghost">
              <Plus size={14} /> Add
            </button>
          </div>
          {settings.splitTunnel.length === 0 ? (
            <p className="rounded-md border border-dashed border-fg/10 px-3 py-4 text-center text-[11px] text-fg/30">
              Everything goes through the tunnel.
            </p>
          ) : (
            <div className="flex flex-wrap gap-2">
              {settings.splitTunnel.map((item) => (
                <span
                  key={item}
                  className="inline-flex items-center gap-1.5 rounded border border-fg/10 bg-fg/[0.03] px-2 py-1 font-mono text-[11px] text-fg/60"
                >
                  {item}
                  <button
                    type="button"
                    onClick={() =>
                      update({
                        splitTunnel: settings.splitTunnel.filter(
                          (value) => value !== item
                        ),
                      })
                    }
                    className="text-fg/30 hover:text-fg/70"
                    aria-label={`Remove ${item}`}
                  >
                    <X size={11} />
                  </button>
                </span>
              ))}
            </div>
          )}
        </Section>

        <Section
          icon={Network}
          title="Relay"
          description="Share spare bandwidth and keep the network healthy."
        >
          <Toggle
            label="Relay while disconnected"
            hint="Serve other people's traffic even with the VPN off"
            value={settings.relayWhenDisconnected}
            onChange={(value) => update({ relayWhenDisconnected: value })}
          />
          <Toggle
            label="Allow direct peers"
            hint="Accept peer to peer sessions in addition to relays"
            value={settings.allowDirectPeers}
            onChange={(value) => update({ allowDirectPeers: value })}
          />
          <Row
            label="Relay bandwidth cap"
            hint={`${settings.relayBandwidthMbps} Mbps`}
          >
            <input
              type="range"
              min={5}
              max={200}
              step={5}
              value={settings.relayBandwidthMbps}
              onChange={(event) =>
                update({ relayBandwidthMbps: Number(event.target.value) })
              }
              className="w-48 accent-violet-500"
            />
          </Row>
          <Row label="Region">
            <Select
              value={settings.relayRegion}
              onChange={(value) => update({ relayRegion: value })}
              options={[
                ["auto", "Automatic"],
                ["eu", "Europe"],
                ["na", "North America"],
                ["apac", "Asia Pacific"],
                ["sa", "South America"],
              ]}
            />
          </Row>
        </Section>

        <Section
          icon={Coins}
          title="Earning"
          description="Crypto is optional and hidden until you turn it on."
        >
          {profile.wantsCrypto ? (
            <>
              <Toggle
                label="Auto-claim payouts"
                hint="Sweep relay earnings to your wallet"
                value={settings.autoClaim}
                onChange={(value) => update({ autoClaim: value })}
              />
              <Row
                label="Claim threshold"
                hint={`${settings.autoClaimThreshold} NOCT`}
              >
                <input
                  type="range"
                  min={5}
                  max={500}
                  step={5}
                  value={settings.autoClaimThreshold}
                  onChange={(event) =>
                    update({ autoClaimThreshold: Number(event.target.value) })
                  }
                  className="w-48 accent-violet-500"
                />
              </Row>
              <Row label="Default boost" hint={`${settings.boostAmount} NOCT`}>
                <input
                  type="range"
                  min={10}
                  max={2000}
                  step={10}
                  value={settings.boostAmount}
                  onChange={(event) =>
                    update({ boostAmount: Number(event.target.value) })
                  }
                  className="w-48 accent-violet-500"
                />
              </Row>
              <Row
                label="Hide the Crypto tab"
                hint="Your keys and balance stay on this device"
              >
                <button
                  type="button"
                  onClick={() => {
                    disableCrypto();
                    router.replace("/vpn");
                  }}
                  className="btn-ghost"
                >
                  Turn off
                </button>
              </Row>
            </>
          ) : (
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-md border border-fg/[0.07] bg-fg/[0.02] px-3 py-3">
              <div>
                <div className="text-[13px] text-fg/80">
                  Earning is turned off
                </div>
                <div className="text-[11px] text-fg/35">
                  Turn it on to see your balance, boosts and payouts.
                </div>
              </div>
              <button
                type="button"
                onClick={() => {
                  enableCrypto();
                  router.push("/crypto");
                }}
                className="btn-primary"
              >
                Enable crypto <ArrowRight size={14} />
              </button>
            </div>
          )}
        </Section>

        <Section icon={Palette} title="Appearance" description="Small comforts.">
          <Row label="Theme">
            <div className="flex gap-1 rounded-md border border-fg/10 bg-fg/[0.02] p-1">
              {(["dark", "light"] as const).map((value) => (
                <button
                  key={value}
                  type="button"
                  onClick={() => applyTheme(value)}
                  className={`rounded px-3 py-1 text-[12px] font-medium capitalize ${
                    theme === value ? "bg-fg/[0.08] text-fg" : "text-fg/40"
                  }`}
                >
                  {value}
                </button>
              ))}
            </div>
          </Row>
          <Toggle
            label="Reduce motion"
            hint="Turn off ambient animation"
            value={settings.reducedMotion}
            onChange={(value) => update({ reducedMotion: value })}
          />
          <Row label="Reset settings" hint="Back to the defaults">
            <button type="button" onClick={resetSettings} className="btn-ghost">
              Reset
            </button>
          </Row>
        </Section>

        <Section
          icon={KeyRound}
          title="Account"
          description="A key on this device, not an account on a server."
        >
          <Row label="Display name" hint={profile.account || "—"}>
            <span className="font-mono text-[11px] text-fg/40">
              {session ? session.address.slice(0, 18) + "…" : "locked"}
            </span>
          </Row>
          <Row label="Sign out" hint="Lock the session and return to setup">
            <button type="button" onClick={signOut} className="btn-ghost">
              Sign out
            </button>
          </Row>
          <Row
            label="Delete local data"
            hint="Removes the profile and settings from this device"
          >
            <button
              type="button"
              onClick={() => {
                reset();
                resetSettings();
                router.replace("/onboarding");
              }}
              className="btn-ghost border-red-500/30 text-red-300 hover:border-red-500/50"
            >
              <Trash2 size={14} /> Delete
            </button>
          </Row>
        </Section>

        <p className="pb-2 text-center text-[11px] text-fg/25">
          Defaults: kill switch on, IPv6 off, relay while idle on.
        </p>
      </div>
    </PageShell>
  );
}

function Section({
  icon: Icon,
  title,
  description,
  children,
}: {
  icon: typeof Shield;
  title: string;
  description: string;
  children: React.ReactNode;
}) {
  return (
    <section className="panel p-5">
      <div className="flex items-start gap-3">
        <div className="mt-0.5 flex h-7 w-7 items-center justify-center rounded-md border border-fg/10 bg-fg/[0.03]">
          <Icon size={14} className="text-violet-400" />
        </div>
        <div>
          <h2 className="text-[14px] font-semibold">{title}</h2>
          <p className="text-[11px] text-fg/35">{description}</p>
        </div>
      </div>
      <div className="mt-4 space-y-1 border-t border-fg/[0.06] pt-2">
        {children}
      </div>
    </section>
  );
}

function Row({
  label,
  hint,
  children,
}: {
  label: string;
  hint?: string;
  children: React.ReactNode;
}) {
  return (
    <div className="flex items-center justify-between gap-4 py-2.5">
      <div>
        <div className="text-[13px] text-fg/80">{label}</div>
        {hint && <div className="text-[11px] text-fg/30">{hint}</div>}
      </div>
      {children}
    </div>
  );
}

function Toggle({
  label,
  hint,
  value,
  onChange,
}: {
  label: string;
  hint?: string;
  value: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <button
      type="button"
      onClick={() => onChange(!value)}
      className="flex w-full items-center justify-between gap-4 rounded-md py-2.5 text-left transition-colors hover:bg-fg/[0.02]"
    >
      <span>
        <span className="block text-[13px] text-fg/80">{label}</span>
        {hint && <span className="block text-[11px] text-fg/30">{hint}</span>}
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

function Select({
  value,
  onChange,
  options,
}: {
  value: string;
  onChange: (value: string) => void;
  options: [string, string][];
}) {
  return (
    <select
      value={value}
      onChange={(event) => onChange(event.target.value)}
      className="rounded-md border border-fg/10 bg-ink-900 px-2.5 py-1.5 text-[12px] outline-none focus:border-violet-400/60"
    >
      {options.map(([key, label]) => (
        <option key={key} value={key}>
          {label}
        </option>
      ))}
    </select>
  );
}
