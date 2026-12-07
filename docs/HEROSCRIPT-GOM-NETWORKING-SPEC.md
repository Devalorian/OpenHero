# HeroScript, Game Object Model, Replication, and Networking Contract

This specification defines the observable scripting, data model, replication, and client-server transport contracts used by Star Wars: The Old Republic.

## Script Virtual Machine and External Function Binding

Gameplay rules, combat math, conversation timelines, and UI command handlers execute in compiled HeroScript bytecode rather than native client code.

- Native host functions are registered by a 32-bit FNV-1a hash of their uppercase ASCII name.
- Host bindings are organized into functional groups covering core math and data structures, Game Object Model (GOM) queries, scene and camera control, lighting and depth of field, facial animation, holograms, virtual stages, audio, physics, locomotion and combat behaviors, and Flash UI integration.
- Compiled client script bundles use the `SCPT` header format, and game object buckets use the `GAWB` container format.

## Game Object Model and Replication Schema

- The client loads its baseline schema and prototype database from `client.gom` at startup.
- Replicated schema and state updates cover eight object categories: associations, classes, enumerations, fields, GOM definitions, prototypes, script bytecode definitions, and script source definitions.
- Node and field updates stream incrementally into the local GOM and notify dependent scene and UI observers.

## Client-Server Transport and Process Split

- Client sessions connect through distinct service channels for area gameplay, chat gateways, mail, repository asset queries, metrics, and script compilation.
- Scene management and simulation run in the main client process, while 3D rendering commands stream over inter-process communication (IPC) to a separate renderer backend.
- Transport and archive layers use standard symmetric encryption (AES and Salsa20), public-key RSA, SHA-1/SHA-256 hashing, CRC32 checksums, and zlib/gzip compression.
