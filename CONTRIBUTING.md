# Contributing to Nocturne

Thanks for looking. Nocturne is a hobby project with production ambitions, so
the bar is "correct and explained", not "big".

## Before you start

- Open an issue for anything larger than a typo. It saves us both a rewrite.
- Read [docs/protocol.md](docs/protocol.md) and [docs/threat-model.md](docs/threat-model.md)
  before touching the tunnel or the ledger.
- Never commit a key, a phrase, a token or a `profile.json`.

## Setting up

```bash
rustup toolchain install stable
cargo test --workspace --exclude nocturne-desktop
```

`nocturne-desktop` needs WebKitGTK and GTK on Linux:

```bash
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev
```

The end-to-end check runs a real devnet, unlocks a wallet, buys a token and
carries a request through a relay:

```bash
./scripts/verify.sh
```

## What a good pull request looks like

1. **One idea.** A bug fix and a refactor in the same branch is two PRs.
2. **A test that fails without the change.** Bug fixes get a regression test;
   new behaviour gets a test that describes it.
3. **Measured claims.** If you say something is faster, paste the numbers and
   how you got them.
4. **Honest limits.** If it does not cover IPv6, packet loss or Android, say so
   in the description. A doc that lists what is untested is worth more than one
   that implies everything is.

## Style

- `cargo fmt` and `cargo clippy --workspace` before pushing.
- Comments explain *why*. The code already says what.
- Errors should tell the operator what to do next.
- No new dependency without a reason in the PR description.

## Commit messages

A short imperative subject, then a body that explains the problem and the
trade-off. Reference the issue if there is one.

```
fix(chain): credit an address that has never held funds

credit() returned InsufficientBalance when the recipient had no account
entry, so every first-time transfer failed with a misleading error.
```

## Security

Do not open a public issue for a vulnerability. Email the maintainer, or use
GitHub's private vulnerability reporting. Give a reproduction and the version
you tested.

## Sign-off

By contributing you agree your work is licensed under the MIT license in
[LICENSE](LICENSE), and you certify you wrote it or have the right to submit it.

---

Maintained by **Tahmid Ibrahim**.
