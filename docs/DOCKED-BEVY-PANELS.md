# Docked Bevy Panels and Custom Menubar Items

OpenHero runs SWTOR's Scaleform HUD inside Ruffle and renders the HUD as a transparent image overlay (`OverlayNode`). Because Ruffle renders on its own thread and Bevy owns the application window, Bevy UI panels can be docked directly onto any rectangular region of a Scaleform window—such as a `PreferencesWindow` page—without injecting complex interactive widgets into AVM1.

## How Docked Bevy Panels Work

1. **Expose the target rectangle and active state from AVM1 (`ruffle_core::external`)**
   - Query the Scaleform window or widget (for example, `WindowManager.getWindowManager().getWindow("PreferencesWindow")`) inside `mutate_with_update_context`.
   - Check whether the window is visible and the target tab or page is selected.
   - Read the `world_bounds(BoundsMode::Engine)` of the anchor clip (such as `mc_scrollListMask`) to get `[x_min, y_min, x_max, y_max]` in HUD stage pixels.

2. **Publish the dock state from `HudThread`**
   - `HudThread` updates a shared `Arc<Mutex<PrefsDockState>>` each tick when the stage is ready and exposes it via `HudThread::prefs_dock()`.
   - Keeping this lock-free of the main thread's Ruffle mutex lets Bevy read the rectangle every frame without blocking.

3. **Position and show the Bevy `Node` (`crates/openhero/src/menubar_ui.rs`)**
   - Spawn an absolute-positioned Bevy `Node` with `GlobalZIndex(20)` (above `OverlayNode`) and `Visibility::Hidden`.
   - When the dock state reports active, scale `[x_min, y_min, x_max, y_max]` from HUD pixels to Bevy window pixels and update `left`, `top`, `width`, and `height`.
   - Use the loaded `SWTOREuro` font (`GameUiFont`) and matching palette so the docked panel blends with the surrounding Scaleform chrome.

4. **Route pointer input cleanly (`crates/openhero/src/flash.rs`)**
   - In `pointer`, check whether the cursor is inside the active dock rectangle.
   - When it is inside (and no Ruffle drag is already held), send `Mouse::Leave` to Ruffle, set `game.hud_pointer = true`, and return early so Bevy handles clicks, hovers, and drags inside the docked panel while Ruffle continues to handle clicks on surrounding Scaleform buttons (tabs, Apply, OK, Cancel, Close).

## Custom Menubar Framework (`crates/flash_hud/src/menubar.rs`)

Top-bar icons and dropdown entries are configured through `MenubarConfig` and persisted to `menubar.txt` in the settings folder.

- **Categories (`MenubarCategory`)**: `Character`, `Content`, `Exploration`, `Social`, `Options`, and `Cartel`. Each category can be enabled or disabled (`enabled[i]`), and disabled icons are hidden and excluded from `as.Menubar.doLayout()`.
- **Moving or hiding built-in items**: Vanilla `MenuBarPulldownOption` objects are snapshotted once on `as.Menubar` with their original `on*PulldownSelect` handler name (`__openhero_orig_handler`). Moving an entry (such as `Collections`) to another icon preserves its original action when clicked.
- **Adding custom menu items**:
  1. Register a `MenuItemDef` in `ALL_MENU_ITEMS` in `crates/flash_hud/src/menubar.rs` using `custom("openhero_<id>", "<Label>", MenubarCategory::<DefaultCategory>)`.
  2. When selected in the HUD, `menubar_on_change` in `third_party/ruffle/core/src/external.rs` forwards `cmdOpenHeroMenubarSelect` with the item's `id` through `ExternalInterface`.
  3. Handle that `id` in `crates/openhero/src/flash.rs` (inside the `"cmdOpenHeroMenubarSelect"` match arm) to trigger any Bevy resource, window, or action.
