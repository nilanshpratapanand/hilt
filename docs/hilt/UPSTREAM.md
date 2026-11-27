# Upstream comparison inventory

Reviewed 2026-11-27. Links pin the default branch observed through the GitHub repository and commits APIs. The license column reports repository metadata. Blank or NOASSERTION means individual license files need review. Descriptions come from upstream repository metadata. Component and redistribution terms require separate verification.

| Source revision | Reported license | Upstream scope |
| --- | --- | --- |
| [BepInEx/BepInEx](https://github.com/BepInEx/BepInEx/tree/dbc82f05b8ea34833de5b6a723eb60dd8398e0b1) | LGPL-2.1 | Unity / XNA game patcher and plugin framework |
| [CadeEvs/FrostyToolsuite](https://github.com/CadeEvs/FrostyToolsuite/tree/e400dcb283ad743071263ea7b34ff86780ffe910) | Unclassified | No description returned |
| [crosire/reshade](https://github.com/crosire/reshade/tree/e8790ad19be5a8776f6e4fb311b6656b324d010c) | BSD-3-Clause | A generic post-processing injector for games and video software. |
| [ebkr/r2modmanPlus](https://github.com/ebkr/r2modmanPlus/tree/6d4ef0a858ddbb0658ca37d7ba824a635808d4cd) | MIT | A simple and easy to use mod manager for several games using Thunderstore |
| [LavaGang/MelonLoader](https://github.com/LavaGang/MelonLoader/tree/5aff4d9d7c16ae153aad2f1035114dbc2713bf99) | Apache-2.0 | The World's First Universal Mod Loader for Unity Games compatible with both Il2Cpp and Mono |
| [loot/loot](https://github.com/loot/loot/tree/03f22e99f037c08778731319a6bae0276e7464a0) | GPL-3.0 | A modding utility for Starfield and some Elder Scrolls and Fallout games. |
| [ModOrganizer2/modorganizer](https://github.com/ModOrganizer2/modorganizer/tree/4ba22f0d8b6f9e08e44008b8395cd774551b4ebe) | GPL-3.0 | Mod manager for various PC games.|
| [ModOrganizer2/usvfs](https://github.com/ModOrganizer2/usvfs/tree/57f1ea5e6ad13f7435a7af184748e6c1312c5637) | NOASSERTION | library using api hooking to implement process-local filesystem-independent file links. |
| [Nexus-Mods/NexusMods.App](https://github.com/Nexus-Mods/NexusMods.App/tree/48284f38c2d91e53904b41093090fbaa8b5113ed) | GPL-3.0 | Home of the development of the Nexus Mods App |
| [Nexus-Mods/Vortex](https://github.com/Nexus-Mods/Vortex/tree/94d16127002abae155a3675b1c4c5d23a6c6b55e) | GPL-3.0 | Vortex Development |
| [OpenIV-Team/OpenIV-PackageFormat](https://github.com/OpenIV-Team/OpenIV-PackageFormat/tree/6f9d25aab8b2144446881ba2b2ea5fc41f79a95e) | Unclassified | OpenIV Package Format (OIV) - a package format for distributing mods using OpenIV. |
| [praydog/REFramework](https://github.com/praydog/REFramework/tree/22c713cef9372b918c08d3c0550fcec0ea6714e4) | MIT | Mod loader, scripting platform, and VR support for all RE Engine games |
| [Raicuparta/rai-pal](https://github.com/Raicuparta/rai-pal/tree/174ccdfd49a9d224d87cc8553f93a33c8a6c5ebb) | GPL-3.0 | Mod manager for universal game mods |
| [Reloaded-Project/Reloaded-II](https://github.com/Reloaded-Project/Reloaded-II/tree/458987f26bc8d78fdc0f86b73fc0d6fd4b673d01) | GPL-3.0 | Universal .NET Core Powered Modding Framework for any Native Game X86, X64. |
| [UE4SS-RE/RE-UE4SS](https://github.com/UE4SS-RE/RE-UE4SS/tree/dd36304ebacf95dcaa480f5771061d5eb1cd04e8) | MIT | Injectable LUA scripting system, SDK generator, live property editor and other dumping utilities for UE4/5 games |
| [wabbajack-tools/wabbajack](https://github.com/wabbajack-tools/wabbajack/tree/a44228e42720e9a3c59dd97375328f2ac2e004ab) | NOASSERTION | An automated Modlist installer for various games. |

## Game-specific evidence

- Script Hook V's author documents Enhanced support separately. Track edition and loader version independently when evaluating GTA V packages. [Author announcement](https://www.dev-c.com/post/scripthookv-enhanced)
- Lenny's Mod Loader publishes example packages for Red Dead Redemption 2. Treat these as format references for that game. GTA V compatibility would require separate evidence. [Author examples](https://www.rdr2mods.com/downloads/rdr2/other/77-examples-for-lennys-mod-loader/)

## Open questions

Fluffy Mod Manager and Wand still require a documented review of public support and distribution terms. Repository metadata alone does not establish rollback behavior, profile isolation, archive compatibility or upstream service access. Verify those against the pinned source or a disposable fixture before adopting a design.

## License-file evidence

- [BepInEx/BepInEx license file](https://github.com/BepInEx/BepInEx/blob/dbc82f05b8ea34833de5b6a723eb60dd8398e0b1/LICENSE)
- [crosire/reshade license file](https://github.com/crosire/reshade/blob/e8790ad19be5a8776f6e4fb311b6656b324d010c/LICENSE.md)
- [ebkr/r2modmanPlus license file](https://github.com/ebkr/r2modmanPlus/blob/6d4ef0a858ddbb0658ca37d7ba824a635808d4cd/LICENSE)
- [LavaGang/MelonLoader license file](https://github.com/LavaGang/MelonLoader/blob/5aff4d9d7c16ae153aad2f1035114dbc2713bf99/LICENSE.md)
- [loot/loot license file](https://github.com/loot/loot/blob/03f22e99f037c08778731319a6bae0276e7464a0/LICENSE)
- [ModOrganizer2/modorganizer license file](https://github.com/ModOrganizer2/modorganizer/blob/4ba22f0d8b6f9e08e44008b8395cd774551b4ebe/LICENSE)
- [ModOrganizer2/usvfs license file](https://github.com/ModOrganizer2/usvfs/blob/57f1ea5e6ad13f7435a7af184748e6c1312c5637/LICENSE)
- [Nexus-Mods/NexusMods.App license file](https://github.com/Nexus-Mods/NexusMods.App/blob/48284f38c2d91e53904b41093090fbaa8b5113ed/LICENSE.md)
- [Nexus-Mods/Vortex license file](https://github.com/Nexus-Mods/Vortex/blob/94d16127002abae155a3675b1c4c5d23a6c6b55e/LICENSE.md)
- [praydog/REFramework license file](https://github.com/praydog/REFramework/blob/22c713cef9372b918c08d3c0550fcec0ea6714e4/LICENSE)
- [Raicuparta/rai-pal license file](https://github.com/Raicuparta/rai-pal/blob/174ccdfd49a9d224d87cc8553f93a33c8a6c5ebb/LICENSE)
- [Reloaded-Project/Reloaded-II license file](https://github.com/Reloaded-Project/Reloaded-II/blob/458987f26bc8d78fdc0f86b73fc0d6fd4b673d01/LICENSE.md)
- [UE4SS-RE/RE-UE4SS license file](https://github.com/UE4SS-RE/RE-UE4SS/blob/dd36304ebacf95dcaa480f5771061d5eb1cd04e8/LICENSE)
- [wabbajack-tools/wabbajack license file](https://github.com/wabbajack-tools/wabbajack/blob/a44228e42720e9a3c59dd97375328f2ac2e004ab/LICENSE.txt)
- CadeEvs/FrostyToolsuite license lookup unresolved (404).
- OpenIV-Team/OpenIV-PackageFormat license lookup unresolved (404).

FluffyQuack's RE2 instructions document selecting the game, toggling individual mods and rereading game archives. The troubleshooting guide also calls for rereading after DLC installation. For Hilt, include DLC changes in archive-inventory invalidation fixtures. [RE2 instructions](https://www.nexusmods.com/residentevil22019/mods/119) and [author troubleshooting guide](https://www.patreon.com/FluffyQuack/posts/fluffy-manager-68199696?l=en-GB)

The WeMod support discussion distinguishes the trainer's update date from the game's version. Preserve independent fields for provider release and observed executable build in any future compatibility record. [Provider community support discussion](https://community.wemod.com/t/game-version-and-platform-and-updates-new-comer-trainers-payment-issue/360520)

## Decisions informed by the pinned READMEs

| Upstream observation | Hilt design implication | Acceptance evidence to collect |
| --- | --- | --- |
| Vortex exposes conflict resolution and independent playthrough profiles. | Show which package owns the winning file before applying a profile. | Two profiles select different winners for one path; switching restores each expected digest. |
| r2modman supports sharing profiles with configs and keeping a mod available in a second profile after removal from the first. | Separate installed package data, per-profile enablement and profile-owned settings. | Removing a package from one profile preserves the second profile and its settings. |
| LOOT computes plugin order from plugin dependencies and supplies entry-specific warnings. | Persist deployment precedence and plugin order separately. | Two packages can deploy in one order while their plugins load in another. |
| MelonLoader credits a separate source for Steam VDF/ACF parsing and identifies runtime libraries as Unity components. | Inventory bundled components individually before proposing redistribution. | Each proposed binary has recorded origin, revision and reviewed terms. |

These rows describe upstream documentation and proposed Hilt fixtures. Runtime verification remains open.
