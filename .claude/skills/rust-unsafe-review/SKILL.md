---
name: rust-unsafe-review
description: >
  Use when asked to review, audit or check `unsafe` Rust: FFI (Win32, libc, C
  libraries), raw pointers, `unsafe impl Send/Sync`, `MaybeUninit`,
  `transmute`, `static mut`, unions, unsafe traits, macros that hide unsafe,
  or a fix made to such code. Phrases: "review the unsafe", "unsafe audit",
  "is this sound", "soundness review", "check the SAFETY comments", "can safe
  code cause UB", "review this FFI", "review the unsafe fixes",
  /rust-unsafe-review.
argument-hint: "[soundness|ffi|ownership|threads|callbacks|resiliency|surface|performance|fixes] [path|crate|commit|range|diff|all]"
---

# Rust unsafe review

Review `unsafe` Rust as the person who must explain the crash. A SAFETY
comment is a claim to test, not evidence. Review only: change no code unless
the user asks for fixes.

## Input

The arguments are the text after the skill name (shown as an `ARGUMENTS:`
line), in any order. Each word from the focus table is a focus; several may be
given, and the report groups findings by them. Anything else is the target.

| Target | Means |
|---|---|
| a path or crate name | every unsafe site in it, plus the safe code that reaches it |
| a commit or range (`abc123`, `main..HEAD`) | what it changed, plus every unsafe site the change can affect |
| `diff` | the uncommitted changes |
| `all` | the whole repository |

No target: the uncommitted changes if they touch Rust, else the last commit.
No focus: every focus except `performance`, with `soundness` first. Say in
the report which focus and target were used.

| Focus | Covers | Example |
|---|---|---|
| `soundness` | Can safe code reach undefined behaviour? `unsafe fn` contracts, pointer validity, aliasing, alignment, initialisation, bounds, `transmute`, unions, `static mut` | `/rust-unsafe-review soundness crates/net` |
| `ffi` | Each foreign call against its documented contract: arguments, buffer sizes, string termination, who frees what, how failure is returned | `/rust-unsafe-review ffi src/platform/windows.rs` |
| `ownership` | Double free, leak, use after free, drop order, `ManuallyDrop`, `from_raw` and `into_raw` pairs, lifetimes a raw pointer escapes | `/rust-unsafe-review ownership HEAD~3..HEAD` |
| `threads` | `unsafe impl Send/Sync`, auto traits that hold by accident, thread-bound handles, thread-locals, fork and exec, signal safety | `/rust-unsafe-review threads all` |
| `callbacks` | Code the foreign side calls: panics crossing `extern`, reentrancy, borrows held across a call out, pointers that arrive as integers | `/rust-unsafe-review callbacks src/hook.rs` |
| `resiliency` | Failure and change at run time: partial setup, remembered first failures, blocking calls, reused ids, silent death, teardown | `/rust-unsafe-review resiliency crates/watch` |
| `surface` | Is the unsafe needed and small? Safe replacements, types that could enforce a comment, lint setup, allow scopes | `/rust-unsafe-review surface all` |
| `performance` | Cost of the unsafe paths and what wraps them, with how often each runs | `/rust-unsafe-review performance src/list.rs` |
| `fixes` | A change that claims to fix unsafe code: does it fix the case, and what new case does it open? | `/rust-unsafe-review fixes main..fix/unsafe` |

## Method

1. **Read the project's rules first**: its agent instructions, contributing
   notes and lint configuration. They decide how to search, what may be run
   and what counts as a finding there. They override this skill.
2. **List every site.** Search for `unsafe`, `extern`, `static mut`,
   `transmute`, `MaybeUninit`, `assume_init`, `union`, `from_raw`,
   `no_mangle` and `macro_rules!` bodies that contain any of them. A lint
   that denies unsafe code does not see unsafe inside another crate's macro.
3. **Read whole files, not hunks.** For each site read the safe code around
   it, every safe function that wraps it, each caller of an `unsafe fn`, and
   each `Drop`. Soundness is decided by the safe code that can reach the
   block.
4. **Check each claim against the source of truth.** For every call, read the
   API's documented preconditions and its failure return. For a binding
   crate, open the wrapper in the dependency's source: does it return a
   `Result`, a raw value, null, minus one? Then check the code tests for
   exactly that. For a dependency's own type (a handle owner, a guard) read
   its `Drop`, its `Send` and `Sync` impls and its `Deref`.
5. **Attack it.** For each block and wrapper, try to build a sequence of
   calls, messages, thread timings or failures that breaks it. Use the
   checklist below.
6. **Keep only findings with a concrete case**: this input or sequence leads
   to this wrong result. No case, no finding. Confirm by running something
   small when the project allows it. Otherwise mark it reasoned. When a check
   needs a real OS object, create your own and verify it is yours (for a
   window, compare its process id) before acting on it.

For `fixes`: list each earlier finding, replay its exact case against the new
code, then look for the same bug in sibling code the fix did not touch.

## Checklist

**Contracts**
- Can a safe function, public or private, be called so that its unsafe block
  breaks? Then it should be `unsafe fn`, or check its input.
- Does each `# Safety` section list every precondition? Does each call site's
  comment show that it meets each one?
- Does a macro write the `unsafe` for the caller? Then the caller made no
  promise. Ask where else the macro can be used.

**Pointers and memory**
- Provenance, alignment, initialisation, bounds. A reference made from a raw
  pointer claims the whole type, padding included.
- A length the foreign side wrote back: is it checked before it slices?
- Who frees it, with which allocator, exactly once, on every early return?

**Threads**
- Is a type `!Send` on purpose (a marker field) or only because a dependency
  happens to hold a raw pointer? An upgrade can change the second kind.
- Does "is it ready on this thread" also say yes for state another thread
  owns and can tear down?
- Between fork and exec: nothing that allocates or locks.

**Callbacks and teardown**
- What runs if the callback is entered again while it runs? Dropping the
  second event is a bug too.
- Where is user code (a closure, and what it captured) dropped? Inside a
  borrow, inside an `extern` function or during thread-local destruction, a
  panic becomes an abort. Trace the drop site of every stored callback.
- Drop order across fields, tuples and thread-locals. Unregister before
  destroy.

**Resiliency**
- Setup that fails halfway: is every earlier step undone, in order?
- Is a first failure cached for the life of the process?
- Can an outside party end it (a message anyone may send, a handle anyone
  may close), and can the owner tell that it ended?
- Which calls can block on another process, and what joins on that thread?
- Reused ids: handles, pids, thread ids. Is each pinned or re-checked?
- Is an error swallowed where the caller would act on it?
- Does one event from the system arrive twice by two routes?

## Traps for the reviewer

Each of these has produced a wrong review.

- **"Harmless today."** Before writing it, name where each value involved is
  dropped and on which thread, and what happens if that drop panics. A
  handle kept outside its wrapper type skips the wrapper's cleanup.
- **A fix is new code.** For each suggested or applied fix ask what it now
  does on every path. Enabling a resource on a thread makes every call that
  was skipped without it start to run, with its cost and its ways to hang.
- **A second pass finds what the first called sound.** Re-read the "found
  sound" list as an attacker before the report goes out.
- **Trusting the comment or the commit message.** Check each claim made in
  them, and report those that claim more than the code does.
- **Measuring through another language's bindings** inflates per-call cost.
  Say how each number was taken, and call an estimate an estimate.
- **Padding.** If there is little to find, say so in one line.

## Report

Plain English, short sentences. Start with two or three sentences on what
the code or change does and the verdict. Then findings, ranked by severity
and numbered. If no focus was given, group them as safety, resiliency and
performance.
Every finding has:

- **Where:** `file:line`
- **What is wrong**, in plain English
- **The case:** the concrete sequence that goes wrong
- **Smallest fix**, and what that fix could break
- **New or old:** introduced by the change under review, or there before
- **Evidence:** confirmed (say how) or reasoned

For `fixes`, give one line per earlier finding: fixed, partly fixed or not
fixed.

End with three short lists: what was checked and found sound, what was not
checked and why, and for a re-review which earlier findings or fixes were
wrong.
