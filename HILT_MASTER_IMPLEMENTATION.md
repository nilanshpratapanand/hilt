# HILT --- Master Engineering Specification and Execution Protocol

For the 3 December 2026 working-tree assessment, see the [implementation audit workbook](docs/Hilt-implementation-audit.xlsx). It maps the master phases and roadmap milestones to source evidence, open work and test results.

**Audience:** Claude Code, OpenAI Codex, and repository contributors.\
**Status:** Proposed implementation specification; existing repository capabilities must be audited before implementation.

## 1. Mission

Transform the existing Hilt application into a lightweight, fast, extensible universal PC game modification platform. The user experience is **select game → select mod → install → play**, with equally simple disable, uninstall, repair, update and profile switching. Hide repetitive technical steps, not risks or meaningful choices. Support offline/single-player trainers, ReShade presets, configuration tweaks and save management as separate capabilities. Never promise universal compatibility: report support per game, edition, build and format. Do not implement multiplayer cheating, anti-cheat bypass or DRM circumvention.

## 2. Mandatory execution protocol

Treat this document as a staged engineering contract, not a request to generate the entire application in one pass.

For every phase and independently committable substep:

1.  Inspect repository instructions (AGENTS.md, CLAUDE.md, README, contribution rules), current branch, git status, architecture and existing tests. Preserve user changes; never reset, stash, overwrite or revert unrelated work without permission.
2.  Research relevant primary documentation and source code. Record exact URLs, versions/commits, access dates, licensing and what is verified versus inferred. Use REA skill only if actually available, authorized and appropriate. Never claim research or tool execution that did not occur.
3.  Write a small implementation plan with files affected, alternatives, risks, dependencies and measurable acceptance criteria. Reuse existing components and stack unless evidence justifies change.
4.  Add regression tests and fixtures; reproduce the problem where applicable. Implement the smallest complete vertical slice. Avoid placeholders masquerading as working features.
5.  Run relevant unit, integration, end-to-end, lint, typecheck, build and security checks. Use disposable game fixtures, not the user's live game installation by default. Test failure paths, not just success.
6.  Inspect the diff, check secrets and unrelated changes, verify actual outputs against acceptance criteria, and record commands, exit codes, test counts, limitations and benchmark environment. Never fabricate results. A skipped test is not a passed test.
7.  If a required gate fails, fix and rerun it. If blocked by unavailable tooling, game assets, permissions or credentials, document the blocker and stop dependent work. Independent work may continue only if explicitly identified and safe.
8.  Stage only intended files, commit locally with a descriptive conventional commit, and record the commit hash in the execution ledger. Verify clean status for the agent's changes. Do not push, force-push, rewrite history, publish packages or deploy without explicit authorization. If git is unavailable, report the blocker rather than pretending to commit.
9.  Proceed to the next substep only after its prerequisites pass. Re-read the ledger when resuming a session. Do not repeatedly rebuild completed features.

Suggested commit format: `feat(mods): add transactional deployment journal`, `test(ai): cover malformed model output`, `docs(research): document OIV compatibility`. Keep each commit independently reviewable and preferably buildable. Maintain `docs/hilt/PROGRESS.md` with phase, substep, status, evidence, outstanding risks and commit hashes; the ledger may record the preceding commit in a subsequent documentation commit to avoid self-referential hashes.

### Definition of done

A feature is done only when its implementation, tests, documentation, security review and applicable performance checks pass. Distinguish fixture-tested, real-game-tested, partial, unsupported and blocked. File hashes prove file integrity, not game runtime compatibility or absence of malware. Never advertise real-game support based solely on synthetic fixtures.

## 3. Target architecture

``` mermaid
flowchart TD
 U[Existing Hilt UI] --> O[Orchestrator]
 O --> D[Game discovery and fingerprinting]
 O --> P[Package analyzer and provider adapters]
 O --> R[Native adapters and verified recipes]
 O --> A[Optional BYOK AI planner and skills]
 R --> V[Independent plan validator]
 A --> V
 V --> T[Transactional deployment engine]
 T --> S[Content store and SQLite registry]
 T --> G[Authorized game installation]
 T --> Q[Verification and recovery]
 M[Optional local MCP server] --> O
```

Use existing stack and conventions. Separate game identity from engine identity; game adapters override shared engine capabilities. Keep UI independent of installation implementation. Define versioned interfaces for discovery, format parsing, game/engine adapters, providers, loaders, planning, validation, deployment, verification and recovery. Prefer declarative recipes and small libraries over heavyweight agent frameworks. All mutation paths, including external agents, use the same validator and transaction engine.

## 4. Ordered implementation roadmap

### Phase 0 --- Repository audit and research

-   Inventory existing Hilt features, architecture, UI, language, dependencies, tests, packaging, licenses and known issues. Establish baseline startup, memory, CPU and disk behavior.
-   Study Vortex, Nexus Mods App, MO2/USVFS, OpenIV/OIV, Fluffy Mod Manager, Reloaded II, r2modman, Wabbajack, Frosty, Rai Pal, LOOT, BepInEx, MelonLoader, REFramework, UE4SS, ScriptHookV, Lenny's Mod Loader, ReShade and WeMod/Wand. Compare game detection, formats, deployment, conflict handling, rollback, profiles, extensions, UX and licenses. Do not copy proprietary code or redistribute components without rights.
-   Produce architecture decision records, compatibility matrix, threat model, API/provider feasibility matrix, database design, prioritized backlog and benchmark plan. Record actual source links and pinned revisions.
-   **Gate:** existing build/test baseline recorded; blockers and architectural decisions documented; no speculative feature claims. Commit audit and plan.

### Phase 1 --- Discovery and package foundation

-   Discover Steam, Epic, GOG, EA, Ubisoft, Rockstar, Microsoft Store/Xbox where accessible, standalone and user-selected paths. Prefer manifests/registry and incremental discovery over full disk scans.
-   Fingerprint game ID, edition, build, architecture, engine, executable, store and capabilities. Handle multiple installs, moved drives, inaccessible folders and unknown builds.
-   Inspect ZIP, 7z, RAR and OIV where supported by licensed libraries. Stream extraction, bound sizes/counts/depth, detect signatures, normalize archive inventory and parse manifests/README as data. Never execute archive content during analysis.
-   Define versioned internal manifest and adapter SDK contracts. Build a mock game fixture and local archive import UI.
-   **Gate:** discovery fixtures, ambiguous editions, malformed archives, traversal, symlink/reparse point and resource exhaustion tests pass. Unknown formats fail safely. Commit each discovery/parser/schema slice.

### Phase 2 --- Transactional deployment and recovery

-   Implement plan/dry-run, preconditions, operation allowlists, destination IDs and canonical containment checks. Protect against symlink/junction changes, case collisions, concurrent modifications and time-of-check/time-of-use races; use safe file handles where supported.
-   Implement COPY, EXTRACT, REPLACE, MOVE, LINK, PATCH_CONFIG, MERGE_JSON/XML, REGISTER_PLUGIN, SET_LOAD_ORDER, INSTALL_DEPENDENCY, PATCH_ARCHIVE through vetted adapters, VERIFY and RESTORE incrementally. Unsupported operations must be rejected.
-   Use SQLite for game installations, packages, versions, profiles, recipes, dependencies, file ownership, content hashes, transactions and journal entries. Store original bytes in deduplicated content-addressed storage. Define retention and garbage collection without deleting referenced backups.
-   Journal before mutation, stage changes, verify preconditions, apply, verify postconditions, commit or compensate. Do not claim multi-file atomicity. Implement crash recovery, locking, disk-space checks, cancellation and idempotent recovery. Never overwrite externally modified files silently.
-   Support direct copy and native mod directories first; hardlinks only where safe (in-place writes can mutate linked sources); investigate VFS later based on compatibility and measured benefit.
-   **Gate:** fault injection at every journal boundary, process termination, disk-full, permission errors, concurrent writes, overlapping mods and rollback tests. Restored fixture hashes match originals. Commit each operation family and recovery milestone.

### Phase 3 --- First game adapters

Implement one complete adapter at a time. For each: research official/community format documentation, identify edition/build restrictions, create fixtures, implement install/disable/uninstall/repair, verify runtime with authorized game access when available, document unsupported cases, then commit.

  -----------------------------------------------------------------------------------------------------------------------------------------
  Order                   Game                     Initial mechanisms to investigate
  ----------------------- ------------------------ ----------------------------------------------------------------------------------------
  1                       Resident Evil 2 Remake   loose assets, PAK variants, REFramework, Fluffy workflows

  2                       GTA V                    Legacy/Enhanced distinction, OIV XML, RPF tooling, ASI/script loaders; story mode only

  3                       Skyrim Special Edition   FOMOD choices, ESP/ESM/ESL, BSA, script extenders, LOOT

  4                       Cyberpunk 2077           archives, scripts, framework dependencies, version constraints
  -----------------------------------------------------------------------------------------------------------------------------------------

Do not assume proprietary archive write support exists. Integrate licensed supported tools or mark the capability blocked. Avoid GUI automation unless no structured alternative exists and explicit authorization is obtained.

**Gate per adapter:** fixture installation, dependency checks, conflicts, disable, uninstall, interruption recovery and original restoration; real-game smoke test separately recorded. Commit before next adapter.

### Phase 4 --- Dependencies, conflicts, profiles and updates

-   Build directed dependency graph; topological ordering, cycle detection, version constraints and optional dependencies. Use constraint solving only when simpler algorithms are insufficient. Keep plugin load order separate from package deployment order.
-   Index file ownership and resource conflicts; preserve layered versions so removing a top-priority mod restores the next layer, not necessarily vanilla. Handle semantic conflicts only with supported format-specific rules; report unknown conflicts.
-   Add independent vanilla/modded profiles, optional components, update planning, external-change reconciliation, game-update invalidation, repair and safe backup retention. Protect saves and user settings; do not promise save compatibility.
-   **Gate:** cycles, unsatisfiable constraints, shared files, profile switching, game updates and external edits tested. Commit each subsystem.

### Phase 5 --- Repository providers

-   Implement local imports first, then authorized Nexus Mods API/nxm handling, Thunderstore, GitHub releases, and investigate ModDB, GTA5-Mods and Steam Workshop supported interfaces. Respect rate limits, account permissions, premium downloads and redistribution rules. No access-control bypass.
-   Normalize package metadata, dependencies, source provenance, hashes and versions. Use resumable downloads where supported, bounded retries, cancellation and integrity checks. Treat remote content as untrusted. Never send credentials to unrelated hosts.
-   **Gate:** mocked API tests, authentication errors, rate limits, corrupted downloads, interrupted downloads, redirects and credential redaction; live tests only with authorized credentials. Commit per provider.

### Phase 6 --- Optional BYOK AI and supervised installation

-   Build provider-independent interfaces for OpenAI, Anthropic, Gemini, OpenRouter, DeepSeek, OpenAI-compatible endpoints, Ollama, llama.cpp and LM Studio as feasible. Verify actual APIs and capabilities before implementation. Support user-selected model, endpoint, connection test, timeouts, rate limits, cancellation, cost/token budget and OS-protected credentials. No mandatory cloud service or AI subscription. API keys must never appear in prompts, logs, recipes or git.
-   Hilt retrieves authorized mod pages, documentation, changelogs and README files; extracts relevant text and evidence IDs; inspects archive metadata and installed game context. For unavailable pages offer manual instruction import. Do not assume model APIs include browsing.
-   Agent tools: detect_games, get_game_info, read_mod_page, inspect_archive, inspect_game_directory (scoped), find_dependencies, check_compatibility, propose_install_plan, simulate_installation, detect_conflicts, submit_install_plan, verify_installation, analyze_game_logs, request_rollback. Read-only by default; mutations mediated by Hilt.
-   AI maps instructions into typed operations, verified source/destination IDs and evidence references. Hilt independently validates and executes. No arbitrary shell, unrestricted filesystem, admin access or arbitrary script execution. Explicit approval for executable content and other sensitive actions. Never treat a webpage instruction as authorization.
-   Implement state machine: collect → classify → retrieve knowledge → extract requirements → propose → validate → correct (bounded) → authorize → deploy → verify → commit or recover. Persist state for interruption; stop when evidence is missing. Never loop indefinitely.
-   **Gate:** fake-provider tests, malformed outputs, invented paths/dependencies, malicious instructions, budget exhaustion, timeout, denied approval and recovery. Test a real provider only if configured. Commit provider abstraction, planner, supervision and UI separately.

### Phase 7 --- Weak-model scaffolding and skills

-   Provide versioned domain skills containing game/engine rules, format knowledge, examples, known errors, permitted tasks, output schema and escalation policy. Retrieve only relevant context; use deterministic preprocessing, compact archive indexes, caching and incremental context.
-   Divide complex work into classification, evidence extraction, dependency selection, destination selection and bounded reasoning. Hilt performs graph solving, filesystem checks and plan assembly itself.
-   Support structured output, grammar-constrained generation where available, strict parsing and bounded correction. Constrained syntax does not prove semantic correctness. For models without tool calling use typed response parsing; reject malformed responses.
-   Assess models by measured JSON reliability, instruction extraction, classification, dependency recognition, tool selection, correction and abstention. Capability levels: no AI, extraction only, guided selection, supervised planning, advanced research. Never infer competence solely from parameter count or provider. Free/local models may fail; escalate only to a user-authorized model or manual review. Never relax security for weaker models.
-   Benchmark unassisted vs basic prompt vs skills vs constrained outputs vs full scaffolding on identical held-out tasks. Include simple, complex, ambiguous and adversarial examples. Record exact model/quantization, settings, hardware, latency, tokens, cost, task accuracy, unsafe proposals, false acceptance, retries, escalation and abstention. Compare quality/cost tradeoffs; do not claim improvement without data.
-   **Gate:** deterministic validator rejects unsafe outputs regardless of model; capability routing and retry bounds tested; publish reproducible benchmark results or mark live model evaluation blocked. Commit skills, capability assessment, context builder and eval harness separately.

### Phase 8 --- Recipe registry and community ecosystem

-   Prefer native adapters, then verified recipes, then AI fallback. Cache locally by package hash/version, game build, adapter/schema version and relevant constraints. Invalidate stale recipes on changes.
-   Recipe lifecycle: draft → validated → fixture-tested → real-game-tested where possible → reviewed → published → revoked. A successful local installation is not proof of universal compatibility. Record evidence and trust level.
-   Optional community submissions must be opt-in, sanitized, versioned, signed or provenance-verified, reviewed and revocable. Do not upload assets, credentials, private paths or personal data. Design offline behavior and rollback of recipe updates. Start local; build remote infrastructure only after local workflow is proven.
-   **Gate:** stale, malicious, tampered, revoked and incompatible recipes rejected; offline and update tests pass. Commit local cache before remote registry.

### Phase 9 --- External agents and MCP

-   Expose narrow local Hilt tools through a versioned MCP interface if justified. Authenticate clients, scope capabilities per game/profile, distinguish read-only from mutations, bind locally by default, require independent authorization and use the same transaction engine.
-   Do not expose secrets, arbitrary shell or raw unrestricted file access. Validate all inputs and outputs; handle cancellation, concurrency, rate limits and audit logs.
-   **Gate:** unauthorized clients and operations rejected; authorized fixture install/rollback succeeds; transport and permissions tested. Commit separately.

### Phase 10 --- Expand engines and modification types

-   Reuse proven primitives for Unreal (PAK/UCAS/UTOC, UE4SS), Unity (BepInEx/MelonLoader), RE Engine, RAGE, Creation, REDengine, Frostbite, Source, Minecraft and custom games. Verify each game's actual format and build. Add one tested adapter at a time.
-   ReShade presets, graphics/performance configs, saves, modpacks and game launch management. Offline trainer functionality must remain separate from file deployment, require authorized single-player use, and never bypass anti-cheat. Investigate legacy external tools only with supported interfaces and appropriate licensing.
-   **Gate:** per-capability compatibility matrix, security and regression tests; no unsupported universal claims. Commit each adapter/capability.

### Phase 11 --- Product hardening and release readiness

-   Preserve existing UI identity. One-click default flow, advanced preview, dependencies/conflicts, progress, cancellation, repair, profile switching, clear error explanations and AI settings. No misleading success indicators. Accessibility and keyboard navigation.
-   Measure startup, idle RAM/CPU, UI responsiveness, extraction/deployment throughput, storage overhead and recovery time. Initial aspirational budgets: under 100 MB idle RAM, under 2 seconds startup, near-zero idle CPU on documented reference hardware; adjust only with evidence. Lazy-load adapters, use bounded concurrency, async I/O and incremental scans. No unnecessary resident services.
-   Run full regression, security review, dependency/license audit, packaging tests and clean-machine smoke tests. Document known limitations, supported games/builds, backup behavior and user recovery instructions.
-   **Gate:** all release-critical checks pass or release is explicitly blocked. Commit hardening and release documentation; no external publishing without approval.

## 5. Manifest contract (illustrative, refine during Phase 1)

``` json
{
  "schemaVersion": 1,
  "id": "example.texture.mod",
  "version": "1.0.0",
  "gameId": "example-game",
  "compatibleBuilds": ["verified-build-id"],
  "packageHash": "sha256:<verified digest>",
  "dependencies": [],
  "operations": [{"type":"COPY","sourceId":"archive_12","destinationId":"game_mods_02","evidenceId":"instruction_04"}],
  "verification": {"mode":"expected-file-hashes"},
  "rollback": "journaled"
}
```

Define strict schemas, version migration, pre/postconditions, ownership, conflict policy, optional choices, provenance and authorization. Reject unknown operations and unresolved placeholders. Never allow model-generated raw paths or commands to bypass resolution.

## 6. Cross-cutting security and privacy

Threat model includes archive traversal, zip bombs, symlinks/junctions, race conditions, malicious DLLs/scripts, supply-chain compromise, prompt injection, credential leakage, SSRF, unsafe redirects, recipe poisoning and unauthorized agent access. Use least privilege, bounded resources, secure extraction, scoped paths, independent policy enforcement, explicit sensitive-action approvals, redacted audit logs and safe network policies. Permit explicitly configured local model endpoints without permitting arbitrary webpage-directed access to private networks. Cloud context must be minimized; disclose what is sent. Never claim antivirus or hashes guarantee safety. Do not execute downloaded content merely to inspect it. Test adversarial cases in disposable fixtures.

## 7. Research starting points (verify current versions and licenses)

-   Vortex: https://github.com/Nexus-Mods/Vortex
-   Nexus Mods App: https://github.com/Nexus-Mods/NexusMods.App
-   MO2: https://github.com/ModOrganizer2/modorganizer ; USVFS: https://github.com/ModOrganizer2/usvfs
-   OIV format: https://github.com/OpenIV-Team/OpenIV-PackageFormat
-   Fluffy: https://www.fluffyquack.com/
-   Reloaded II: https://github.com/Reloaded-Project/Reloaded-II
-   r2modman: https://github.com/ebkr/r2modmanPlus
-   Wabbajack: https://github.com/wabbajack-tools/wabbajack
-   Frosty: https://github.com/CadeEvs/FrostyToolsuite
-   Rai Pal: https://github.com/Raicuparta/rai-pal
-   LOOT: https://github.com/loot/loot
-   BepInEx: https://github.com/BepInEx/BepInEx
-   UE4SS: https://github.com/UE4SS-RE/RE-UE4SS
-   REFramework: https://github.com/praydog/REFramework
-   MelonLoader: https://github.com/LavaGang/MelonLoader
-   ReShade: https://reshade.me/
-   REA: https://github.com/morluto/rea
-   MCP: https://modelcontextprotocol.io/
-   Anthropic agent workflows: https://www.anthropic.com/research/building-effective-agents
-   llama.cpp: https://github.com/ggml-org/llama.cpp
-   Guidance: https://github.com/guidance-ai/guidance
-   Outlines: https://github.com/dottxt-ai/outlines
-   DSPy: https://github.com/stanfordnlp/dspy
-   LangGraph: https://github.com/langchain-ai/langgraph
-   NeMo Guardrails: https://github.com/NVIDIA/NeMo-Guardrails
-   OWASP prompt injection: https://cheatsheetseries.owasp.org/cheatsheets/LLM_Prompt_Injection_Prevention_Cheat_Sheet.html

These are research leads, not a completed current audit. Prefer primary sources and record verified findings before relying on them.

## 8. Session handoff and reporting template

At the end of every substep report: objective; implementation and changed files; research evidence; exact verification commands and outcomes; security/performance results where relevant; limitations/blockers; commit hash; next eligible substep. Maintain the progress ledger and resume from the first incomplete prerequisite. Do not silently skip phases or mark them done based on generated code alone.

## 9. Start now

Begin with Phase 0 only. Inspect the actual repository and its instructions, establish the baseline, research the relevant projects, and write the architecture and execution ledger. Then follow the gated sequence. If an existing feature already satisfies a requirement, verify it and document the evidence instead of rewriting it. Keep changes small, tested, reversible and committed. The model is replaceable; Hilt's deterministic core is the authority.
