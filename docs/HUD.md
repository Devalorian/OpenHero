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
