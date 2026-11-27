# Phase 0 compatibility and provider evidence

Snapshot of the working tree on 2026-11-27. The game registry in core/src/games.rs matches executable names case-insensitively and records a Steam app ID. This identifies a candidate installation. A build fingerprint and successful restoration test are separate requirements.

| Game | Evidence in known-game registry | Missing evidence before enabling an adapter |
| --- | --- | --- |
| Onimusha: Way of the Sword | OnimushaWotS.exe, Steam 2638890. README describes loose, PAK and REFramework workflows. | Record edition and executable build for a repeatable smoke test. The baseline excluded the real-game test. |
| Resident Evil 2 Remake | No named entry | Identify build branch; test loose assets and PAK variants separately. |
| GTA V | No named entry; GTA5-Mods feed exists in the host | Distinguish Legacy and Enhanced; verify story-mode package destinations and OIV operations. |
| Skyrim Special Edition | No named entry | Verify edition/build, FOMOD choices, plugin ordering and clean removal. |
| Cyberpunk 2077 | No named entry | Verify archive destinations and version constraints for script dependencies. |

## Provider operations

| Surface | Operation found in source | Access and failure behavior | Outstanding verification |
| --- | --- | --- | --- |
| Nexus Mods | mod_feed.rs sends a GraphQL POST for game identity and up to 12 recent mods, then constructs detail-page links. | This request sets no API credential. A missing title match returns an empty list. GraphQL errors surface to the caller. | Confirm current service permissions, quotas and live schema independently before relying on unattended retrieval. |
| GTA5-Mods | mod_feed.rs parses up to 12 preview cards from a listing page. | HTML selector dependency. Detail links are filtered to the listing origin; zero cards returns an error. | Confirm provider policy and distinguish a genuinely empty feed from a layout change. |
| Local import | README documents ZIP, 7z and folder import. | User supplies a local path. No provider account dependency. | Verify malformed archives, size limits, containment and edition-specific placement on disposable fixtures. |

Feed inspection covers metadata and detail links. Download authorization, redistribution, update identity and offline cache behavior require independent evidence. The inspected mod_feed.rs is a pre-existing untracked working-tree file. A checkout of the baseline commit alone cannot reproduce this provider inventory.

A targeted live test on 2026-11-27 returned Nexus cards for GTA V Legacy and Stardew Valley with the expected detail URL domains, and a nonempty GTA5-Mods listing. Command: cargo test -p hilt --locked --offline --lib live_game_specific_cards -- --ignored (exit 0, one passed, 79 filtered). Cargo offline mode limits dependency resolution; the test itself made network requests.
