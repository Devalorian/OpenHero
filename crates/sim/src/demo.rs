//! The practice arena without a window: the player, melee and ranged
//! enemies that fight back, and placeholder abilities, with the demo
//! rotation in the priority format players edit. Every number here is a
//! placeholder until the faithful combat model (DESIGN.md, Queue).

use crate::ai::Brain;
use crate::resolve::{Attack, DamageType};
use crate::{AbilityDef, Defence, Unit, World};
use play::EntityId;
use play::rotation::{self, Priority, ability};
use swtor_prep::combat::{Activation, Pool};

/// The player's entity in the arena.
pub const PLAYER: EntityId = EntityId(1);

/// Placeholder abilities: the slot each sits in on bar 0, and its name.
pub const DEMO_SLOTS: [&str; 6] = [
    "demo.strike",
    "demo.slam",
    "demo.bleed",
    "demo.charge",
    "demo.blast",
    "demo.kick",
];
pub const BASIC_ATTACK: &str = "demo.attack";

/// A demo rotation in the priority format players edit.
pub const DEMO_ROTATION: &str = "discipline demo
use demo.bleed  if ready, in_range, target_debuff_missing demo.bleeding
use demo.charge if ready, in_range
use demo.slam   if ready, in_range, resource_at_least 3
use demo.strike if ready, in_range
";

/// The enemies' abilities, and what each teaches.
pub const FOE_SLASH: &str = "foe.slash"; // blockable
pub const FOE_HEAVY: &str = "foe.heavy"; // wound up: block it to stagger
pub const FOE_BOLT: &str = "foe.bolt"; // blaster fire: blockable
pub const FOE_ZAP: &str = "foe.zap"; // Force: unblockable, interrupt it

/// The arena: the player, melee and ranged practice enemies that fight
/// back, placeholder abilities.
pub fn demo_world() -> (World, Priority) {
    let mut w = World::default();
    // Placeholder numbers until the faithful combat model (DESIGN.md, Queue).
    let mut me = Unit::new(PLAYER, 300_000, [0, 0, 0], false);
    me.resource = Pool::new(0, 1_000, 0, 0);
    w.units.push(me);
    let melee_foes = [(0, 900), (500, 1300), (-600, 1200), (1200, 400)];
    let ranged_foes = [(-1100, 300), (200, -1000)];
    for (i, (x, y)) in melee_foes.iter().chain(&ranged_foes).enumerate() {
        let mut u = Unit::new(EntityId(10 + i as u32), 60_000, [*x, *y, 0], true);
        u.speed = 12;
        let ranged = i >= melee_foes.len();
        u.brain = Some(if ranged {
            Brain::new(
                [*x, *y, 0],
                vec![ability(FOE_ZAP), ability(FOE_BOLT)],
                1_500,
            )
        } else {
            Brain::new(
                [*x, *y, 0],
                vec![ability(FOE_HEAVY), ability(FOE_SLASH)],
                300,
            )
        });
        w.units.push(u);
    }
    let melee = 450;
    let def =
        |name: &str, damage: i64, range: i32| AbilityDef::instant(ability(name), damage, range);
    let mut attack = def(BASIC_ATTACK, 600, melee);
    attack.builds = 50;
    let mut strike = def("demo.strike", 1_200, melee);
    strike.builds = 100;
    let mut slam = def("demo.slam", 4_000, melee);
    slam.cost = 300;
    let mut bleed = def("demo.bleed", 500, 1_000);
    bleed.debuff = Some((ability("demo.bleeding"), 15_000));
    bleed.attack = Attack::Ranged;
    bleed.damage_type = DamageType::Internal;
    let mut charge = def("demo.charge", 2_500, 3_000);
    charge.cooldown = 15_000;
    let mut blast = def("demo.blast", 5_000, 3_000);
    blast.activation = Some(Activation::Cast { ms: 1_500 });
    blast.attack = Attack::Force;
    blast.damage_type = DamageType::Kinetic;
    blast.interruptible = true;
    let mut kick = def("demo.kick", 300, melee);
    kick.on_gcd = false;
    kick.cooldown = 10_000;
    kick.interrupts = 4_000;
    // Enemies.
    let mut slash = def(FOE_SLASH, 900, 350);
    slash.cooldown = 2_500;
    let mut heavy = def(FOE_HEAVY, 4_500, 350);
    heavy.activation = Some(Activation::Cast { ms: 1_400 });
    heavy.defence = Defence::Staggers;
    heavy.cooldown = 9_000;
    let mut bolt = def(FOE_BOLT, 700, 2_000);
    bolt.attack = Attack::Ranged;
    bolt.damage_type = DamageType::Energy;
    bolt.cooldown = 2_000;
    let mut zap = def(FOE_ZAP, 3_500, 2_000);
    zap.activation = Some(Activation::Cast { ms: 2_000 });
    zap.defence = Defence::Unblockable;
    zap.attack = Attack::Force;
    zap.damage_type = DamageType::Internal;
    zap.interruptible = true;
    zap.cooldown = 12_000;
    w.abilities = vec![
        attack, strike, slam, bleed, charge, blast, kick, slash, heavy, bolt, zap,
    ];
    (w, rotation::parse(DEMO_ROTATION).expect("demo rotation"))
}
