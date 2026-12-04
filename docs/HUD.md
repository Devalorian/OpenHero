# The HUD, drawn from the game's own movies

The last section of `UI-PARTS.md` covers the generic window route. This file is
about the combat HUD, which the game builds from many small movies rather than
one.

## What the install says

Every HUD element is its own movie, and the big movie `ui_hud` places none of
them. `ui_hud` is at path hash `f33c0454b1805346`, and `tor gfx <that hash>
--layout` reports one movie with no cuts and no regions: its art and geometry
arrive through symbols that it loads from library movies at run time, so the
element positions live in the ActionScript and in the GUI profile, not in
static placement tags.

The movies that carry the art:

| Element | Movie | What it holds |
| --- | --- | --- |
| Bar art | `bwaui_bars` | 68 named regions across 20 atlases, no stage |
| Focus bar | `bwaui_focusbar` | one 337x98 cut at `598,538` on atlas 81 |
| Portraits | `bwaui_portrait` | 14 stage placements, the portrait window |
| Action bars | `bwaui_quickslots` | slot frames and key labels |
| Cast bar | `bwaui_castbar`, `bwaui_castbar_container` | the cast bar and its container |
| Experience | `bwaui_experiencebarswindow` | the experience bars |
| Menus and utilities | `bwaui_menubar`, `bwaui_utilitybar` | the menu bar and utility bar |

### Naming the atlases

The archive keys interface art by the hash of the path the game loads it by, so
`/resources/gfx/gfx_production/<name>` settles which picture a movie means.
`tor gfx --link` tries that path first and falls back to the size when it is
missing. Across all 448 movies, 130 of the 135 picture names now name one
picture each, where before only 1 did. The HUD's own atlases come out as:

- `bwa_uitexture_9.dds` is `cf6366d79f33fc1a`, named `bars.metal`, the bar frames.
- `bwa_uitexture_19.dds` holds `greenLabeled`, a 185x6 fill at `514,1011`.
- `bwa_uitexture_16.dds` holds `pvpRed` and `pvpPurple`, 262x10 fills at `299,1013` and `563,1013`.
- `bwa_uitexture_10.dds` holds `thickGreenBar`, 16x16 at `622,936`.
- `bwa_uitexture_61.dds` holds `restXp` 67x10 and `blue_segments_short` 148x6.
- `bwa_uitexture_54.dds` is `40beff5184097fe9`, named `hud.dial`.

Four picture names have neither a path in the archive nor a size only one
picture has, and one name matches two pictures. They are worth a look before
anything draws them.

### Where the elements sit

`/resources/gfx/profiles/default.xml` holds one node per HUD element, with
`anchorXOffset`, `anchorAlignment`, `anchorYOffset`, `scale`, `alpha` and
`enabled`. The player's frame is `PlayerPortrait`: anchor 8, offsets -245 and
-41, scale 1. Placement belongs to that file, so the native HUD reads it rather
than hard-coding positions.

### The profile, read

`tor ui --profile` reads that file and prints 172 elements. Each line gives the
element's name, its anchor code, its x and y offset, its scale, its alpha and
whether it is enabled.

The anchors the HUD needs are pinned by evidence where two elements are
symmetric about the centre:

- `PlayerPortrait` is anchor 8 at -245, -41, and `TargetPortrait` is anchor 8 at
  245, -41. So anchor 8 is the bottom centre of the screen, x runs right from
  the centre, and y runs up from the bottom edge.
- `ExperienceBars` is anchor 8 at 0, 0: flush with the bottom edge, under the
  player's frame.
- `QuickBar1` is anchor 8 at 0, -23, so the action bar's bottom sits 23 pixels
  above the screen's bottom.
- `CombatState` is anchor 8 at -2, -87, `TemporaryAbilityBar` at 0, -195 and
  `PlayerCastbar` at 0, -270.
- `PlayerPositiveEffectTray` is anchor 8 at -374.5, -162.8 and
  `PlayerNegativeEffectTray` at -374.5, -196.1, so the buffs sit left of the
  player's frame, above its bottom edge.

Two of the codes are pinned, and both are corroborated by the reference
screenshot:

- 8 is the bottom centre. `PlayerPortrait` at -245 and `TargetPortrait` at 245
  are mirror images about the centre, and the screenshot shows both frames at
  the bottom, one either side of the action bars.
- 7 is the top centre. `MenuBar_v2` is at 0, 0 and its row of icons is centred
  in the screenshot, and `PhaseIndicator` at 0, 44 is the instance name that
  sits directly under those icons.

The y axis points down from the anchor point, so a bottom-anchored element has
a negative y: the player's frame is 41 pixels above the bottom edge because its
y is -41.

The rest are a reading and not a fact. 4 fits the right edge, because
`MissionTracker` sits there with a height of 500 and the screenshot puts the
tracker on the right. 5 fits the bottom right, because `utilityBar` is at
-0.6, -0.6, flush into that corner. 1 and 3 fit the bottom left and the left
edge, through the chat panel's 340 offset and 400 width and through the party
frames and conversation portraits, but nothing independent pins them. 2 and 6
have no reading that survives the numbers.

The profile also spells the offsets two ways, `anchorXOffset` for a unit frame
and `anchorOffsetX` for a chat panel, and it gives a size to the panels that
need one: the mission tracker carries a height of 500 and a chat panel its
width and height. The reader takes both spellings and all four size fields.

### The five names that did not link

None of them is art a HUD element draws, which is why the HUD's own artwork is
already complete:

- `bwa_uitexture_99.dds` (39x39), `bwa_uitexture_100.dds` and
  `bwa_uitexture_101.dds` (19x19) are asked for by
  `bwaui_library_components_src`, a 1200x1200 authoring source library.
- `bwa_uitexture_136.dds` (54x54) is asked for by `bwaui_slot_new`.
- `bwa_uitexture_103.dds` (128x128) matches 188 pictures and is asked for by
  `bwaui_overlay_gemini`, a 1920x1080 full-screen overlay.

## The player frame

The frame's place is the profile's, and its parts are the game's own cuts:

- The portrait sits inside the frame, and the viewer already draws the face.
- The health bar's fill is `greenLabeled`, 185x6 on atlas 19 at 514,1011.
- The resource bar's fill is the class colour: `pvpRed` or `pvpPurple` are
  262x10 on atlas 16, and `blue_segments_short` is on atlases 61 and 56.
- The bar frames are `bars.metal`, atlas 9, `cf6366d79f33fc1a`.

The frame's own size is not in the profile, which places an element but does
not size it, and the bars' authoring sizes come from the regions. The first
drawing should place the portrait and the two bars at the profile's anchor 8,
-245, -41, and compare against `OpenHero_Reference/UI References/default
interface.png`, which is a reference and not a source.

## Order of work

1. Read `default.xml` into a table of element name to anchor, offset, scale,
   alpha and enabled, and into the viewer's model.
2. Player frame: portrait disc inside the frame art, health bar with the
   `greenLabeled` fill, the class resource bar in its own colour, the name and
   the level, at the profile's anchor and offset.
3. Action bars from `bwaui_quickslots`, with the key labels and cooldowns the
   viewer already tracks.
4. Target frame and cast bars.
5. Compare each element against the Ruffle HUD, which draws the real movie.
