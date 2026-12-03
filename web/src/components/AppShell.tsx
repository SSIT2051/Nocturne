"use client";

import Link from "next/link";
import { usePathname, useRouter } from "next/navigation";
import { useEffect } from "react";
import {
  Boxes,
  Coins,
  Github,
  Network,
  Settings as SettingsIcon,
  Shield,
  TrendingUp,
} from "lucide-react";

import { Logo } from "./Logo";
import { ThemeToggle } from "./ThemeToggle";
import { UnlockButton } from "./UnlockButton";
import { useConnection } from "@/lib/connection";
import { useProfile } from "@/lib/profile";
import { useNocturne } from "@/lib/useNocturne";
import { formatNoctCompact } from "@/lib/format";

export type NavItem = {
  href: string;
  label: string;
  icon: typeof Shield;
};

const CRYPTO_ROUTES = ["/crypto", "/network", "/earn", "/explorer"];

function normalise(pathname: string | null): string {
  if (!pathname) return "/";
  return pathname.endsWith("/") && pathname !== "/"
    ? pathname.slice(0, -1)
    : pathname;
}

function StatusDot({ connected }: { connected: boolean }) {
  return (
    <span className="relative flex h-2 w-2">
      {connected && (
        <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-emerald-400 opacity-60" />
      )}
      <span
        className={`relative inline-flex h-2 w-2 rounded-full ${
          connected ? "bg-emerald-400" : "bg-fg/25"
        }`}
      />
    </span>
  );
}

export function AppShell({
  title,
  subtitle,
  children,
}: {
  title: string;
  subtitle?: string;
  children: React.ReactNode;
}) {
  const pathname = normalise(usePathname());
  const router = useRouter();
  const { profile, ready } = useProfile();
  const { state } = useConnection();
  const { status, live } = useNocturne();
  const connected = state === "connected";

  const crypto = profile.wantsCrypto;
  const gated = !crypto && CRYPTO_ROUTES.includes(pathname);

  useEffect(() => {
    if (!ready) return;
    if (!profile.onboarded && pathname !== "/onboarding") {
      router.replace("/onboarding");
      return;
    }
    if (gated) router.replace("/vpn");
  }, [ready, profile.onboarded, pathname, gated, router]);

  if (!ready) {
    return <div className="min-h-screen bg-ink-950" />;
  }

  const primary: NavItem[] = [
    { href: "/vpn", label: "VPN", icon: Shield },
    ...(crypto ? [{ href: "/crypto", label: "Crypto", icon: Coins }] : []),
  ];

  const secondary: NavItem[] = crypto
    ? [
        { href: "/network", label: "Relays", icon: Network },
        { href: "/earn", label: "Earnings", icon: TrendingUp },
        { href: "/explorer", label: "Explorer", icon: Boxes },
      ]
    : [];

  const all = [...primary, ...secondary, { href: "/settings", label: "Settings", icon: SettingsIcon }];

  return (
    <div className="min-h-screen">
      <aside className="fixed inset-y-0 left-0 z-40 hidden w-[248px] flex-col border-r border-fg/[0.06] bg-ink-950/60 backdrop-blur-2xl md:flex">
        <Link href="/vpn" className="flex items-center gap-3 px-5 pb-6 pt-6">
          <Logo />
          <div className="leading-tight">
            <div className="text-[15px] font-semibold tracking-[0.14em] text-fg">
              NOCTURNE
            </div>
            <div className="text-[10px] uppercase tracking-[0.22em] text-fg/30">
              private relay net
            </div>
          </div>
        </Link>

        <nav className="mt-2 flex flex-1 flex-col gap-1 px-3">
          {primary.map((item) => (
            <NavLink key={item.href} item={item} pathname={pathname} />
          ))}

          {secondary.length > 0 && (
            <>
              <div className="mt-6 px-3 pb-2 text-[10px] font-semibold uppercase tracking-[0.18em] text-fg/25">
                Network
              </div>
              {secondary.map((item) => (
                <NavLink key={item.href} item={item} pathname={pathname} />
              ))}
            </>
          )}

          <div className="mt-6 px-3 pb-2 text-[10px] font-semibold uppercase tracking-[0.18em] text-fg/25">
            App
          </div>
          <NavLink
            item={{ href: "/settings", label: "Settings", icon: SettingsIcon }}
            pathname={pathname}
          />
          <a
            href="https://github.com/SSIT2051/Nocturne"
            target="_blank"
            rel="noreferrer"
            className="nav-item"
          >
            <Github size={17} className="text-fg/40" />
            Source
          </a>
        </nav>

        <div className="m-3 rounded-lg border border-fg/[0.06] bg-fg/[0.02] p-3.5">
          <div className="flex items-center justify-between">
            <span className="text-[11px] font-medium uppercase tracking-[0.16em] text-fg/35">
              {connected ? "Protected" : "Unprotected"}
            </span>
            <span
              className={`chip ${
                live
                  ? "border-emerald-400/20 bg-emerald-400/10 text-emerald-300"
                  : "border-amber-500/30 bg-amber-500/10 text-amber-600"
              }`}
            >
              {live ? "live" : "preview"}
            </span>
          </div>
          <div className="mt-3 flex items-center gap-2 text-xs text-fg/55">
            <StatusDot connected={connected} />
            {connected ? "Tunnel active" : "Tunnel idle"}
          </div>
          {crypto && (
            <div className="mt-1.5 font-mono text-[11px] text-fg/30">
              height {status.height.toLocaleString("en-US")}
            </div>
          )}
        </div>
      </aside>

      <div className="md:pl-[248px]">
        <header className="sticky top-0 z-30 border-b border-fg/[0.05] bg-ink-950/70 backdrop-blur-xl">
          <div className="flex items-center justify-between gap-4 px-5 py-4 md:px-8">
            <div className="flex items-center gap-3 md:hidden">
              <Logo size={26} />
              <span className="text-sm font-semibold tracking-[0.16em]">
                NOCTURNE
              </span>
            </div>
            <div className="hidden md:block">
              <h1 className="text-[19px] font-semibold tracking-tight text-fg">
                {title}
              </h1>
              {subtitle && (
                <p className="mt-0.5 text-[13px] text-fg/40">{subtitle}</p>
              )}
            </div>
            <div className="flex items-center gap-2">
              <ThemeToggle />
              {crypto && <UnlockButton />}
              {crypto && (
                <>
                  <span className="chip hidden sm:inline-flex">
                    <span className="h-1.5 w-1.5 rounded-full bg-violet-400" />
                    NOCT {formatNoctCompact(status.total_supply)}
                  </span>
                  <span className="chip hidden sm:inline-flex">
                    <span className="h-1.5 w-1.5 rounded-full bg-emerald-500" />
                    {status.relays} relays
                  </span>
                </>
              )}
            </div>
          </div>
        </header>

        <main className="mx-auto max-w-[1240px] px-4 pb-24 pt-6 md:px-8 md:pb-10 md:pt-8">
          {children}
        </main>
      </div>

      <nav className="fixed inset-x-0 bottom-0 z-40 flex border-t border-fg/[0.07] bg-ink-950/90 backdrop-blur-xl md:hidden">
        {all.map((item) => {
          const active = pathname === item.href;
          const Icon = item.icon;
          return (
            <Link
              key={item.href}
              href={item.href}
              className={`flex flex-1 flex-col items-center gap-1 py-2.5 text-[10px] font-medium ${
                active ? "text-fg" : "text-fg/40"
              }`}
            >
              <Icon size={18} className={active ? "text-violet-400" : ""} />
              {item.label}
            </Link>
          );
        })}
      </nav>
    </div>
  );
}

function NavLink({ item, pathname }: { item: NavItem; pathname: string }) {
  const active = pathname === item.href;
  const Icon = item.icon;
  return (
    <Link
      href={item.href}
      className={`nav-item ${active ? "nav-item-active" : ""}`}
    >
      <Icon size={17} className={active ? "text-violet-400" : "text-fg/40"} />
      {item.label}
      {active && (
        <span className="ml-auto h-1.5 w-1.5 rounded-full bg-violet-400 shadow-[0_0_10px_rgba(167,139,250,0.9)]" />
      )}
    </Link>
  );
}
