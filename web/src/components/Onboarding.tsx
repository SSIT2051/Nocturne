"use client";

import { useMemo, useState } from "react";
import { useRouter } from "next/navigation";
import {
  ArrowLeft,
  ArrowRight,
  Check,
  Coins,
  Copy,
  Eye,
  EyeOff,
  Github,
  Globe2,
  Lock,
  ShieldCheck,
  Sparkles,
} from "lucide-react";

import { Logo } from "./Logo";
import { useProfile } from "@/lib/profile";
import { postJson } from "@/lib/rpc";

const WORDS = [
  "amber", "anchor", "aspen", "atlas", "aurora", "basalt", "beacon", "birch",
  "bramble", "breeze", "canyon", "cedar", "cinder", "citrus", "clover", "cobalt",
  "comet", "copper", "coral", "cove", "crimson", "crystal", "cypress", "dawn",
  "delta", "drift", "dune", "dusk", "ember", "estuary", "falcon", "fern",
  "flint", "fog", "forest", "frost", "garnet", "glacier", "granite", "grove",
  "harbor", "hazel", "hollow", "indigo", "island", "ivory", "jasper", "juniper",
  "kelp", "lagoon", "lantern", "larch", "lumen", "maple", "marble", "meadow",
  "mesa", "mist", "monsoon", "moss", "nebula", "night", "north", "oak",
  "obsidian", "ocean", "olive", "onyx", "orbit", "otter", "pebble", "pine",
  "plum", "prairie", "quartz", "quill", "rain", "raven", "reef", "ridge",
  "river", "rowan", "ruby", "saffron", "sage", "sand", "shadow", "silk",
  "silver", "slate", "snow", "solar", "sparrow", "spruce", "star", "stone",
  "storm", "summit", "surf", "tide", "timber", "topaz", "trail", "tundra",
  "umber", "valley", "velvet", "violet", "willow", "wind", "winter", "wolf",
  "zenith", "zephyr", "acorn", "alder", "arrow", "bay", "bloom", "cloud",
  "dune", "elm", "field", "haze", "iris", "jade", "kite", "lake",
];

function newPhrase(): string {
  const buffer = new Uint32Array(12);
  crypto.getRandomValues(buffer);
  return Array.from(buffer, (value) => WORDS[value % WORDS.length]).join(" ");
}

type Step = 0 | 1 | 2 | 3;

export function Onboarding() {
  const router = useRouter();
  const { finish } = useProfile();
  const [step, setStep] = useState<Step>(0);
  const [wantsCrypto, setWantsCrypto] = useState<boolean | null>(null);

  const [mode, setMode] = useState<"new" | "restore">("new");
  const [phrase, setPhrase] = useState(() => newPhrase());
  const [restorePhrase, setRestorePhrase] = useState("");
  const [name, setName] = useState("");
  const [revealed, setRevealed] = useState(false);
  const [copied, setCopied] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const activePhrase = mode === "new" ? phrase : restorePhrase;
  const canFinish = useMemo(() => {
    if (mode === "restore") return restorePhrase.trim().length >= 12;
    return revealed;
  }, [mode, restorePhrase, revealed]);

  async function complete() {
    setBusy(true);
    setError(null);
    const account = "browse";
    let address: string | null = null;
    const unlocked = await postJson<{ token: string; address: string }>(
      "/v1/auth/unlock",
      { phrase: activePhrase, account }
    ).catch(() => null);
    if (unlocked?.token && typeof window !== "undefined") {
      window.localStorage.setItem("nocturne.session.token", unlocked.token);
      window.localStorage.setItem("nocturne.session.address", unlocked.address);
      address = unlocked.address;
    }
    finish(wantsCrypto === true, name.trim() || account, address);
    setBusy(false);
    router.replace("/vpn");
  }

  return (
    <div className="relative flex min-h-screen items-center justify-center overflow-hidden px-4 py-10">
      <div
        aria-hidden
        className="pointer-events-none absolute -top-40 left-1/2 h-[560px] w-[560px] -translate-x-1/2 rounded-full bg-violet-500/20 blur-[130px]"
      />
      <div
        aria-hidden
        className="pointer-events-none absolute bottom-0 right-1/4 h-[320px] w-[320px] rounded-full bg-emerald-500/10 blur-[120px]"
      />

      <div className="relative w-full max-w-[560px]">
        <div className="mb-6 flex items-center justify-between">
          <div className="flex items-center gap-3">
            <Logo size={30} />
            <span className="text-sm font-semibold tracking-[0.18em]">NOCTURNE</span>
          </div>
          <div className="flex items-center gap-1.5">
            {[0, 1, 2, 3].map((index) => (
              <span
                key={index}
                className={`h-1.5 rounded-full transition-all ${
                  index === step
                    ? "w-6 bg-violet-400"
                    : index < step
                      ? "w-1.5 bg-violet-400/50"
                      : "w-1.5 bg-fg/15"
                }`}
              />
            ))}
          </div>
        </div>

        <div className="panel p-7 md:p-9">
          {step === 0 && (
            <section className="space-y-7">
              <div className="space-y-3">
                <p className="text-[11px] font-semibold uppercase tracking-[0.22em] text-violet-400/80">
                  Welcome
                </p>
                <h1 className="text-[32px] font-semibold leading-[1.15] tracking-tight">
                  A private internet,
                  <br />
                  owned by the people who use it.
                </h1>
                <p className="text-[14px] leading-relaxed text-fg/50">
                  Nocturne routes your traffic through relays run by other
                  people, encrypts it end to end, and settles the bandwidth bill
                  on a public chain. No account, no logs, no subscription.
                </p>
              </div>

              <div className="grid grid-cols-3 gap-2 text-center">
                {[
                  { icon: Lock, label: "Encrypted" },
                  { icon: Github, label: "Open source" },
                  { icon: Globe2, label: "Peer to peer" },
                ].map(({ icon: Icon, label }) => (
                  <div
                    key={label}
                    className="rounded-md border border-fg/[0.07] bg-fg/[0.02] px-2 py-3"
                  >
                    <Icon size={16} className="mx-auto text-violet-400" />
                    <div className="mt-2 text-[11px] text-fg/55">{label}</div>
                  </div>
                ))}
              </div>

              <div className="rounded-md border border-fg/[0.07] bg-fg/[0.02] p-4">
                <div className="flex items-center gap-2 text-[12px] font-medium">
                  <ShieldCheck size={14} className="text-violet-400" />
                  Free, open source, and yours
                </div>
                <p className="mt-2 text-[12px] leading-relaxed text-fg/50">
                  No account, no telemetry, no subscription. Every line is
                  published, so you can read what runs and rebuild it yourself.
                  Relays are volunteers; the ledger only moves value between
                  people who chose to earn it.
                </p>
                <a
                  href="https://github.com/SSIT2051/Nocturne"
                  target="_blank"
                  rel="noreferrer"
                  className="mt-3 inline-flex items-center gap-1.5 text-[12px] text-violet-300 hover:text-violet-200"
                >
                  <Github size={13} /> Read the source
                </a>
              </div>

              <button
                type="button"
                onClick={() => setStep(1)}
                className="btn-primary w-full py-3"
              >
                Get started
                <ArrowRight size={16} />
              </button>
              <p className="text-center text-[11px] text-fg/30">
                Takes about a minute. Nothing leaves this device.
              </p>
            </section>
          )}

          {step === 1 && (
            <section className="space-y-7">
              <div className="space-y-3">
                <p className="text-[11px] font-semibold uppercase tracking-[0.22em] text-violet-400/80">
                  What you get
                </p>
                <h1 className="text-[26px] font-semibold leading-tight tracking-tight">
                  Secure, open source and free.
                </h1>
              </div>

              <div className="space-y-3">
                {[
                  {
                    icon: ShieldCheck,
                    title: "Secure by construction",
                    body: "X25519 handshake, ChaCha20-Poly1305 frames, and a relay that cannot read your traffic or your DNS.",
                  },
                  {
                    icon: Github,
                    title: "Open source, top to bottom",
                    body: "Client, relay and chain are public. Anyone can build, audit and run the network.",
                  },
                  {
                    icon: Sparkles,
                    title: "Free to use",
                    body: "No subscription and no account. Relays earn from the protocol, not from your card.",
                  },
                ].map(({ icon: Icon, title, body }) => (
                  <div
                    key={title}
                    className="flex gap-3 rounded-md border border-fg/[0.07] bg-fg/[0.02] p-4"
                  >
                    <Icon size={18} className="mt-0.5 shrink-0 text-emerald-400" />
                    <div>
                      <div className="text-[13px] font-medium">{title}</div>
                      <p className="mt-1 text-[12px] leading-relaxed text-fg/45">
                        {body}
                      </p>
                    </div>
                  </div>
                ))}
              </div>

              <div className="flex gap-2">
                <button
                  type="button"
                  onClick={() => setStep(0)}
                  className="btn-ghost px-3"
                  aria-label="Back"
                >
                  <ArrowLeft size={16} />
                </button>
                <button
                  type="button"
                  onClick={() => setStep(2)}
                  className="btn-primary flex-1 py-3"
                >
                  Continue
                  <ArrowRight size={16} />
                </button>
              </div>
            </section>
          )}

          {step === 2 && (
            <section className="space-y-7">
              <div className="space-y-3">
                <p className="text-[11px] font-semibold uppercase tracking-[0.22em] text-violet-400/80">
                  Optional
                </p>
                <h1 className="text-[26px] font-semibold leading-tight tracking-tight">
                  Earn NOCT while you browse?
                </h1>
                <p className="text-[13px] leading-relaxed text-fg/50">
                  Every megabyte you route is paid for. You can also share spare
                  bandwidth as a relay and earn from other people&apos;s traffic.
                  It is off by default and you can change this later in Settings.
                </p>
              </div>

              <div className="grid gap-3 sm:grid-cols-2">
                <button
                  type="button"
                  onClick={() => setWantsCrypto(true)}
                  className={`rounded-md border p-4 text-left transition-colors ${
                    wantsCrypto === true
                      ? "border-violet-400/60 bg-violet-500/10"
                      : "border-fg/10 bg-fg/[0.02] hover:border-fg/25"
                  }`}
                >
                  <Coins size={18} className="text-violet-400" />
                  <div className="mt-2 text-[13px] font-medium">
                    Yes, I want to earn
                  </div>
                  <p className="mt-1 text-[11px] leading-relaxed text-fg/45">
                    Adds a Crypto tab with your balance, boosts and payouts.
                  </p>
                </button>
                <button
                  type="button"
                  onClick={() => setWantsCrypto(false)}
                  className={`rounded-md border p-4 text-left transition-colors ${
                    wantsCrypto === false
                      ? "border-fg/40 bg-fg/[0.06]"
                      : "border-fg/10 bg-fg/[0.02] hover:border-fg/25"
                  }`}
                >
                  <ShieldCheck size={18} className="text-fg/60" />
                  <div className="mt-2 text-[13px] font-medium">
                    No, just the VPN
                  </div>
                  <p className="mt-1 text-[11px] leading-relaxed text-fg/45">
                    Keeps the app to one screen. Nothing about tokens is shown.
                  </p>
                </button>
              </div>

              <div className="flex gap-2">
                <button
                  type="button"
                  onClick={() => setStep(1)}
                  className="btn-ghost px-3"
                  aria-label="Back"
                >
                  <ArrowLeft size={16} />
                </button>
                <button
                  type="button"
                  disabled={wantsCrypto === null}
                  onClick={() => setStep(3)}
                  className="btn-primary flex-1 py-3"
                >
                  Continue
                  <ArrowRight size={16} />
                </button>
              </div>
            </section>
          )}

          {step === 3 && (
            <section className="space-y-6">
              <div className="space-y-2">
                <p className="text-[11px] font-semibold uppercase tracking-[0.22em] text-violet-400/80">
                  Your account
                </p>
                <h1 className="text-[24px] font-semibold leading-tight tracking-tight">
                  {mode === "new" ? "Create a secure identity" : "Restore your identity"}
                </h1>
                <p className="text-[13px] leading-relaxed text-fg/50">
                  No email and no password database. Your key is derived from a
                  recovery phrase that never leaves this device.
                </p>
              </div>

              <div className="flex gap-1 rounded-md border border-fg/10 bg-fg/[0.02] p-1 text-[12px]">
                {(
                  [
                    ["new", "Create new"],
                    ["restore", "I have a phrase"],
                  ] as const
                ).map(([value, label]) => (
                  <button
                    key={value}
                    type="button"
                    onClick={() => setMode(value)}
                    className={`flex-1 rounded px-3 py-1.5 font-medium transition-colors ${
                      mode === value ? "bg-fg/[0.08] text-fg" : "text-fg/45"
                    }`}
                  >
                    {label}
                  </button>
                ))}
              </div>

              <label className="block space-y-1.5">
                <span className="text-[11px] font-medium uppercase tracking-[0.14em] text-fg/40">
                  Display name (optional)
                </span>
                <input
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  placeholder="traveller"
                  className="w-full rounded-md border border-fg/10 bg-ink-900 px-3 py-2 text-sm outline-none focus:border-violet-400/60"
                />
              </label>

              {mode === "new" ? (
                <div className="space-y-2">
                  <div className="flex items-center justify-between">
                    <span className="text-[11px] font-medium uppercase tracking-[0.14em] text-fg/40">
                      Recovery phrase
                    </span>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() => setRevealed((value) => !value)}
                        className="flex items-center gap-1 text-[11px] text-fg/45 hover:text-fg/80"
                      >
                        {revealed ? <EyeOff size={12} /> : <Eye size={12} />}
                        {revealed ? "Hide" : "Reveal"}
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          navigator.clipboard?.writeText(phrase).catch(() => {});
                          setCopied(true);
                          setTimeout(() => setCopied(false), 1500);
                        }}
                        className="flex items-center gap-1 text-[11px] text-fg/45 hover:text-fg/80"
                      >
                        {copied ? <Check size={12} /> : <Copy size={12} />}
                        {copied ? "Copied" : "Copy"}
                      </button>
                    </div>
                  </div>
                  <div className="rounded-md border border-fg/10 bg-ink-900 p-3 font-mono text-[13px] leading-relaxed">
                    {revealed ? (
                      <div className="grid grid-cols-3 gap-x-3 gap-y-1.5">
                        {phrase.split(" ").map((word, index) => (
                          <span key={`${word}-${index}`} className="text-fg/75">
                            <span className="mr-1.5 text-fg/25">
                              {String(index + 1).padStart(2, "0")}
                            </span>
                            {word}
                          </span>
                        ))}
                      </div>
                    ) : (
                      <span className="text-fg/25">
                        •••••• •••••• •••••• •••••• •••••• ••••••
                      </span>
                    )}
                  </div>
                  <p className="text-[11px] leading-relaxed text-amber-500/80">
                    Write these twelve words down. Anyone who has them owns this
                    identity, and nobody can recover them for you.
                  </p>
                </div>
              ) : (
                <label className="block space-y-1.5">
                  <span className="text-[11px] font-medium uppercase tracking-[0.14em] text-fg/40">
                    Recovery phrase
                  </span>
                  <textarea
                    value={restorePhrase}
                    onChange={(event) => setRestorePhrase(event.target.value)}
                    rows={3}
                    placeholder="twelve words, in order"
                    className="w-full resize-none rounded-md border border-fg/10 bg-ink-900 px-3 py-2 font-mono text-[13px] outline-none focus:border-violet-400/60"
                  />
                </label>
              )}

              {error && (
                <p className="rounded-md border border-red-500/30 bg-red-500/10 px-3 py-2 text-[12px] text-red-300">
                  {error}
                </p>
              )}

              <div className="flex gap-2">
                <button
                  type="button"
                  onClick={() => setStep(2)}
                  className="btn-ghost px-3"
                  aria-label="Back"
                >
                  <ArrowLeft size={16} />
                </button>
                <button
                  type="button"
                  disabled={!canFinish || busy}
                  onClick={complete}
                  className="btn-primary flex-1 py-3"
                >
                  {busy ? "Creating…" : "Finish setup"}
                  <Check size={16} />
                </button>
              </div>
            </section>
          )}
        </div>

        <p className="mt-5 text-center text-[11px] text-fg/25">
          Nocturne never asks for an email, a phone number or a password.
        </p>
      </div>
    </div>
  );
}
