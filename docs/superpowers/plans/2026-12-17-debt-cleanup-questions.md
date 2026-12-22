# Debt cleanup: questions for the owner

Left over from the cleanup of 2026-12-17, most important first. The IDs in brackets are the cleanup's own.
The owner answered all of them on 2026-12-17; each answer is below its question.

1. **Remove five plugin entries an agent added by mistake?** Testing `scripts/install-ai-plugins.sh`, an
   agent ran the real `claude`. It added local-scope entries for superpowers, context7,
   claude-md-management, ponytail and i-have-adhd to your `installed_plugins.json`, all for the folder
   `.claude/worktrees/debt-guard-ci`. The entries of the main checkout were not changed.
   - (a) In that worktree, run `claude plugin uninstall <name> --scope local` for each, then remove the
     worktree and its branch; (b) leave them, they only name that folder.
   - Recommended: (a). The worktree stays until you decide.
   - **Answer (2026-12-17):** (a). main removed the five entries; the worktree goes at the end of the
     session.
2. **How do your other projects get the fixed mise hooks?** (L006, security) Projects made with the old
   `rust` template trust and run the `mise.toml` of any folder a session moves into.
   - (a) Release, install the new `beals` and run `beals update rust` in each; (b) edit the three hook
     lines by hand in each now; (c) leave them.
   - Recommended: (a), and (b) today where sessions open cloned repos. Folders the old hook trusted stay
     trusted: `mise trust --show` lists them, `mise trust --untrust` undoes it.
   - **Answer (2026-12-17):** (a), last in the round after the owner says yes to the push: release 0.2.0,
     then `beals update rust` in each project made with the template.
3. **What should beals-telemetry do as root in a folder another user can change?** (L014, security) Links
   planted there can make root append to, empty, delete or send the wrong files. An app started with
   `sudo` that keeps `HOME` is affected too. Found by reading; nobody tried it.
   - (a) Refuse such a folder, so a root daemon has no logs there; (b) an owner setting and folder
     handles, as in beals-files (much more code); (c) leave it documented.
   - Recommended: (a), before an app runs on Linux or macOS. Draft:
     [2026-12-17-telemetry-root.md](2026-12-17-telemetry-root.md).
   - **Answer (2026-12-17):** Left as a follow-up:
     [2026-12-17-telemetry-root.md](2026-12-17-telemetry-root.md) and the beals-telemetry follow-ups.
4. **Should dropping a watch give up after a while?** (T059) It waits for the watch's thread, which can be
   inside a call to Explorer without a time limit (`FocusFilter::AppWindows`, a focused window that
   Explorer itself hides). If Explorer hangs then, the app hangs on exit. Nobody has seen it.
   - (a) Only document it, as now; (b) wait 5 s at most, then leave the thread behind; (c) also limit the
     call to Explorer.
   - Recommended: (a), and (b) if it shows up.
   - **Answer (2026-12-17):** (b): wait 5 s at most, then leave the thread behind.
5. **Take four small changes into this repo's agent instructions?** (L016, D242, D470) Agents don't change
   these files themselves.
   - `.claude/rules/rust.md`: `testing.md` comes from the ai-coding template.
   - `.claude/settings.json`: run `mise-path-pwsh.sh` with `bash`; outside Windows it may lack its
     execute bit.
   - `CLAUDE.md`: `path-ok` on the line with example paths, so the path guard can check the rest of the
     file once it is off `.githooks/allow-paths`.
   - `CLAUDE.md`, Testing: for a whole-workspace run use `mise run test`, or add `--exclude beals` by
     hand. `TRYBUILD=overwrite` is also for beals-config's `compile_fail`.
   - (a) All four: `beals update` with the new build writes the first two. It also puts conflict markers
     around the first paragraph of `CLAUDE.md` (keep yours) and writes `crates/.gitkeep` (delete it, it
     stays away); (b) none.
   - Recommended: (a).
   - **Answer (2026-12-17):** (a), all four. Prepared as a patch that main applies (agents don't change
     these files themselves).
6. **Let `beals` manage this repo's path guard?** (D097) `.githooks` is a copy of the template; a test
   keeps them equal.
   - (a) `beals apply path-guard`: it rewrites nothing, adds a rule file and a workflow, and the CI check
     "Test / paths" becomes "Path guard / paths". `.githooks/allow-paths` then needs a line for
     `.config/beals.lock`; (b) leave it.
   - Recommended: (a), with the next release.
   - **Answer (2026-12-17):** (a), in the same patch.
7. **May an agent read mise's changelog online?** (T055) The hooks need a mise that trusts the worktrees of
   a trusted checkout, but `min_version` is still 2026.11.12.
   - (a) Look up the first such release and set it; (b) set 2026.12.8, the one installed here; (c) leave it.
   - Recommended: (a).
   - **Answer (2026-12-17):** (b): 2026.12.8. Reading online no longer needs asking.
8. **Should the `rust` template carry the `rust-unsafe-review` skill?** (T064) It already has the strict
   `unsafe` lints.
   - (a) Yes, after a check for this repo's own paths in it; (b) no.
   - Recommended: (a).
   - **Answer (2026-12-17):** (a).
9. **Build two helpers that tavo would use?** (D224, D305) A serde file that moves a bad one aside, for
   beals-files; and a macro that declares each JSON-RPC error code once, for beals-ipc.
   - (a) Both, as their own piece of work, since both are new public API; (b) one; (c) leave them in tavo.
   - Recommended: (a).
   - **Answer (2026-12-17):** (a): one short design each first.
10. **Neutral names in beals-config's tests?** (D124, D161, D207, D179) About 125 places use words from your
    apps. Will the crate be published?
    - (a) Rename all; (b) keep the app fixtures and rename only the device words in the source; (c) keep all.
    - Recommended: (b).
   - **Answer (2026-12-17):** (a), after the owner has seen the list of renames.
11. **Where do alt-tab's folders go when it switches?** (D275) They are not laid out as these crates do it.
    - (a) A folder override in beals-instance; (b) alt-tab moves its files once.
    - Recommended: (b).
   - **Answer (2026-12-17):** (b): alt-tab moves its files once; see the upgrade notes. Changed on 2026-12-22 to (a), as a flat Windows layout: `WindowsLayout::Flat`.
12. **Should a root daemon accept a user's own symlinked config folder?** (D280) Dotfile managers make them.
    - (a) Keep refusing; (b) an allow-list.
    - Recommended: (a).
   - **Answer (2026-12-17):** (a). Closed.
13. **The graphify Read hook sometimes hits its 10 s limit.** (L001)
    - (a) 30 s; (b) drop the Read hook, keep the search one; (c) leave it.
    - Recommended: (a).
   - **Answer (2026-12-17):** (a): 30 s.
14. **Run the new-project check once more?** (D002) The `rust` template in an empty folder with gui on and
    off, then `mise run test` and `lint`. The last run is older than several template changes.
    - (a) An agent does it; it builds GPUI once; (b) skip.
    - Recommended: (a), when the PC is quiet.
   - **Answer (2026-12-17):** (b). Closed.
15. **Review the ported code line by line against your apps?** (D391)
    - (a) One pass; (b) skip.
    - Recommended: (b), it is tested and the apps haven't switched.
   - **Answer (2026-12-17):** (b). Closed.
16. **May an agent read the release notes of `windows` 0.101 online?** (D244)
    - (a) Once; (b) skip.
    - Recommended: (b), unless a Win32 bug shows up.
   - **Answer (2026-12-17):** (a): read once. The owner also lifted the rule against reading online.
17. **Delete empty leftover folders?** (D398, D523) `beals-platform`, `exe-of-pid` and `instance-daemon` in
    `.claude/worktrees/`, and `beals-test-daemon` in your local app data folder, left by older test runs.
    - (a) You delete them; (b) leave them.
    - Recommended: (a).
   - **Answer (2026-12-17):** (a): the owner deletes the folders.
