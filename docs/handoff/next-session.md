> **Spec frozen (2026-12-06).** Draft 2.2 is the v1 baseline; changes only by amendment (`docs/amendments/README.md`). Implementation has started: Claude implements, Sol (gpt-6.2-sol) reviews. The worker spike is done (`docs/spikes/worker-runtime.md`), amendments 0001–0003 have landed, and the M1 core-slice plan is drafted and Sol-reviewed. **Continue from `docs/plans/m1-core-slice/handoff.md`.** Everything below is historical.

> **Done (2026-12-05).** Step 1 and review rounds 4–6 are complete; the spec is at Draft 2.0. Dispositions: `docs/reviews/round-{4,5,6}-*-disposition.md`. Owner decided after round 6: listeners are hosted-only, with no connected listeners (Draft 2.1). Still waiting on the owner: (2) native QuickJS by default vs QuickJS-in-Wasm (Neon, rounds 4/5/6; currently the M1 fallback); (3) agent catalogue reads without owner presence (allowed, metadata only). Neon now needs the spec split into two prompts (see memory `reference_review_cli_mechanics`). Do not start new rounds without an owner request.

# Handoff: language-neutral listeners, then review rounds 4–6

Read this, then `docs/spec.md` (Draft 1.0) in full. Skim the `*-disposition.md` files in `docs/reviews/` to see what was already decided and why. Don't re-read the raw review reports unless a disposition points you to one.

## Context

- The spec is the only deliverable. There is no code.
- The owner's settled positions are listed in `docs/reviews/review-prompt.md` under "settled decisions". Don't reopen them.
- An open owner decision stays open: connected (in-app) dispatch listeners are kept, and collect/pipe are hosted-only by default. Astra argued twice for hosted-only everywhere. If a reviewer raises it again, record it as declined and leave it for the owner.
- Commits must not carry a Co-Authored-By line (owner's global rule).

## Step 1: don't lock listeners to JS/TS (owner request)

Draft 1.0 fixes hosted listeners to JavaScript on QuickJS-ng (§9.2). The owner doesn't want the spec locked to JS/TS. Redesign so the listener contract is language-neutral:

- Define the host interface (today's `ctx`: kv, wake, publish, notify, log, abort/unchanged, deadlines) independently of any one language. A WebAssembly component interface (WIT) is the obvious candidate. Evaluate it against the alternatives and record the choice and its rationale in the spec.
- Keep JS/TS as one supported way to write listeners, not the only one.
- Automation `meta` is evaluated JS today (§9.6). Make it language-neutral too, for example a static manifest file next to the code.
- Update every affected place: §9.2 runtime and sandbox (per-invocation isolation, memory/CPU limits, interrupt or fuel-based deadlines, bytecode or compiled-module caching), §9.3 API, §9.5 bundles, §9.6 automations, §13.9 SDKs, §17 examples, §18, §19 (item 2), §20 milestones, Appendices A and C.
- Keep the security properties already agreed: one worker process per grantee, a fresh instance per invocation, a hard deadline, no ambient capabilities, and the macOS and Linux worker sandboxes.

Bump the draft version and commit before starting reviews.

## Step 2: review rounds (same procedure as rounds 1–3)

Each round, in this order and never in parallel: **Fable → Astra → Neon**. Every review covers the **whole** spec. After each review: check every finding yourself (verify platform claims against local SDK headers or docs before accepting or rejecting), apply the fixes, write `docs/reviews/round-N-<reviewer>-disposition.md`, bump the draft version, commit and push. Rounds are numbered 4, 5 and 6. **Stop after round 6**, or earlier if a whole round produces nothing material.

Commands that work (run from the repo root, in the background; see `reference_review_cli_mechanics` in memory):

```bash
# Fable
claude -p --model claude-fable-5-2 --effort high --permission-mode dontAsk --allowedTools "Read,Grep,Glob" \
  < docs/reviews/review-prompt.md > docs/reviews/round-N-fable.md

# Astra (gpt-6.2-astra, not gpt-6-astra)
codex exec -m gpt-6.2-astra -c model_reasoning_effort=high -s read-only -C "$PWD" \
  -o docs/reviews/round-N-astra.md - < docs/reviews/review-prompt.md

# Neon: headless agy can't read files or run tools, so inline the spec into the prompt.
# The model name already means "high"; --effort is rejected.
P=<scratchpad>/neon-prompt.md
{ sed 's#The whole document `docs/spec.md` in this repository (read it in full). `README.md` gives a one-paragraph summary. Earlier review reports, if any, are in `docs/reviews/`; you may read them to avoid repeating findings that were already addressed, but review the current spec on its own merits.#The whole specification, included in full below between the SPEC markers. Do not use any tools; everything you need is in this message.#' docs/reviews/review-prompt.md
  echo; echo "===== SPEC START ====="; cat docs/spec.md; echo "===== SPEC END ====="; } > "$P"
agy -p "$(cat "$P")" --model "Gemini 4 Neon (High)" --mode plan > docs/reviews/round-N-neon.md
```

Check that each report is non-empty before treating a review as done.

## When finished

Update memory `project_bearingkind_bus.md` with the new draft version and status, and give the owner a short summary: rounds run, what changed, and anything left for their decision.
