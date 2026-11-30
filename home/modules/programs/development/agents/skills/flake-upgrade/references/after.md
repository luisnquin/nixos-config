# After the switch

## Overlays

Review the overlays whose package changed in the closure diff, plus any pin, in `overlays/` and `modules/overlays/`.

| finding | verdict |
|---|---|
| pin at or below upstream | drop the pin, keep its patches |
| patch merged upstream | drop the patch |
| version gate now always false | drop the block |
| override equal to upstream's default | drop it |
| local package now in nixpkgs | use nixpkgs |
| own feature, or upstream still broken | keep, and say why |

Prove each drop by building without it.

## News

1. **Measure.** Compare the `flake.lock` revs and run `nix store diff-closures` old vs new.
2. **Research in parallel**, one subagent per area: nixpkgs release notes, `home-manager news`, nix-darwin, and each other moved input.
3. **Filter.** Grep the repo for every finding and drop what the user does not use.
4. **Security.**
   - Run `nix run nixpkgs#vulnix -- <new closure>` (on the Mac for darwin) and diff it against the old closure.
   - Name the pins that hold a package below a fix.
   - List the CVE fixes the bump brought in (grep release notes and commit titles for `CVE-`).
5. **Report numbered items**, each with file:line and an action, in these groups:
   - **Security**
   - **Worth doing:** overlay drops, renamed options, upstream options that replace local config.
   - **Check once:** major jumps; breaking changes in systemd, the kernel or nvidia.
   - **Cleanup**
   - **FYI:** a one-line version list.
   - **Not checked**
6. Apply only the numbers the user picks, then rebuild.
