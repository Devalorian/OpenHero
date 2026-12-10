# FX Parity Handoff

Written on 2026-12-09 at the end of a session. This document records where the effort to bring OpenHero's effects in line with SWTOR's stands, what was learned, and how to resume. The full audit is in `FX-PARITY-AUDIT.md`. The raw client findings, with addresses, are kept outside this repository in `swtor-binary-notes/FX-STARTIF-AND-HUE-BINARY-REFERENCE.md`.

## Goal

The user wants OpenHero's effects and combat effects to match SWTOR's. Many effects did not display correctly. The user works on `main` without a worktree, and checks visual results personally.

## Commits from this session

| Commit | What it holds |
| --- | --- |
| `cbbcd28` | The full effect pipeline audit and the census files |
| `2e3c58d` | Research results on start conditions, condition sources and hue, plus two census tools |
| `608197c` | The weapon script condition values, read from the decompiled script |
| `19091ab` | Effect start conditions: every node reads its `_fxStartIF` table and `_fxCheckDynData` flag, and starts only when its conditions match |
| `94bb687` | Weapon color condition values, and play-time bindings applied before sounds start |
| `393e0c7`, `873111b` | The legacy effect code audit |
| The commit after these | Unfinished binding work, described below |

## What was learned

### Start conditions and bindings (observed in the client)

- Each effect node can carry a `_fxStartIF` table of key and value pairs.
- The caller passes key and value pairs when an effect plays. A key that starts with `@` is a binding. Every other key is a condition value, stored once for the whole effect. The first value given for a key is kept.
- When a node's start trigger fires, every one of its conditions must have a stored value that matches exactly, letter case included. A missing key or a different value stops the node from starting. An empty condition value matches only an empty passed value. Nothing skips empty entries.
- Conditions are checked only when the node's `_fxCheckDynData` flag is true. (Inferred from data: 9,707 condition nodes set it true and 168 false.)
- A binding is applied only on nodes whose table lists the key, and only when their `_fxCheckDynData` flag is set. The table names the one field the key sets. Keys are case-sensitive, because the client hashes them without folding case.
- Bindings target 56 different fields. The complete list with node counts is in the audit's section L1.

### Where condition values come from

- A client script sets `ON`, `OFF`, `TRAILS` and `WEAPONHAND` on each equipped weapon's effect when the weapon turns on or off, and plays the effect again with `FIRE=TRUE` when it fires. The exact values are in the audit.
- Appearance scripts pass other condition keys, such as `ATTACKSIDE`, `FXTRAILRT`, `ITEM` and `POWER`.
- `WEAPONCOLOR` and `CRITSWING` are condition keys filled from weapon data during play. Effects test `WEAPONCOLOR` for `RED`, `ORANGE`, `PURPLE`, `BLUE`, `GREEN`, `YELLOW`, `WHITE`, or an empty value.
- 27 standard blaster bolt effects test for an empty `WEAPONCOLOR`. Three have one variant for each color and no empty variant. Which value the game passes for those weapons is unknown.

### Hue

- The game has 172 named hues in `/resources/server/tbl/fxhuecolors.tbl`. Each is a color gradient.
- The request that plays an effect can carry one hue name, and the whole effect shares it. Model nodes and particle systems that use hue both receive it.
- How a gradient becomes the four particle hue shader colors has not been traced.

### Particle size (observed)

- Size is `Size2D`, evaluated at the particle's age over its lifespan. A missing `Size2D` gives 0.01. Values below 0.00001 become 0, and values above 1000 become 1.
- `XScale2D` and `YScale2D` stretch the two quad axes, but only when both are set.
- `ResizeEachUpdate` and `ScaleEachUpdate` decide whether these are evaluated every frame or once at birth. Both default to every frame.

### Still not researched

- Unknown 5: how a node's life ends without a stop trigger, and how group timeouts apply.
- Unknown 6: child emitter behavior (`EmitSpec`, `EmitAtDeathSpec`, `EmitFXSpec`, `LinkChildren`, `ChildrenInheritMomentum`).
- Part of both is already in the private simulation notes.

## Unfinished work in the last commit

The binding rewrite (audit items L1 and L2) is half done:

- `fmt_swtor::fxspec::apply_bindings` and `read_fxspec_xml_with` are written and tested. They write each `@` value into the field text of the nodes that list the key, before parsing.
- `swtor_world::fx::resolve_with_params` is written. It passes the values into the parser, then calls `apply_params` for the condition values. Nothing calls it yet.
- `apply_params` still holds the old guessed `@` arms. They must be removed before any caller uses `resolve_with_params`. Otherwise static values are applied twice, once correctly and once by guess.

The remaining steps are:

1. Replace the guessed `@` arms in `apply_params` with a runtime setter. During play, the setter needs only the fields that travel-time keys bind. These keys are `@trDuration`, `@_trDuration`, `@fxDuration`, `@fxFireRate`, `@fxStartDelay` and `@ParticleLifeSpanModifier`. They bind `_fxStartDelay` (721 nodes), `_trDuration` (350), `_fxFireRate` (322), `_fxStopDelay` (133), `_fxDuration` (140), `_fxParticleLifeSpanModifier` (43), `_fxTimeOut` (9) and `_fxControlScript` (1).
   - Each resolved node carries its `gate`, which includes its binding list, so the setter can find the listing nodes.
   - Transformer copies embedded in emitters, models and projectors carry the transformer's gate too, so they must be updated as well.
   - The resolved transformer stores `start_delay + tr_delay`, and the emitter stores a lifespan already multiplied by the modifier. The setter needs the original parts kept on the resolved node.
   - The next planned step was a count of which node kinds bind these keys. It was interrupted.
2. Switch `armory.rs` and the other callers to `resolve_with_params`, then delete the guessed arms and the effect-level `instance_start_delay` and `master_timeout` overrides that they fed.
3. Remove the travel-time arm in `apply_implicit_bindings_full` that sets every transformer duration.
4. Trace 3 to 5 abilities with `crates/cli/examples/fx_gate_trace.rs`, and build with `scripts/viewer-quick.sh` for the user to check.

## Legacy code still in place

These are listed in full in the audit, as items L1 to L7 and S1 to S8:

- L1 and L2 are the guessed bindings above.
- L3: all of an effect's sounds start on the first frame and ignore their own triggers.
- L4: `build_debris_picks` picks one random model when four or more share an attach point.
- L5: the made-up durations and limits.
- L6: the lightsaber color texture choice.
- L7: armory's separate ability sound path (`sfx::effect_sounds`) plays every effect's sounds outside the effect graph. It needs checking for double playback.
- S1 to S8: the appearance-script step runner is unused, and armory uses rules based on ability names instead.

## Tools

- `crates/cli/examples/fx_dump.rs` writes every effect and particle file to a folder.
- `crates/cli/examples/epp_params_census.rs` lists every key that appearance scripts pass.
- `crates/cli/examples/scpt_strings.rs` searches compiled client scripts.
- `crates/cli/examples/fx_gate_trace.rs` resolves an effect by name, or from a loose file, and shows which nodes start for given values.
- The emulator's script decompiler is built in the scratch folder. Run it on a folder that holds only `swtor_main_global_1.tor`, with a `0x` script id. The decompiled weapon scripts are in the scratch folder `weapon_scripts`.

## Run notes

- Run archive-reading tools under `systemd-run --user --scope -p MemoryMax=4G`. An address-space limit (`ulimit -v`) breaks the archive memory maps, and reads then fail without a clear error.
- Two character-shader tests in `openhero` fail. They failed before this work.
- `scripts/__pycache__/` is untracked and is not part of this work.

## Recommended prompt to resume

> Continue the OpenHero FX parity work on `main`. Read `docs/FX-PARITY-HANDOFF.md` and `docs/FX-PARITY-AUDIT.md` first. Finish the binding rewrite in the handoff's "Unfinished work" section: replace the guessed `@` arms in `apply_params` with a runtime field setter driven by each node's binding list, switch the callers to `resolve_with_params`, and remove the guessed travel-time code. Trace 3 to 5 real abilities with `fx_gate_trace`, build with `scripts/viewer-quick.sh`, open OpenHero for me to check, and commit. Then fix the sound start triggers (audit item L3).
