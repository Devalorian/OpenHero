# Archives, World Streaming, Terrain, Water, and Visibility Culling Contract

This specification defines the observable archive streaming, area binary layout, terrain, water, foliage, and room visibility contracts used by Star Wars: The Old Republic.

## Archive Streaming and Spatial Preloading

- Game assets ship in MYP archive files (v4 through v6) backed by asynchronous 64-bit file I/O and prioritized multi-threaded read queues.
- As the camera moves through an area, a spatial layer grid issues directional cone preloads and radial point preloads to stream upcoming assets before they enter the view frustum.
- Loaded node transforms and property values are cached to avoid repeated archive parsing during area traversal.

## Area and Room Binary Record Categories

- **`area.dat` records.** An area binary contains a header, area settings, asset table entries, room entries, environment lighting schemes, spline paths, waypoints, terrain textures, environment materials, dynamic detail (DYD) textures, and DYD channel color, data, and bounding-box tables.
- **`room.dat` records.** Each room binary contains a header, room settings, placed node entries, node property entries, proxy property entries, and a list of potentially visible neighboring rooms.

## Terrain, Water, and Vegetation

- **Terrain heightmaps.** World terrain streams in chunks from `.hms` heightfield data with `.emt` environment material splats and dynamic detail grass channels. Terrain heightmaps support region locking, chunk prefetching, and thread-safe collision queries.
- **Water.** Water surfaces load from water asset definitions (such as `basewater.wtr`) and submit surface parameters to the renderer as dedicated water proxies.
- **Foliage.** Trees use SpeedTree `.spt` assets with distance-scaled level of detail (`SpeedTreeDistanceScale`).

## Portal and Room Visibility Culling

- Indoor and outdoor areas partition geometry into bounded cells connected by physical portals and regions of influence.
- Visibility culling runs separate passes each frame for the main camera and for shadow-casting lights, using mesh and oriented bounding-box occluders alongside portal traversal.
