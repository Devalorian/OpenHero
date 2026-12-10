# How the game represents companions

This document records everything the client's own data says about companion characters. It covers the records, the fields, the tables that tie them together and the interface names that read them.

Nothing is copied from the game. Every record name and field id below was read from a retail install with `tor gom`, and every count was measured on the 2026-12 install. Facts that come from the third-party server emulator are labelled, because the client cannot confirm them.

The companion work itself is planned in `docs/COMPANION-IMPLEMENTATION-PLAN.md`.

## 1. The shape of a companion

A companion is not one record. It is five records that name each other.

| layer | record | what it holds |
| --- | --- | --- |
| The body | `npc.*` | A normal NPC template: model, appearance, level, movement and fight packages, and its abilities. |
| The contact | `nco.*` | The entry in the player's contact list: portrait, category, influence cap, map note and the NPC it points at. |
| The roster row | `chrCompanionInfo_Prototype` | Per-companion gameplay data: gender, gift tastes, romance, gear container, tank, damage and heal kits. |
| The class list | `chrCompanionTable_Prototype` | Which companions belong to which origin class, and the mission that tracks their recruitment. |
| The outfit | `ipp.companion.*` | The dressed base look the companion wears before the player changes its gear. |

A companion that the game puts on the map in a story scene is still an ordinary NPC record. Everything that makes it a companion lives in the four records beside it.

This is why a companion can be placed, dressed, animated, voiced and made to fight with the code the engine already has for NPCs.

## 2. Counts on the 2026-12 install

| what | count | how it was counted |
| --- | --- | --- |
| `npc.companion.*` records | 290 | `tor gom npc.companion. --all` |
| `nco.*` records | 187 | field census, kind `nco` |
| `apn.companion.*` ability packages | 99 | `tor gom apn.companion. --all` |
| `ipp.companion.*` outfits | 403 | `tor gom ipp.companion. --all` |
| Rows in `chrCompanionInfo_Prototype` | 189 | `chrCompanionInfoData`, a map of 189 entries |
| Rows in `chrCompanionTable_Prototype` | 8 | `chrCompanionTableRowData`, a map of 8 entries |

The three counts differ on purpose. The 290 NPC records include variants that are not separate companions, such as a `_combat` copy of a story version. The 189 info rows include companions from later expansions that no origin class list names. The 8 class rows are the original eight origin classes.

Companion contact records come in naming groups, and the group says which expansion added the companion. The groups seen so far are `nco.companions_original.*`, `nco.companions_updated.*` and `nco.companions_kotfe.*`.

## 3. The contact record (`nco.*`)

A contact record is the player-facing half of a companion: where its portrait and name come from, what kind of entry it is, and how far its influence can go.

| field id | name | type | objects | what it holds |
| --- | --- | --- | ---: | --- |
| `4000004e03059eef` | `cntNpcSpec` | ref | 176 | The `npc.` record this contact is. |
| `4000004e03059ee9` | `cntImage` | string | 184 | The portrait image path, for example `companions/fe/satele_shan`. |
| `4000004e1a616338` | `cntContactCategory` | int | 185 | The contact list section the entry appears under. 16 distinct values. |
| `4000004e1a616339` | `cntFollowerCategory` | int | 185 | The follower filter the entry appears under. 18 distinct values. |
| `4000004e0306fe78` | `cntMaximumInfluence` | int | 186 | The highest influence the companion accepts. |
| `4000004e287b01b8` | `cntMaximumInfluenceLevel` | int | 187 | The highest influence rank the companion reaches. |
| `4000004ea60315ab` | `cntInteractions_2` | list | 123 | The actions the contact offers, one entry per interaction. |
| `4000004ea60315a9` | `cntInteractionConditionId` | ref | 123 | A condition that must hold for one interaction. 398 uses. |
| `4000004ea60315aa` | `cntInteractionStringId` | ref | 123 | The label for one interaction, as a string reference. 398 uses. |
| `4000004e03059eed` | `cntTraits` | map | 2 | Two records use it, both test records. |
| `4000004e03059eea` | `cntRewards` | map | 1 | One test record. |
| `4000003d3c0c16330` | `cntReactivationConditionalId` | ref | 55 | A condition for a contact that can be regained after being lost. |
| `4000004294dce533` | `cntConditionId` | ref | 48 | A condition for the contact's map note. |
| `4000004294dce532` | `cntAreaId` | ref | 48 | The area the map note sits in. |
| `4000004294dce531` | `cntMapNoteId` | ref | 48 | The map note the contact shows. |
| `4000004294dce534` | `cntLocations` | list | 37 | Where the contact can be found. |
| `40000042a063cae3` | `cntAlerts` | list | 21 | Alerts the contact can raise. One record holds 24. |
| `40000042a8f0aa70` | `cntAlertOwnerId` | ref | 22 | The contact that owns an alert. |
| `40000042a063cae4` | `cntQuestId` | ref | 22 | A mission the contact is tied to. |

The influence caps are shared, not per-companion numbers. The observed set is 250,000, 62,500 and 10,000, and the matching rank caps are 50, 25 and 10. A base-game companion uses the first pair and a later-expansion companion uses a smaller one.

`cntContactCategory` and `cntFollowerCategory` hold ids of about 3.6 quadrillion, which is the range the game uses for its own category objects. The 16 and 18 values seen have not been named yet.

## 4. The roster row (each entry in `chrCompanionInfo_Prototype`)

The prototype holds one map, `chrCompanionInfoData` (`4000000a4e63e822`), of 189 rows. Each key is a companion spec id and each value is that companion's row.

A row is the gameplay half of a companion. It says how the companion likes to be treated, what it can wear, and what it does in a fight.

| field id | name | rows | what it holds |
| --- | --- | ---: | --- |
| `4000000794276e0f` | `_Minimum_Affection` | 189 | The lowest affection value. Every row holds −1000. |
| `4000000794276e10` | `_Maximum_Affection` | 189 | The highest affection value. Every row holds 10000. |
| `4000000794276e0e` | `_Starting_Affection` | 1 | One row holds 10000. |
| `4000000ddd1e5927` | `_AffectionMultiplier` | 189 | A multiplier on affection gains. Every row holds 1. |
| `4000000794276e12` | `_Threshold_List` | 189 | Influence thresholds. Every row holds an empty list. |
| `4000000794276e13` | `_Romance_List` | 189 | Romance stages. Every row holds an empty list. |
| `40000008257639b5` | `_Profession_Modifiers` | 189 | Crew skill modifiers. Every row holds an empty map. |
| `4000000849010a7f` | `_Gift_Interest_Unromanced_Map` | 189 | 12 entries: gift type to how much the companion likes it. |
| `4000000849010a80` | `_Gift_Interest_Romanced_Map` | 7 | The same for a romanced companion. 0, 1 or 3 entries. |
| `4000000817a0a8b8` | `_Number` | 48 | A small number, 1 to 9. |
| `4000000a2d7b8784` | `_Equipment_Container` | 189 | The container the companion's gear goes in. 15 distinct containers. |
| `4000000c5b206ddf` | `_Portrait` | 178 | The interface portrait, as `img://gfx/portraits/...`. |
| `40000010dae90947` | `_Gender_Male` | 135 | True when the companion is male. |
| `400000331eb88878` | `_Appearance_Class` | 184 | The origin class whose look and story the companion shares. |
| `400000429d749a30` | `_WeaponSpec` | 189 | The weapon the companion holds. |
| `4000004e074bfb28` | `_TankSpec` | 180 | The tank kit. 47 distinct kits. |
| `4000004e074bfb29` | `_DpsSpec` | 180 | The damage kit. 46 distinct kits. |
| `4000004e074bfb2a` | `_HealSpec` | 179 | The heal kit. 45 distinct kits. |
| `4000004273335770` | `TankStatPkg` | 180 | One stat package, shared by all 180. |
| `4000004273335771` | `DpsStatPkg` | 180 | One stat package, shared by all 180. |
| `4000004273335772` | `HealStatPkg` | 180 | One stat package, shared by all 180. |
| `40000042a56bf082` | `CanSellJunk` | 186 | The companion can sell junk items. |
| `4000004e2729c998` | `CanCraft` | 149 | The companion can craft. |
| `40000042bee871f0` | `BlockGearReclaim` | 31 | The companion's gear cannot be reclaimed. |
| `40000042d2116201` | `ConvertsLegacyAffection` | 74 | The companion's old affection converts to the new influence. |
| `40000042a56bf083` | `ExcludeFromCinematics` | 32 | The companion stays out of cutscenes, as the ship droids do. |
| `400000420e6fbf93` | `DecorationId` | 153 | The stronghold decoration that places this companion. |
| `400000420e6fbf94` | `FallbackDecorationId` | 153 | The decoration used when the first is not owned. |
| `4000004e6eb9f288` | `DecorationGrantOverrideConditionalId` | 5 | A condition that changes which decoration is granted. |

The three kit fields and the three stat package fields answer a question this repository previously assumed was server-side only. The client does name a per-companion tank kit, damage kit and heal kit, and it names a stat package for each role.

Two facts about those fields are measured but not explained. The damage and heal stat packages are the same reference on the row that was dumped (`0c110bf7d7500853`), while the tank package is a different one (`7574066a18e88a66`). And the kit references are drawn from 47, 46 and 45 distinct values, so the kits are shared across companions rather than authored per companion.

The row also carries the name tables that tie spec ids to names.

| field id | name | entries | what it holds |
| --- | --- | ---: | --- |
| `4000000b6e5bb1b8` | `chrCompanionSpecToSimpleNameIdentifier` | 189 | Spec id to a short name id. |
| `4000000b72f732d7` | `chrCompanionSimpleNameIdentifierToString` | 141 | Short name id to text. |
| `4000000b8c279056` | `chrCompanionTableNameList` | 8 | Class table only: the names, one per companion. |
| `4000004e4a9fd9f8` | `chrCompanionNameSIdToSpecs` | 141 | Name id back to spec ids. |
| `40000042652ad019` | `chrCompanionSimpleNameToNumber` | 109 | Name to the companion's small number. |
| `40000042652ad01a` | `chrCompanionSpecToNumber` | 157 | Spec to the companion's small number. |

The 189 rows and the 141 names do not match, so some specs share a name or have none. That difference has not been traced.

## 5. Class ownership (`chrCompanionTable_Prototype`)

This prototype holds `chrCompanionTableRowData` (`40000010520a476a`), a map of 8 rows. Each key is an origin class and each value is that class's companion list.

Three keys have been confirmed by dumping the table: `class.pc.sith_warrior`, `class.pc.smuggler` and `class.pc.trooper`. The other five are the remaining origin classes.

A row holds:

| field id | name | what it holds |
| --- | --- | --- |
| `400000078f6eef53` | `chrCompanionTableSpecList` | The class's companions, as spec ids. |
| `4000000b8c279056` | `chrCompanionTableNameList` | The same companions as text names. |
| `400000078f6eef54` | `chrCompanionTableCompanionQuest` | The mission that tracks recruiting them. |
| `40000034b21f4101` | `chrCompanionTableTrackerCompanion` | The companion the tracker counts. |
| `40000034b21f4102` | `chrCompanionTableTrackerFaction` | The faction the tracker counts for. |
| `40000034b21f4103` | `chrCompanionTableTrackerGlobal` | The shared tracker record. |
| `40000041966c0620` | `chrCompanionToClasses` | A map of 48 entries from companion to classes. |

The two dumped rows hold 9 and 8 companions, and both lists agree in length within a row. The tracking missions are named `qst.companion.imperial.sith_warrior.companion_tracker.*` and `qst.companion.republic.smuggler.companion_tracker.*`, so the tracker exists once per faction and class.

This table is the correct source for the class roster. The naming convention `npc.companion.<class>.<name>` agrees with it in the records that were checked, but the table is authored data and the name is a convention.

## 6. Supporting tables

| record | field | entries | what it holds |
| --- | --- | ---: | --- |
| `chrCompanionAffectionRankMap_Prototype` | `chrCompanionAffectionValueToRankMap` (`40000008623c15ef`) | 9 | Affection value ranges to influence rank. |
| `chrCompanionSpecMap_Prototype` | `chrCompanionSpecMap` (`4000003337893e4e`) | 29 | A map from spec id to a spec kind. |
| `contactsPrototype` | `cntContactsById` (`4000004e18da26f8`) | 187 | Every contact, by id. |
| `contactsPrototype` | `cntNpcSpecToContactMap` (`4000004e0309bd99`) | 176 | NPC record to its contact. |
| `contactsPrototype` | `cntContactToNpcSpecMap` (`400000427ad561d0`) | 176 | Contact to its NPC record. |
| `contactsPrototype` | `cntContactAltCompanion` (`40000042bc284080`) | 1 | A contact whose companion is a stand-in for another. |
| `contactsPrototype` | `cntGrantedQuestIdToContactAlerts` (`40000042bee871f0`) | 67 | Missions whose reward is a contact alert. |

The two 176-entry maps are the join an engine wants. Given an NPC record, `cntNpcSpecToContactMap` finds the contact, and the contact holds everything else.

The counts differ because 187 contacts exist, 176 of them name an NPC, and some NPCs are named by more than one contact.

## 7. What the NPC record says about a companion

A companion's `npc.` record is an ordinary template with companion-specific package values. One dumped example is the Jedi Knight companion Kira Carsen.

| field | value on that record |
| --- | --- |
| `npcMovementPackage` | `pkg.movement.companion` |
| `npcCoverPackage` | `pkg.cover.companion` |
| `npcAggroPackage` | `pkg.aggro.custom.extreme` |
| `npcWanderPackage` | `pkg.wander.npc.none` |
| `npcAbilityPackages` | `apn.companion.kira_carsen` |
| `npcCharBibleEntry` | `chr.kira_carsen` |
| `npcMinLevel` / `npcMaxLevel` | 1 and 1 on the story record, 50 on its `_combat` copy |

A companion therefore brings its own movement package, its own cover package and its own ability package. The `_combat` copy exists so the companion can appear at a fight-appropriate level without changing the story record.

### The package strings name nothing the client holds

The movement and cover packages are labels rather than records. The census finds 4 movement values across 54,313 NPCs and 3 cover values, so every companion shares one movement label and one cover label.

| field | values |
| --- | --- |
| `npcMovementPackage` | `pkg.movement.npc.regular`, `pkg.movement.companion`, `pkg.movement.npc.slow`, and a fourth value not seen |
| `npcCoverPackage` | `pkg.cover.npc.regular`, `pkg.cover.none`, `pkg.cover.companion` |

Three checks show that nothing in the client consumes the label.

- No game object begins `pkg.movement` or `pkg.cover`. The 33 `pkg.*` objects are space-combat and profession-trainer packages, and none of them is a movement or cover package.
- Neither client executable contains the text `pkg.` at all, in ASCII or in UTF-16. The client cannot be resolving these names to code of its own.
- A record that did resolve would carry numbers. These labels carry none.

This is an inference, stated as one: the label is authored for the server, travels in the client's copy of the NPC template, and the client draws nothing from it. That reading matches the emulator, which had to measure aggro radii in retail play because no file holds them. **Emulator only** for the server side.

The result for an engine is that follow distance and cover behaviour cannot be read from the client data. They must be chosen, or measured in retail.

Two flags outside the NPC record mark companion behaviour. `npcIsTemporaryCompanion` (`40000042bd8893d0`) is true on 222 records, which are the companions a mission lends the player for one scene. `hydTriggerInstigatedByCompanion` (`40000002bb835990`) is true on 686 Hydra records, and it lets a script check that a companion caused the event.

## 8. Script conditions that read companion state

Authored scripts ask about companions through conditions, so any engine that runs those scripts has to answer them.

| condition field | objects | what it asks |
| --- | ---: | --- |
| `cndContactStatusStatuses` (`4000004e2b65777b`) | 20,132 | Is the contact at one of these statuses? |
| `cndHasContactId` (`40000042b7433340`) | 68 | Does the player have this contact? |
| `cndSummonedCompanionId` (`4000004e2b657779`) | 159 | Is this companion the one currently out? |
| `cndInfluenceContactId` (`4000004e0c0f288d`) | 176 | The contact whose influence is being compared. |
| `cndInfluenceValue` (`4000004e0c0f288e`) | 170 | The influence number to compare against. |
| `cndInfluenceComparison` (`4000004e0c0f288f`) | 174 | The comparison, as one of five operators. |
| `cndInfluenceCompareContactId` (`40000042b75b0101`) | 4 | Compare one companion's influence with another's. |

The condition set is the closest thing to a written specification of what the game tracks. It distinguishes a contact the player has from a companion that is currently summoned, and it compares influence by value, by rank threshold and between two companions.

## 9. Hydra commands and conversation effects

Authored Hydra scripts name three companion commands. `Summon Companion` brings a companion out, `Grant Companion` adds one to the roster, and `dismiss_companion` sends one away. The scripts also use `On Custom:Companion Quest Check` as a trigger, which appears 20 times.

Conversations change influence directly. `cnvTransactionInfluenceChanges` (`400000429a7ba581`) is a map on 10,537 conversation records, and it holds the affection change a line or a mission completion awards.

The gift system is a separate loop. A gift item names the gift type, the companion's row gives that type's interest, and the result moves the affection value that the rank map turns into a rank.

## 10. Interface names

The Flash interface already has names for every companion action, which tells us what the shipped interface expects from the game.

| name | where | what it does |
| --- | --- | --- |
| `cmdSummonCompanion` | command table | Summons the active companion. |
| `cmdSelectCompanionRole` | command table | Opens the role picker. |
| `cmdSetCompanionRole` | command table | Sets the role. |
| `cmdToggleCompanionQuickbar` | command table | Shows the companion's ability bar. |
| `getsCompanionInfluence` | get table | The companion's influence value. |
| `getsIsCompanionActive` | get table | Whether the companion is out. |
| `setCompanionRole` | set table | Sets the role from a script. |
| `setCompanionSummonable` | set table | Enables or disables summoning. |
| `onChangedCompanionInfluence` | event | Fires when influence changes. |
| `getsCompanionDamageStat` | get table | The damage stat row. |
| `getsCompanionSurvivabilityStat` | get table | The survivability stat row. |
| `getsCompanionSupportStat` | get table | The support stat row. |

`docs/HUD.md` records the party frame's `mc_companion` element and the `CompanionBar` profile element. The tutorial enum has a companion entry at 30, so the game teaches the player about companions during the first companion mission.

The three stat getters return a label and a number, which is the pair the interface prints beside the role icon.

## 11. What the client does not contain

The client data describes companions completely. The client executable adds no separate companion system on top of it.

- Searching both client executables for companion, affection, alliance and summon terms finds only two matches, and both are enum values rather than code: a region type for a companion-private area, and a container spec for companion equipment.
- The follow logic, the summon and dismiss handlers, the influence arithmetic and the server's answer to each script condition are absent. They lived on the server.
- Nothing in the executables names a companion AI state.

The emulator's model agrees. It keeps companions in a world-level contact list with add, set-status, summon, summon-active, dismiss and delete operations, and it answers the script conditions from that list. **Emulator only.**

The practical conclusion is that the client tells an engine what a companion is and what it can do, and the engine must supply when it follows, when it fights and how it is summoned.

## 12. Companion combat kits

The three kit fields do not point at ability records. Each one points at an ability package named for a weapon family and a role.

| field | package it names on the dumped row |
| --- | --- |
| `_TankSpec` | `apc.companion.weapon_set.sniper_rifle.tank` |
| `_DpsSpec` | `apc.companion.weapon_set.sniper_rifle.dps` |
| `_HealSpec` | `apc.companion.weapon_set.sniper_rifle.healer` |

The naming explains the counts in section 4. There is one kit per weapon family per role, not one per companion, so 180 rows share 47, 46 and 45 distinct kits.

The weapon family comes from the weapon the companion holds, which the row names in `_WeaponSpec`. A companion that changes to another weapon family changes its whole kit.

### What each sniper rifle kit holds

The ability names below are the install's own, and the list is in the package's order.

**Tank, 10 abilities.** `abl.companion.tank_threat_booster`, `abl.player.proficiency.weapon.sniper`, `abl.companion.weapon_set.sniper_rifle.tank.aoe_attack`, `abl.player.proficiency.weapon.rifle`, `abl.player.proficiency.armor.shield`, `abl.companion.buff_controller_new`, `abl.companion.weapon_set.sniper_rifle.tank.single_target_taunt`, `abl.companion.weapon_set.sniper_rifle.tank.aoe_pull_mk2`, `abl.companion.weapon_set.sniper_rifle.tank.single_target_attack`, `abl.companion.weapon_set.sniper_rifle.tank.aoe_taunt`.

**Damage, 8 abilities.** `abl.companion.weapon_set.sniper_rifle.dps.execution_attack`, `abl.player.proficiency.weapon.sniper`, `abl.companion.weapon_set.sniper_rifle.dps.single_stun`, `abl.player.proficiency.weapon.rifle`, `abl.companion.buff_controller_new`, `abl.companion.weapon_set.sniper_rifle.dps.single_target_dot`, `abl.companion.weapon_set.sniper_rifle.dps.single_target_attack`, `abl.companion.weapon_set.sniper_rifle.dps.aoe_attack`.

**Healer, 12 abilities.** `abl.player.proficiency.weapon.sniper`, `abl.companion.trait.healer.ardent_protector.passive`, `abl.companion.weapon_set.sniper_rifle.healer.single_target_mez`, `abl.companion.trait.healer.ardent_protector.blaster`, `abl.player.proficiency.weapon.rifle`, `abl.companion.weapon_set.sniper_rifle.healer.channel_heal`, `abl.companion.buff_controller_new`, `abl.companion.weapon_set.sniper_rifle.healer.single_target_heal`, `abl.companion.weapon_set.sniper_rifle.healer.kolto_shell`, `abl.companion.trait.healer.threat_reduction`, `abl.companion.weapon_set.sniper_rifle.healer.single_target_hot`, `abl.companion.trait.healer.healers_mark`.

The kits read as roles rather than as a list of attacks. The tank kit holds two taunts, an area pull and a passive threat booster. The damage kit holds one burst attack, a stun, a damage over time and two area attacks. The healer kit holds a heal, a channel heal, a heal over time, an absorb and a mez.

Every kit also carries the same three shared abilities: the weapon proficiency for the companion's own weapon, the rifle proficiency, and `abl.companion.buff_controller_new`.

### The entry format is the standard one

Each kit is an ordinary ability package. `ablPackageAbilitiesList` (`40000009f4787f5b`) maps an ability id to an entry, and the entry holds the fields `docs/ABILITY-PACKAGES.md` already names. On these entries the AI chance is 1 or 100, the health threshold is unset at −1, and the required level is 1, which suits a kit the player never levels.

One ability's numbers show the scale. `abl.companion.weapon_set.sniper_rifle.dps.execution_attack` has a 20 second cooldown, a 1 second cast, a maximum range of 3.0 in the 10-metre unit, a single-target rule, the animation `rifleshot` and the effect visual `epp.agent.snipe.snipe_cast`.

One name does not fit its kit. The healer kit carries three `abl.companion.trait.healer.ardent_protector.*` abilities, and `ardent_protector` is a Guardian discipline name rather than a sniper rifle one. Why a sniper rifle kit reuses it is not known.

## 13. Open questions

1. `cntContactCategory` has 16 values and `cntFollowerCategory` has 18. Neither set has been named, so the contact list's sections are unknown.
2. The 189 info rows hold 141 names. Which specs share a name, and why, is not known.
3. Only the sniper rifle kits were read. The other weapon families account for the other 44 to 46 kit references and are untraced.
4. The damage and heal stat packages are the same reference on the dumped row while the tank package differs. Whether that holds on every row is not checked.
5. The two stat package references resolve to no named object, so what they point at is unknown.
6. Why the healer kit carries `ardent_protector` traits is not explained.
7. Nothing here has been compared with retail play. Every behavioural rule comes from the emulator or from inference.
8. `chrCompanionTable_Prototype` has 8 rows and 3 were dumped. The other five classes are unchecked.
