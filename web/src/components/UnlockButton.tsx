"use client";

import { KeyRound, Lock, X } from "lucide-react";
import { useState } from "react";

import { useSession } from "@/lib/session";

export function UnlockButton() {
  const { session, busy, error, unlock, lock } = useSession();
  const [open, setOpen] = useState(false);
  const [phrase, setPhrase] = useState("");
  const [account, setAccount] = useState("browse");

  const short = session
    ? `${session.address.slice(0, 10)}…${session.address.slice(-4)}`
    : null;

  if (session) {
    return (
      <div className="flex items-center gap-1">
        <span className="chip font-mono" title={session.address}>
          <Lock size={11} className="text-emerald-500" />
          {short}
        </span>
        <button
          type="button"
          onClick={lock}
          className="px-1 text-[11px] text-fg/40 hover:text-fg/70"
          title="Lock this session"
        >
          lock
        </button>
      </div>
    );
  }

  return (
    <>
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="chip border-fg/15 hover:bg-fg/[0.06]"
      >
        <KeyRound size={11} className="text-fg/50" />
        Unlock
      </button>

      {open && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
          <form
            onSubmit={async (event) => {
              event.preventDefault();
              if (await unlock(phrase, account)) setOpen(false);
            }}
            className="w-full max-w-sm rounded-md border border-fg/10 bg-ink-950 p-5"
          >
            <div className="flex items-start justify-between">
              <div>
                <h2 className="text-[15px] font-semibold text-fg">
                  Unlock your account
                </h2>
                <p className="mt-1 text-[12px] leading-relaxed text-fg/45">
                  Four random words. The node derives the key locally; nothing
                  is sent anywhere and nothing is stored.
                </p>
              </div>
              <button
                type="button"
                onClick={() => setOpen(false)}
                className="text-fg/35 hover:text-fg/70"
                aria-label="Close"
              >
                <X size={16} />
              </button>
            </div>

            <label className="mt-4 block text-[10px] uppercase tracking-[0.16em] text-fg/35">
              Phrase
            </label>
            <input
              type="password"
              value={phrase}
              onChange={(event) => setPhrase(event.target.value)}
              autoFocus
              autoComplete="off"
              spellCheck={false}
              placeholder="correct horse battery staple"
              className="mt-1 w-full rounded border border-fg/10 bg-fg/[0.03] px-2 py-1.5 font-mono text-[12px] text-fg outline-none focus:border-fg/25"
            />

            <label className="mt-3 block text-[10px] uppercase tracking-[0.16em] text-fg/35">
              Account
            </label>
            <input
              value={account}
              onChange={(event) => setAccount(event.target.value)}
              spellCheck={false}
              className="mt-1 w-full rounded border border-fg/10 bg-fg/[0.03] px-2 py-1.5 font-mono text-[12px] text-fg outline-none focus:border-fg/25"
            />

            {error && (
              <p className="mt-2 text-[11px] text-amber-600">{error}</p>
            )}

            <button
              type="submit"
              disabled={busy || phrase.trim().length < 12}
              className="btn mt-4 w-full justify-center disabled:opacity-40"
            >
              {busy ? "Deriving key…" : "Unlock"}
            </button>
            <p className="mt-2 text-center text-[10px] text-fg/30">
              Needs the local node on 127.0.0.1:8545
            </p>
          </form>
        </div>
      )}
    </>
  );
}
