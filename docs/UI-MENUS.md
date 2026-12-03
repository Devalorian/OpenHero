# Menus: building them from the game's elements, and adding to the ones it has

**Status: the tag writer is built and tested; the menu loader and the click
plumbing are design.** `crates/fmt_swtor/src/swf.rs` writes Scaleform movies
and splices tags into one of the game's (`Movie`, `piece`, `solid`, `text`,
`sprite`, `place`, `export`, `nine_slice`, `insert`, `highest_character`), and
its ten tests read every byte back through `swf` — the crate Ruffle itself
parses with — and through `gfx`. Nothing calls it yet: `flash_hud` has no menu
loader and nothing splices a block into a movie at load. This document is the
route from the one to the other, and says plainly which step is proved.

- [1. What the interface gives us](#1-what-the-interface-gives-us)
- [2. The elements, and the one join that works](#2-the-elements-and-the-one-join-that-works)
- [3. Building a menu](#3-building-a-menu)
- [4. Injecting into a movie that already exists](#4-injecting-into-a-movie-that-already-exists)
- [5. Clicks, text and where a menu sits](#5-clicks-text-and-where-a-menu-sits)
- [6. Mods](#6-mods)
- [7. What is proved, and what needs a screen](#7-what-is-proved-and-what-needs-a-screen)
- [8. Build order](#8-build-order)
- [9. Open questions](#9-open-questions)

## 1. What the interface gives us

The game draws its windows with Scaleform, and everything needed to compose
with it is already read by the code:

| what | where it is | read by |
|---|---|---|
| 130 texture sheets, 2048 or 1024 a side, DXT5 | `main_gfx_1.tor` | `swtor_world::ui::textures` |
| 448 movies (`CFX` 10) | the same archive, `/resources/gfx/gfx_production/<name>.gfx` | `fmt_swtor::gfx`, `tor gfx` |
| the rectangle each movie cuts from which sheet, and the symbol that paints it | tag 1008, tag 56 | `Movie::regions`, `Movie::symbols`, `tor gfx --layout` |
| the picture each widget asks for, by the artist's name | tag 1009 | `Movie::images` |
| 16 vector fonts in one library | `/resources/gfx/fonts/swtor_fonts.gfx` | `flash_hud::load_game_ttf`, `flash_hud::register_font_library` |
| 164 interface colours, by name and hex | the `guiColorTablePrototype` record | `GameData::colour_table` |
| every window's anchor, offsets, scale and switches | `/resources/gfx/profiles/default.xml` | `GameData::profile`, replayed by `FlashHud::apply_profile` |
| the interface's own words | `/resources/<lang>/str/gui/*.stb` | `GameData::string`, `loc:` keys through `TEXT_TRANSLATOR` |
| a running Scaleform player | `third_party/ruffle` | `FlashHud` |

Two of those are worth naming as the seams this design leans on. Every movie
the HUD plays is fetched through **one function**, `GameData::movie`
(`crates/flash_hud/src/game.rs`): Ruffle asks for a file name, the hook in
`flash_hud/src/lib.rs` hands the name to it, and it converts the install's
movie on the way. Anything that wants to add to a movie, or to invent one,
has exactly that one place to do it.

And the game's own windows are placed by **data**, not by code: the profile's
`handleGUIOptionChange` calls move each component, which is how the same
`ui_hud` fits 1080 and 1440 and how a player's dragged window keeps its
place. A menu that wants to move with a window has to be a component of that
window, not a picture pasted over the frame.

## 2. The elements, and the one join that works

An "element" is a rectangle of one of the sheets: the button behind a menu
row, the nine parts of a frame, a scroll arrow, a tab. The movies already
carry those rectangles. What they do not carry is a usable link from the
name they ask for (`bwa_uitexture_41.dds`) to the archive entry: the archive
files by path hash, and no spelling of the names hashes to an entry
(`docs/UI-ART-HANDOFF.md`; the probe of about a hundred spellings found
nothing). That is why `tor gfx --link` joins by size instead, and why only
four names have a picture.

The route that is proved is the other one: **the hash and the rectangle**.
`data/ui/sprites.txt` holds `name hash x y width height`, `viewer_hud::uiart`
decodes the sheet by hash and crops it, and one line of it is in use today
(`slot.frame`, cut at 491,194 from `321332dba40eb4d8`, which is
`bwa_uitexture_41.dds`). The hash came from the size join and the rectangle
from `bwaui_lib_textboxes`' own tag 1008, and the crop was checked by eye
against its neighbours in the sheet. That is the pattern for every element:
**a hash that is content, and a rectangle the game itself drew.**

So the catalogue is generated, not guessed:

```
tor gfx --layout | grep -A20 'bwa_uitexture_41.dds'
```

prints every region cut from the four sheets whose hash is known, with the
symbol that paints it — `PullDown` at 213,34, 41 by 31 for the dropdown
button; the answer to the coordinates question is already in the file. A new
`tor gfx --cuts` (step 3 below) would print those rows in `sprites.txt` form,
once per region, and a person names each one once.

The 104 names that match more than one sheet stay unresolved. Nothing here
depends on resolving them: a menu is built from the elements a person has
named, and every element is checked by looking at it. When a name is
settled, its whole sheet's cuts become usable at once.

## 3. Building a menu

A menu is a movie, built from pieces at load, and it goes through the same
converter as the game's (`convert` writes each cut as a `DefineBitsLossless2`
and drops the three Scaleform tags). The writer speaks the game's own
container so that this is true, and so that what it writes can be spliced into
a game movie later:

```rust
use fmt_swtor::swf::{Movie, Place, Rect, Text, Inset, nine_slice};

let mut menu = Movie::new(320.0, 240.0, 30.0).named("openhero_menu");
let sheet = menu.picture("bwa_uitexture_41.dds", 1024, 512);

// A frame that stretches without stretching its corners.
let corner = Rect { x: 491.0, y: 194.0, width: 28.0, height: 28.0 };
let area = Rect { x: 0.0, y: 0.0, width: 320.0, height: 180.0 };
for place in nine_slice(&mut menu, sheet, corner, area, Inset::all(9.0), 1) {
    menu.place(&place);
}

// A backdrop, a label in the game's font, a row.
let back = menu.solid(320.0, 180.0, [10, 12, 16, 235]);
menu.place(&Place::new(20, back, 0.0, 0.0));
let label = menu.text((300.0, 20.0), &Text { size: 15.0, value: "loc:5:targetbar".into(), ..Text::default() });
menu.place(&Place::new(21, label, 10.0, 6.0));
menu.export("openhero_menu", back);
menu.show_frame();

let gfx: Vec<u8> = menu.build();     // a CFX, like the install's own
```

What each call becomes:

| call | tag | what it is |
|---|---|---|
| `picture` | 1009 | the sheet asked for, by the name the game's movies use |
| `piece` | 1008 + 22 | one cut, and a shape that draws it one texel to a pixel |
| `solid` | 32 | a `DefineShape3` of one colour |
| `text` | 37 | a `DefineEditText` naming `SWTOREuro` as a device font class |
| `sprite` | 39 | elements held together, one frame |
| `place` | 26 | where and at what scale, with a depth, a name and a clip depth |
| `export` | 56 | the name ActionScript gets it by |
| `show_frame` | 1 | the end of a frame |
| `named` | 1000 | the movie's own name, never written into an injected block |

Two properties of the game's own shapes make a menu from cuts practical, and
both are copied rather than invented. A cut's fill is **clipped** (`0x41`),
so scaling it samples only inside the cut — a nine-sliced edge cannot bleed
in the atlas's neighbouring art. And the fill's matrix scales texels to
twips at 20, so a piece drawn at its own size is exactly the art's size, and
a stretched edge is a placement matrix, not a resampled picture.

A menu built this way is also visible to the reader the tools already use:
`gfx::read` reports its pictures, regions, cuts and exported symbols exactly
as it does for the install's own movies. That is how the writer is tested,
and it is how a person would check a new menu without opening a window.

## 4. Injecting into a movie that already exists

The override folder can replace a `.gfx`, but that is the wrong tool: a
rebuilt movie would ship the game's own art, and would stop matching the
moment a patch changes the window. Injection is the other way round — the
game's bytes stay, ours are added, and the movie is still the install's.

`insert(movie, block, frame)` does it at the tag level: it inflates the
movie, copies its tags unchanged and in order, and splices the block in
before the show-frame that ends the chosen frame (frame 1 by default). If the
movie has fewer frames than asked for, the block goes before the end tag with
as many frames added as it needs, and the header's frame count is raised.

```rust
use fmt_swtor::swf::{insert, highest_character, Movie, Place};

let host = install.read("/resources/gfx/gfx_production/bwaui_menubar.gfx")?;
let base = highest_character(&host)? + 1;

let mut block = Movie::new(320.0, 240.0, 30.0).first_character(base);
let sheet = block.picture("bwa_uitexture_41.dds", 1024, 512);
let button = block.piece(sheet, Rect { x: 213.0, y: 34.0, width: 41.0, height: 31.0 });
block.place(&Place::new(90, button, 240.0, 2.0).named("openhero_button"));
block.export("openhero.button", button);

let patched = insert(&host, &block.tags(), 1)?;   // the game's movie, plus ours
let swf = convert::convert(&patched, |name| picture(name))?;
```

The pieces that make it safe, each of which has a test:

- **Character ids do not collide.** A movie's dictionary is keyed by the id a
  shape, sprite or picture claims. `highest_character` reads every defining
  tag (including the game's 1008 and 1009), and `first_character` numbers the
  block above it.
- **Frame 1 is the place to add to a window.** A window that already exists
  is on screen; a block added to a later frame is only seen if the movie
  loops there. The tests check the block lands before the host's first
  show-frame and that the host's own cut still draws.
- **Depths and clip depths are ours.** A placement names its depth; a
  clip depth masks everything under it, which is how a scrolling list's rows
  are cut at the frame's edge without a new shape.
- **Splice before conversion, not after.** A block spliced into the `CFX`
  carries tag 1008 and 1009 for its cuts, which is what `convert` wants; a
  block spliced into an already-converted SWF must not, and must place
  `DefineBitsLossless2` itself. The two are not interchangeable, and the
  order is what keeps a block's art on the one path that is tested against
  the install. The block never carries a name tag either: a name inside a
  spliced movie would rename the host.

Injection belongs in the same seam as everything else, `GameData::movie`,
on the install's movie before it is converted — so a block's cuts come out
as bitmaps through the same path as the host's own:

```rust
let converted = self.read(&format!("{GFX}/{stem}.gfx")).and_then(|bytes| {
    let bytes = menus::patch(&stem, bytes);          // new: the block, if any
    match convert::convert(&bytes, |p| self.picture(p)) { /* as today */ }
});
```

`menus::patch` is a small table of `stem -> block`, read once from
`data/ui/menus/` and from mods (§6). Nothing else in the HUD changes; every
`loadMovie` in the game's own ActionScript passes through it, including the
42 components `ui_hud` loads.

A second, more surgical target is the converted SWF itself, for an element
that is already a bitmap (no cut needed). That is the same splice at the
plain-SWF level, with `Movie` writing `DefineBitsLossless2` instead of a
1008/1009 pair; it is deliberately not built yet, because the CFX route
covers everything a menu needs and keeps one authoring model.

## 5. Clicks, text and where a menu sits

**Text.** A field names `SWTOREuro` (or `Trajan Pro 3`, `Fraktur`, any of the
sixteen) as a *font class*, and Ruffle resolves it through the device fonts
`flash_hud` already registers from `swtor_fonts.gfx`. Nothing is embedded, so
a menu does not carry the game's fonts and does not go stale when a patch
updates them. A field's initial text can be a `loc:<id>:<table>` key, which
`TEXT_TRANSLATOR` already replaces from the install's own `str/gui` tables;
and a field with a variable name can be written later from Rust:

```rust
hud.set("_root.openhero_menu.title", "text", Value::String("Roster".into()));
```

**Colours.** Read them from `GameData::colour_table` rather than writing
hex into the menu definition, so a menu follows the game's palette and a
player's colour settings, and a patch that recolours the interface recolours
the menu with it.

**Position.** A menu that belongs to a window is a component of it: the
block is injected into that window's movie, so the profile's own
`handleGUIOptionChange` moves it, and a dragged window takes it along. A menu
that stands on its own is placed in `ui_hud`'s root and moves with the
screen; the host can move or rescale it at runtime through the AVM1 path
helpers (`FlashHud::set` and `FlashHud::call`), which is what a resize
handler would use to keep it under the cursor.

**Clicks** have two routes, and the cheap one needs no ActionScript at all:

1. *The host decides.* The menu's rectangles are known where the menu was
   built, so the viewer hit-tests the mouse against them and calls the movie
   back: `FlashHud::call("_root.openhero_menu", "onRow", vec![3.0])`. The
   movie only draws; the game side is Rust. This is a day's work and needs
   no new tag writer.
2. *The movie decides.* A click is a button action (tag 34's button records)
   or a `DoAction` (tag 12) that calls
   `ExternalInterface.call("openHeroMenuRow", 3)`, which the bridge's
   `call_method` answers beside `getsGUIColorTable` and the rest. This is
   the faithful route — it is how SWTOR's own menus work — and it needs an
   AVM1 writer for `constantPool`/`push`/`getVariable`/`callMethod`. That is
   the one piece of the interface's own machinery this design has not
   written.

Hover states are the first route's natural companion: a row is two
placements (a normal cut and a lit cut) and the host swaps which one is
visible through the same call.

## 6. Mods

A menu is data, and data belongs in a package (`docs/MODS.md` §5):

```
override/roster/
  mod.txt
  menus/roster.txt        # the menu: pieces, places, text keys
  menus/inject/           # which movie, which frame, which depth
    bwaui_menubar.txt
```

The definition names elements (`sprites.txt`'s names), text keys and depths;
none of it is game content, so it can ship in a package without breaking the
project's rule. `affects cosmetic` is honest for a menu that only draws; a
menu that sends a command the sim reads is `affects sim`, and the manifest's
own check already catches the mismatch between the declaration and a
`records/` or `data/` folder. A package's fingerprint covers the menu files
like any other, so two players can tell whether they run the same menu set.

## 7. What is proved, and what needs a screen

`cargo test -p fmt_swtor` runs ten tests over the writer, and each one checks
a different property:

| test | what it proves |
|---|---|
| a movie reads back as the pictures, cuts and symbols | `gfx` (an independent reader) finds our picture, region, cut and exported symbol |
| a placed piece stretches by its placement | the cut stays the source rectangle; the stage rectangle follows the matrix |
| a nine-slice draws nine pieces | nine placements, corners at their own size, middle stretched, no repeated cut |
| a text field is the game's own font | Ruffle's reader returns `SWTOREuro`, the size, colour, align, variable and text |
| a solid shape is four straight edges | Ruffle's reader sees one colour fill and four edges that close |
| a piece's shape fills its region | the bitmap fill names the region and scales texels at 20 |
| an injection keeps the host's tags | the host's cut still draws; the block is before frame 1's show-frame |
| an injection past the last frame | the frame count is raised and the movie still reads |
| a block above the host's ids | character numbering starts where the host ends |
| a movie with no frame | it still has one, and reads |

What is **not** proved here: that Ruffle draws it. This host has no GPU, no
install and no `ruffle_core` build, so nothing in this session saw a pixel.
The first person at a machine should run the viewer with
`OPENHERO_FLASH_HUD=1`, a temporary menu injected into `bwaui_menubar`, and
look at three things in order: the frame's cut lands in the window's corner,
the label is in `SWTOREuro` and reads a real `str/gui` string, and the menu
moves with the window when the profile is applied. If the text shows but the
art is magenta, the picture lookup in `GameData::picture` is the reason (see
step 2 below), not the writer.

## 8. Build order

1. **A menu served from `GameData::movie`.** `flash_hud::menus` reads
   `data/ui/menus/*.txt`, builds each with `fmt_swtor::swf`, and answers a
   `loadMovie("openhero_menu")` with it. Check: `tor gfx` on the built bytes,
   then one screenshot. This is the smallest end-to-end slice.
2. **Artist's name to archive hash.** `GameData::picture` asks for
   `/resources/gfx/gfx_production/bwa_uitexture_41.dds` and gets nothing,
   because no spelling hashes. Give it a name table (grown from
   `data/ui/pictures.txt`) so both the game's movies and ours draw real art
   instead of the converter's magenta checker. Check: the HUD's log stops
   reporting missing pictures, and one widget's pixels match the sheet crop.
3. **`tor gfx --cuts`.** Print every region cut from a sheet whose hash is
   known, in `sprites.txt` form, with its symbol. Check: the four linked
   sheets produce a list a person can name from the contact sheet.
4. **Clicks by the host.** Hit-test the authored rectangles and call the
   movie back. Check: a row highlights and reports its index in the log.
5. **Injection into a real window.** One button in `bwaui_menubar`, at a
   free depth, on frame 1. Check: the window's own contents are unchanged and
   the button draws where the profile puts the bar.
6. **Mods.** A package with `menus/`, loaded in package order. Check:
   `tor check` lists it, and its fingerprint changes when the menu changes.
7. **ActionScript.** A `DoAction` writer for the movie-decides route, so a
   menu can carry its own handlers and the host is not in the click path.
8. **The long pole.** Settle the remaining 104 picture names against the
   game. Every one that is settled multiplies the usable elements.

## 9. Open questions

- Whether a menu should be a component of a window's movie or a movie of its
  own in `ui_hud`. Components move for free but live inside another movie's
  dictionary; a root movie is simpler but must be moved by the host.
- Whether the host or the movie should own a menu's state. The host route is
  cheap and testable without a screen; the ActionScript route is faithful and
  lets a mod ship behaviour.
- Whether `data/ui/sprites.txt` is the right home for the catalogue once it
  is a few hundred lines, or whether elements want their own file with the
  movie and symbol each came from (they are worth keeping: a symbol name is
  how a library region is asked for by name).
- Whether a nine-sliced frame should be nine shapes (as now, one per piece)
  or one shape with nine fills. The second is fewer characters and the same
  pixels; nothing needs it yet.
