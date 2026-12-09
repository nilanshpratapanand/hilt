# Hilt fixes

**3 December 2026 inventory.** This directory contains no fix-definition TOMLs. The desktop embeds the directory in `src-tauri/src/fixes_cmd.rs` and the core implements the fix types. The examples below document the format for future entries.

One `.toml` file per game or engine, each holding `[[fix]]` entries. Hilt reads them when it is built; a bad entry fails `cargo test`, not the player's game.

Kinds: `launch_arg` (lines in a command-line file), `ini_value`, `xml_attr` (exactly one match), `guide` (steps for the player, never applied).

A fix starts as `status = "untested"`. `verified` means Nilansh saw it work and says what in `notes`. The crowd badge (Verified / Likely / Disputed / Broken) comes from players' reports and is separate from this field.

Write each entry from your own testing or from several sources. Do not copy text or tables from PCGamingWiki; link to the page instead.

Example shape (not a real fix):

    [[fix]]
    id = "example-cmdline"
    title = "Example title"
    problem = "What the player sees go wrong, in plain words."
    kind = "launch_arg"
    args = ["-example"]
    games = ["some-game-id"]
