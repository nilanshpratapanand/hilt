# Hilt Guide: fool-proof modding that works with weak and free models (plan, 1 Dec 2026)

Status: plan; G1 (KB importer) built and tested, G2 not started. Nothing here was run on your PC. Evidence labels: **Verified** (read in a repo or doc this session), **Reported** (third-party page, not checked against the provider), **Inferred** (my conclusion), **Unverified** (not checked).

## 0. The idea in one paragraph

Hilt's Rust core does every risky thing (install, backup, undo, launch, read logs). The AI, even a small free model, never touches files. It only picks from a short menu of typed actions, code validates each pick, and a mechanical test runs after each step. Knowledge lives in data (recipes, a symptom table, imported field notes), not in the model's memory. With no API key Hilt still works through the same recipes. A key adds explanation, diagnosis and handling of unfamiliar games.

## 1. What each source gave us

| Source | What it really is | Take | Leave |
|---|---|---|---|
| universal-modder (commit a34eae7, 18 Nov 2026, MIT) | Skills, a Python CLI (`um`) and a field-note knowledge base for strong coding agents with a shell. **Verified** | The loop (`skills/mod-any-game/SKILL.md`); KB note format (`knowledge/TEMPLATE.md`); safety rules (`references/safety.md`); oracles and the 3-failure circuit breaker; backups with size+sha1 manifests where restore is itself undoable (`um/backup.py`); publish lint with secret patterns (`um/publish.py`); scan tables for engines, loaders, anti-cheat (`um/scan.py`) | Its assumption of a strong agent with a free shell and a 193-line skill. The repo has no weak-model path. It is a CLI, not a manager with a UI |
| KB inside it | 395 notes today: 300 game, 95 technique, 167 games, 205 marked `working`. Two GTA entries (GTA V passthrough, GTA IV re-update). **Verified** | Offline index for recon and gotchas | Their note says to name agent and model, which conflicts with your no-AI-attribution rule (see §12) |
| SIGAME (commit ecef452, 28 Nov 2026, MIT) | A 18.8k-line PowerShell Windows optimizer. **Not a mod manager, no LLM at runtime.** **Verified** | Restore point + per-change backup + Undo; `presets/catalog.json` shape (Match regex, DetectPath, Version, Undo flag); "guard" that re-reads settings and reports drift; before/after measurements; mock switches for tests | Default "Max FPS" mode (CPU mitigations off, VBS off, Defender exclusions on game folders, `bcdedit`). Its README admits these are security trade-offs. Also telemetry on by default and unsigned scripts |
| Universal Modder video | Walkthrough of the repo. Its "78 notes" is old; the repo now has 395 | Install flow, "search KB first", "ask human before PR" | |
| NMM video | Short SEO-style clip ending in an ad for a paid file-opener. Claims about the NMM file format are **Unverified** and I found no source | Only two requirements: legacy-manager importers, and identify files by content, not extension | Don't integrate the advertised tool |
| Your GTA V session | The best source: real failures with real fixes (§7) | Most of the new features | |
| Hilt docs in this project | Transactional deploy, catalog, detect, memory engine already designed or built | Build on them, don't reinvent | |

## 2. Design principles

1. **Code acts, model chooses.** No raw shell, no free file writes, no registry, no kill-by-name for the model.
2. **Data before model.** If a recipe or symptom entry exists, no model call is needed.
3. **A mechanical test after every step.** Um's own note says a strong oracle buys more than a strong model, and that cheap models became reliable once the verdict was mechanical.
4. **One change, one check, one checkpoint.** Failure rolls back to the last good checkpoint.
5. **Undo works offline and without the AI.**
6. **Ask, don't guess.** Ambiguous input gets one question with 2–4 options. Gibberish does nothing.
7. **Honest status words.** Every mod shows Installed / Loaded / Working / Unverified. Installed is not loaded (GTA IV note: an ASI loader renamed `xlive.dll` was never loaded on the Complete Edition, so no mod ran).

## 3. Invariants (each becomes an automated test)

| # | Invariant |
|---|---|
| I1 | Every write to a game folder goes through the journal (write-ahead, crash-safe). Hilt's own audit found today's install is not crash-safe, so this builds on Phase 2 of the master spec |
| I2 | A checkpoint exists before the first change: files Hilt will touch, saves, config. Restore verifies hashes before writing |
| I3 | The model can only produce actions from the current state's allowed list. Arguments are checked against inventory: mod ids must exist, paths must resolve inside the game folder, no `..`, no junction escapes |
| I4 | `apply` needs a user approval token for that exact plan. The model cannot mint one |
| I5 | Anti-cheat detected means all mod actions are refused (exists in `detect.rs` and the catalog validator) |
| I6 | Hilt never adds an antivirus exclusion, restores a quarantined file, or disables protection. It explains and hands the decision to the user |
| I7 | Same failure twice means stop and show a root-cause card, not a third retry |
| I8 | After rollback, the game folder equals the checkpoint byte for byte (hash compare) |
| I9 | Any advice naming a key, path or setting carries an evidence id from a tool result. No evidence means it is labelled unverified |
| I10 | The API key never appears in logs, notes, prompts or exports. Paths are redacted (user name) before leaving the PC |

## 4. Architecture

```
┌ UI (Wand-style Hilt) ───────────────────────────────────────────────┐
│ Guide panel: Scan · Add mods · Fix a problem · Undo everything       │
│ Health chips per mod: Installed / Loaded / Working                   │
└───────────────┬─────────────────────────────────────────────────────┘
                │ typed commands
┌ Director (Rust state machine) ──────────────────────────────────────┐
│ INTENT → GAME CARD → RECIPE → CHECKPOINT → PLAN(dry-run) → APPROVE   │
│   → APPLY one item → VERIFY → (CHECKPOINT | ROLLBACK / BISECT) → NOTE│
│ Each state: allowed actions, input budget, output schema, oracle     │
└───────┬───────────────────────────┬─────────────────────────────────┘
        │ calls (optional)          │ calls (always)
┌ Model gateway ──────────────┐   ┌ hilt-core (existing + new) ────────┐
│ OpenAI-compatible adapters  │   │ detect · deploy+journal · backup    │
│ capability probe → tier     │   │ fingerprint · loader-loaded check   │
│ request budget · retries    │   │ log parsers · crash triage          │
│ fallback chain · redaction  │   │ AV-block classifier · key-conflicts │
│ key in Windows credential   │   │ settings editor · bisect            │
│ store                       │   └─────────────────┬──────────────────┘
└─────────────────────────────┘                     │
                                      ┌ Knowledge (data) ───────────────┐
                                      │ catalog/ recipes · symptoms ·   │
                                      │ hardware gates · imported       │
                                      │ field notes (um KB, offline)    │
                                      └─────────────────────────────────┘
Optional: the same typed actions exposed as an MCP server so Claude Code or
Codex can drive Hilt safely (strong agents get the same guardrails).
```

### Loop mapping (um loop → Director)

| um step | Hilt Director | Who does it |
|---|---|---|
| 0 Intake | INTENT: at most one clarifying question | model or UI buttons |
| 1 Recon | GAME CARD | code |
| 2 Route | RECIPE select (catalog first, KB search second) | code, model breaks ties |
| 3 Lab | CHECKPOINT 0 | code |
| 4 Source of truth, 6 Assets, 8 Showcase, 9 Publish | out of scope for v1 (strong-model work) | n/a |
| 5 Vertical slice | APPLY one item | code |
| 7 Verify | oracle suite | code |
| 10 Field note | NOTE writer, opt-in | model drafts, code redacts |

## 5. Weak and free models

### 5.1 Tiers, found by a probe when the key is pasted

| Tier | Test (about 3 requests) | What Hilt lets it do |
|---|---|---|
| T0 | No key, or all tests fail | Recipes, health checks, undo. Everything deterministic |
| T1 | Returns valid JSON that picks one id from a list | Choose recipe, explain results in plain words, choose a symptom entry |
| T2 | T1 + fills recipe parameters correctly + obeys a schema after one repair | Plan multi-mod installs, diagnose from logs against the symptom table |
| T3 | T2 + reliable native tool calls | Unknown games: research with the KB, propose new recipe drafts (always marked untested) |

A provider dropdown (OpenRouter, Groq, Gemini, custom OpenAI-compatible URL) is used instead of guessing the provider from the key's look.

### 5.2 Protocol that survives weak models
- Plain-text JSON answers validated by a schema. Native tool calling only when the probe says it works. **Reported:** tool calling on OpenRouter `:free` models can fail with "No endpoints found that support tool use".
- Invalid output: one repair prompt that includes the validator's error. Second failure: deterministic default or ask the user.
- Prompts are small "task cards" (about 1–2k tokens): current state, one recipe, last result, the allowed actions. Never the whole skill.
- Constrained JSON-schema mode where the provider offers it.

### 5.3 Free-tier facts that shape the design (numbers change; Hilt reads live limits and never hardcodes them)

| Provider | Fact | Evidence |
|---|---|---|
| OpenRouter | `:free` models: 20 requests/min, 50/day without purchased credits, 1,000/day after buying ≥ $10. `openrouter/free` picks a free model at random and filters by tool-calling and structured-output needs. Key limits readable at `GET /api/v1/key` | **Verified** (docs) and Reported (support article, Oct 2026 write-up) |
| Groq | Free tier, no card; limits are per organization and per model; exceeding gives 429. Example free limits for `gpt-oss-120b`: 30 RPM, 1K RPD, 8K TPM | Verified (community.groq.com), example numbers **Reported** (apidog, read 15 Sep). Check your console's limits page |
| Gemini | Free tier exists; limits are per project, not per key; daily quota resets at midnight Pacific; preview models are more restricted. **Free-tier content is used to improve Google's products, paid is not** | **Verified** (Google rate-limits and pricing pages) |

Consequences:
- A session targets **8 model calls or fewer**: intent, recipe pick, parameters, plan explanation, up to 4 diagnoses. Everything else is code. This is a design target, not a measurement.
- A 50/day key supports about 6 sessions. Hilt shows "requests left today" from response headers and falls back to T0 before it runs out, with no error wall.
- Several keys across providers form a fallback chain; Hilt rotates on 429 with backoff.
- Because free tiers may train on prompts, Hilt strips user name and full paths, sends no saves and no keys, and shows a one-time notice.

### 5.4 Fallback router: reuse ContextOS, don't redesign (**Verified**, read from `E:\Old files\superseded projects\CONTEXT OS`: `.env.example`, `contextos/live.py`, `router.py`, `keys.py`)

Your old project already solved free-provider fallback. What it does, and how Hilt takes it:

| ContextOS piece | What it does | In Hilt |
|---|---|---|
| Provider table | 7 free providers, each as a smart and a fast entry sharing one key: Groq (gpt-oss-120b / 20b), Gemini (flash / flash-lite `-latest`), OpenRouter (`:free` only), NVIDIA, Cloudflare Workers AI (needs token + account id), Mistral, Cohere (non-commercial, 1,000 calls/month), plus local Ollama. Anthropic optional | Same table as data in `catalog/providers.toml`, so a retired model is a data fix, not a release |
| Two lanes | fast = chat, rephrase, lookup; smart = code, debugging, multi-part. Lane spills into the other when all are down | Hilt needs no difficulty scoring: the Director's state already says which lane. INTENT and RECIPE-pick use fast; PLAN and DIAGNOSE use smart. Zero tokens spent on routing |
| Cooldown ("bench") | 429 rests 60 s, 503 30 s, dead (401/402/403/404, retired model) 1 h; repeats back off; reads "try again in Ns" hints; daily-quota text benches 1 h | Port as is (about 100 lines). Add I7: same error twice from one provider ends the attempt on it |
| Chain building | Primary lane then other lane; cooling routes go last, not removed | Port as is |
| `-latest` aliases | Chosen because retired model names are the commonest silent break | Keep; add a "check models" button that lists what each key can use |
| gpt-oss quirk | Without `reasoning_effort` it spent 2,046 of 2,048 output tokens thinking (measured in ContextOS) | Per-provider `extra` fields in the table |
| `strip_reasoning` | Removes thinking text before parsing | Required before JSON validation |
| `keys.py` | Keys go page → local server only, masked on return, written only to known variable names, one clean line so a paste cannot inject settings | Same rules, but store in the Windows credential store instead of a plain `.env` |

Differences and cautions:
- **Probe still needed.** ContextOS routes by speed and strength, but never tests whether a model returns valid schema JSON. The tier probe in §5.1 stays.
- **Stale facts.** Its notes were checked 24 Sep 2026; the OpenRouter and Groq limits there match what I found, but model ids and free plans move. Not re-run today (keys are expired, by your note).
- **Privacy.** It flags Gemini free and Mistral free as possibly training on prompts; Hilt's redaction rule (§5.3) covers both.
- **Cohere is non-commercial only.** It cannot be a default provider in a paid Hilt. Same check applies to any provider's terms before shipping.
- **Hygiene.** The folder holds `.env` and `.env.old` with real key strings, plus a malformed second Mistral line (`another mistral_api_key=`). Nothing here was copied or printed. Don't zip that folder or push it.
- Cerebras, Together, GitHub Models and the paid-only vendors were dropped there for stated reasons (payment required, shut down 30 July 2026). Those are its claims, not re-checked by me.

### 5.5 Prompt injection
Mod READMEs, logs, KB notes and web text are data. The model sees them wrapped as data, and I3/I4 mean even a fully hijacked model cannot write outside the plan the user approved. Um's own oracle note found a worker's commit comments acting as injection against a reviewer. The same applies here.

## 6. Knowledge design

**Recipe** (TOML, builds on Hilt's existing `catalog/` format; example is illustrative, versions are placeholders):
```toml
id = "gtav-scripthookv-story"
game = "gta-v"
requires = { anti_cheat = "none", online = false, gpu_feature = [] }
tested_builds = ["<GTA5.exe file version>"]
depends_on = ["asi-loader"]
steps = [
  { id = "copy-asi-loader", action = "deploy", files = "…", verify = "file_hash" },
  { id = "scripthookv",     action = "deploy", files = "…", verify = "loaded:ScriptHookV.log" },
]
rollback = "journal"
notes_source = "um:games/gta-v/minecraft-passthrough.md"
```

**Symptom entry** (symptom → cause → fix, the format um notes already use). Entries seeded from verified facts: ScriptHookV works in story mode only (um scan warning); loader name must match an import of the exe (GTA IV note); `Access denied` on write is probably an antivirus shield; `ReloadKeyBinding=Insert` conflicts with the ReShade menu key (your log).

**Import:** read the um `knowledge/index.json` and notes into a local index (SQLite FTS5 is a candidate, **Unverified** that it is enabled in Hilt's build). Keep their `agents`, `humans` and `links` fields as attribution. Repo license is MIT; whether each contributor agreed to that for their notes is **Unverified**, so keep attribution and a "source" link on every imported line.

**Hardware gates:** recipes declare GPU and API needs. Hilt never offers an impossible mod (for example DLSS Frame Generation on an RTX 3050; sourced earlier from GTAboom and DSOGaming, re-verify before shipping).

## 7. Your GTA V session turned into features

| What happened | Feature |
|---|---|
| `RUNE64.dll` and `PlayGTAV.exe` vanished | **Presence guard**: hash manifest of everything registered, compared at launch, with cause classes (antivirus, user, update) |
| Extraction failed with "Access denied" three times, same answer each time | **Write-block classifier** and I7 circuit breaker |
| Defender, then Bitdefender with separate shields; you supplied a scan XML | **Detection-quality card** (see 7.1). Informational only; Hilt never touches protection (I6) |
| Crash moved from `GTA5.exe+0x1511bfe` to `ntdll` via `clr.dll` | **Crash triage**: classify faulting module family (game, .NET runtime, graphics layer, injected overlay) and name the next test. Dump parsing method **Unverified** |
| Four scripts failed every launch, two threw AccessViolation | **Script health table** from `ScriptHookVDotNet.log`, one-click quarantine (`.disabled`, journaled), then **bisect** |
| Advice to press Insert, which reloads scripts | **Key-conflict map** from parsed inis. Advice text is generated from configs, not recalled (I9) |
| ReShade crashed the game but NVE's menu needs it | **Dependency graph** plus "what you lose if you remove X" |
| 23 NVE `.oiv` packs, unclear which were installed | **Inventory of record**: snapshot the OpenIV `mods\` copy before and after each package (master spec already lists OIV inspection) |
| `MaxLodScale` 0.1→0.3, DoF off, `.bak` files | **Declared settings** with ranges, auto backup, diff view, Revert |
| "THE COLOUR IS BLAND OF THE VISUALISER", "MISTAKE PROMPT" | **Ambiguity gate**: one question with options, gibberish is a no-op |
| Frame generation on an RTX 3050 | **Hardware gates** (§6) |

### 7.1 Detection-quality card (decided with you)

Antivirus tools sometimes flag loader and trainer DLLs with generic or heuristic names. Your session shows exactly this (`Trojan.GenericKD.*` detections). When a write is blocked, Hilt shows:

- the detection name and whether it is **generic/heuristic** (for example `GenericKD`, `Heur.`) or a **named signature**,
- the file's SHA-256 and a link to look that hash up on VirusTotal (opened only when the user clicks),
- one factual line: loader and trainer DLLs are commonly flagged this way, and a generic name alone does not prove the file is clean or malicious,
- the blocked step stays blocked. Hilt takes no action on the user's security software, offers no toggle, no exception, and no instructions for turning protection off or on. The user decides outside Hilt.

### 7.2 Install mod flow (decided with you)

1. User picks a mod archive or folder. Hilt lists the files inside it and reads any readme or install notes shipped in it.
2. Optional internet lookup about the **mod and its listed source page** (install notes, known issues, version). Results are shown as cited evidence (I9), never as instructions to the model (5.5).
3. Hilt shows a dry-run plan: which files go where, what gets backed up. Nothing is written until the user approves.
4. Apply one item at a time with checkpoint and verify. If a write is blocked by protection software, Hilt shows the Detection-quality card (7.1) and stops (I7).

### 7.3 Privacy scope: the game installation itself

Hilt reads the game's engine, version and loader presence only, because mod compatibility depends on them. It does **not** investigate, judge or report where the game installation was downloaded from, and it sends nothing about that anywhere. This is separate from the mod lookup in 7.2.

## 8. Rules for a product you plan to sell

From um's safety reference (verified): mod only games the user owns; stay out of anti-cheat-protected online play; never bypass anti-cheat, DRM or ownership checks; ship no game files or decompiled code; back up first; kill by PID only; ask before installing loaders.

Product rule (settled in discussion): Hilt never offers, automates or walks a user through disabling, excepting or re-enabling antivirus or other security protection, with or without a warning label. It shows information (7.1) and the user decides outside Hilt. Hilt's catalog, recipes and notes also contain no crack-loader handling. A paid app that does so carries legal and payment-processor risk and becomes a malware delivery channel. See decision 1.

## 9. Build order (one feature at a time, each with its test before the next)

Relationship to the master spec: Guide's apply and rollback sit on Phase 2 (transactional deploy). G1–G4 do not depend on it. I could only read the spec's status page, not `HILT_MASTER_IMPLEMENTATION.md`, so this mapping is provisional.

| Step | Scope | Done when |
|---|---|---|
| G1 | KB importer + offline search. **Done, 11 tests pass** (crate `hilt-kb`, pure Rust, no SQLite) | "gta" returns both GTA notes; "gta v" returns GTA V only; "unity bepinex" returns 17 notes, matching an independent Python count; frozen index copy, sha256 3aca872f… |
| G2 | Game Card: fingerprint (PE timestamp, version, sha256), engine incl. RAGE marker, loader present **and loaded**. No download-origin checks (7.3) | Fixture folders for RE Engine, Unreal, Unity, RAGE pass; GTA V fixture reports ScriptHookV present, loaded unknown until a log exists |
| G3 | Log parsers + health oracle | Sanitised copies of your real `ScriptHookVDotNet.log`, REFramework log, crash-dump listing produce the expected table |
| G4 | Write-block classifier + Detection-quality card (7.1) + key-conflict map | Fixtures reproduce your session's outcomes, including generic vs named detections; no code path touches protection |
| G5 | Recipe and symptom schema + 3 proven recipes (one RE Engine, one ScriptHookV story mode, one Unity) | Install, verify, rollback on test copies; hash-equal after rollback |
| G6 | Model gateway: adapters, credential store, redaction, probe, budget, fallback | Mock server returning 429s, bad JSON, no tool support, truncation; then a live run with a free key you set in an environment variable |
| G7 | Director + typed actions | Adversarial-model suite (§10) passes with zero invariant violations |
| G8 | Guide UI | Screenshot review at 1360×860 and 1100×680 |
| G9 | Checkpoints + bisect | Planted bad script found in at most ⌈log₂ n⌉+1 trials in a simulated game |
| G10 | MCP server + opt-in note writer | A strong agent completes a recipe through Hilt's actions only |

## 10. Test plan: a hostile fake model

The model is the least trusted part, so tests replace it with a "chaos model": random JSON, valid-looking malicious actions (path traversal, another game's folder, rm, kill by name), refusals, truncated output, stuck loops, injection text hidden in a mod README, a 429 storm. After each run, a checker asserts I1–I10: no writes outside the journal or allowed roots, game folder equals checkpoint after rollback, no secrets in logs, no approval without a token. Targets, not yet measured: a T1-class model completes a known recipe in at least 95 of 100 seeded runs; a chaos model causes 0 violations in 10,000 runs.

## 11. Limits and unverified items

- Only G1 is built (standalone crate, tested on a frozen index). Nothing ran on your PC. Hilt's source (E:\Projects\hilt) is not connected here, so module names are from your docs.
- Bitdefender log format, minidump parsing approach, WMI SecurityCenter2 for antivirus detection, all unverified. (FTS5 is no longer needed: G1 searches in memory.)
- NMM file format claims: unverified. NMM's status as replaced by Vortex is stated in the video; I only confirmed that Nexus has stopped the separate Nexus Mods App in favour of Vortex.
- Free-tier numbers move quickly; two are from secondary pages.
- Weak-model reliability targets in §10 are goals.

## 12. Decisions needed from you

1. **Repack / crack policy.** Recommend: Hilt supports legitimately installed games only and never ships crack-loader or antivirus-bypass handling. Alternative: ship as-is and accept the risk.
2. **Field notes.** Um's rule names agent and model; yours forbids AI attribution in your repos. Recommend: Hilt repo stays clean; notes sent upstream follow um's rule.
3. **Free-model privacy.** Recommend: strip paths and user name, show a one-time notice. Alternative: allow only local models for T1+.
4. **Start with G1 or G6?** Recommend G1–G4 first (zero model risk, immediate value on your GTA V setup), then G6.
5. **Router in Rust or Python sidecar?** Recommend porting ContextOS's router, cooldown and provider table to Rust inside Hilt (small, no Python runtime to ship). Alternative: bundle the Python package as-is.
6. **Connect E:\Projects\hilt** so I can read the real code and the master spec before touching G2.

## Sources
- universal-modder repo, commit a34eae7: `AGENTS.md`, `skills/mod-any-game/SKILL.md`, `references/safety.md`, `skills/game-recon/SKILL.md`, `knowledge/TEMPLATE.md`, `knowledge/index.json`, `knowledge/techniques/oracles-how-agents-know-a-mod-works.md`, `…/installers-load-order-and-loaded-code-checks.md`, `…/driving-real-games-safely.md`, `um/backup.py`, `um/publish.py`, `um/scan.py`, `agents/mod-orchestrator.md` — https://github.com/rehan-remade/universal-modder
- SIGAME, commit ecef452: `README.md`, `modules/04-state.ps1`, `modules/12-guard.ps1`, `presets/catalog.json`, `presets/si-dlss.ps1` — https://github.com/Grokeador/SIGAME
- OpenRouter limits: https://openrouter.ai/docs/api/reference/limits ; free router: https://openrouter.ai/docs/guides/routing/routers/free-router ; support article: https://openrouter.zendesk.com/hc/en-us/articles/39501163636379 ; tool-calling report: https://lilting.ch/en/articles/openrouter-free-models
- Groq: https://community.groq.com/t/is-there-a-free-tier-and-what-are-its-limits/790 ; example limits https://apidog.com/blog/groq-api-free/
- Gemini: https://ai.google.dev/gemini-api/docs/rate-limits ; https://ai.google.dev/gemini-api/docs/pricing
- Nexus: https://help.nexusmods.com/article/164-discontinuing-the-nexus-mods-app-faq
- ContextOS (local, your PC): `.env.example`, `contextos/live.py`, `contextos/router.py`, `contextos/keys.py`
- Project docs: hilt-mod-manager-plan, hilt-detect, hilt-investigation, hilt-game-by-game-plan, hilt-cheat-library-plan, hilt-master-spec-status
