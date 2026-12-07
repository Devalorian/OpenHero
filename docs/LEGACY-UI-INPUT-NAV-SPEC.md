# Legacy UI, Map Compositors, Input, and Navigation Contract

This specification defines the observable legacy UI hosting, map texture compositing, input routing, and client-side pathing contracts used by Star Wars: The Old Republic.

## Native UI Tree and Input Routing

- Flash HUD and menu movies sit inside a hierarchical native UI control tree that provides focus management, visibility gating, and mouse/keyboard event routing.
- Raw operating-system mouse, wheel, keyboard, and character events are packaged into typed input events and dispatched to the focused control.
- Interactive controls gate input on an enabled flag, track left and right mouse button state independently, and intercept `Ctrl+V` for clipboard paste in text input fields.

## Map Texture Compositing

- Dedicated world-map and minimap compositors render area map tiles, water and grid overlays, and hexagonal fog-of-war masks into live `B8G8R8A8` render targets.
- Those render targets are exposed to the Flash UI through `img://rtt_worldmap` (`1024x1024`), `img://rtt_smallmap` (`256x256`), and `img://rtt_minimap` (`256x256`), and rebuild automatically after graphics device resets.

## Client Path Followers and Navigation Data

- Scripted and looping world motion (such as patrol routes, shuttles, and moving props) uses waypoint and spline path followers driven by path and waypoint records in `area.dat`.
- Client-side navigation tooling reads `server/tbl/kynpathability.tbl` to classify asset pathability into `PT_WALKABLE`, `PT_WALKABLE_AVOID`, and `PT_NOT_WALKABLE` for offline navmesh generation and debug visualization, while runtime NPC pathfinding executes on the server.
