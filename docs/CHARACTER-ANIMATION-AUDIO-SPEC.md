# Character Assembly, Cloth, Animation, and Audio Contract

This specification defines the observable dynamic character assembly, texture atlasing, cloth physics, skeletal animation, and audio contracts used by Star Wars: The Old Republic.

## Dynamic Character Assembly and Texture Atlasing

- Characters are configured from `.dyc` dynamic model specifications that combine modular body, head, and armor meshes onto a shared skeleton.
- Modular character textures are baked asynchronously into combined body and head texture atlases consumed by the `AtlasBody` and `AtlasHead` rendering shaders (and their matching depth-prepass and shadow-map shaders).
- Attached props and hit volumes track named skeleton bones.

## Cloth Simulation

- Cloth behavior loads from `.clo` constraint and collision definitions attached to dynamic character models.
- Cloth physics steps asynchronously on a dedicated simulation worker thread and can be toggled globally (`DoClothSimulation`) or independently during conversations (`DoClothSimInConversation`).

## Skeletal Animation Resources

- Static and skeletal models use Granny3D `.gr2` meshes and skeletons.
- Character animation state machines load from `.mph` Morpheme networks paired with compressed `.jba` skeletal clip libraries stored under `anim/`.
- Animation networks and compressed clip libraries load asynchronously and notify attached character nodes once ready.

## Audio Runtime Contract

- The audio engine streams `.bnk` sound banks and `.acb` voice/audio bundles directly from the archive repository through custom asynchronous stream hooks.
- Placed 3D world emitters drive ambient environmental audio, while combat and cutscene visual effects trigger 2D and 3D one-shot sounds.
- Music can be muted globally (`DisableMusic`), and pre-rendered cinematic movies activate the `mixsnapshot_prerendered_cinematic` audio mix snapshot.
