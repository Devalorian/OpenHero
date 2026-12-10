//! Buffs and debuffs from effect records (`aura`).

use super::*;
use crate::aura::{Absorb, AuraDef, AuraTick, AuraUse, Stat, resolve_bar};
use crate::resolve::Stats;
use play::rotation::ability;

const ME: EntityId = EntityId(1);
const FOE: EntityId = EntityId(2);

/// Two units with certain outcomes (no defence, no criticals, no armour),
/// and abilities that leave the given auras.
fn world(abilities: Vec<AbilityDef>) -> World {
    let mut w = World::default();
    let mut me = Unit::new(ME, 100_000, [0, 0, 0], false);
    me.target = Some(FOE);
    let mut foe = Unit::new(FOE, 100_000, [0, 300, 0], true);
    foe.target = Some(ME);
    w.units = vec![me, foe];
    for u in &mut w.units {
        u.stats = Stats {
            defence: 0,
            crit: 0,
            armour: 0,
            resist: 0,
            shield: 0,
            ..Stats::PLAYER
        };
    }
    w.abilities = abilities;
    w
}

fn strike(name: &str, damage: Centi, auras: Vec<AuraUse>) -> AbilityDef {
    let mut d = AbilityDef::instant(ability(name), damage, 400);
    d.on_gcd = false;
    d.auras = auras;
    d
}

fn on_target(aura: AuraDef) -> AuraUse {
    AuraUse {
        aura,
        on_self: false,
    }
}

fn on_self(aura: AuraDef) -> AuraUse {
    AuraUse {
        aura,
        on_self: true,
    }
}

fn use_(w: &mut World, who: EntityId, a: &str) -> Vec<Event> {
    w.step(&[(
        who,
        Intent::Use {
            ability: ability(a),
            aim: Aim::None,
        },
    )]);
    w.events.clone()
}

fn run(w: &mut World, ms: Ms) -> Vec<Event> {
    let mut out = vec![];
    for _ in 0..ms / TICK {
        w.step(&[]);
        out.extend(w.events.iter().cloned());
    }
    out
}

fn hp(w: &World, who: EntityId) -> Centi {
    w.unit(who).unwrap().hp
}

#[test]
fn a_debuff_lands_with_its_strike_and_runs_out() {
    let mut trauma = AuraDef::new(ability("t.trauma"), 6_000);
    trauma.positive = false;
    trauma.stats = vec![(Stat::HealingTaken, -200)];
    let mut w = world(vec![strike("t.slash", 1_000, vec![on_target(trauma)])]);
    let events = use_(&mut w, ME, "t.slash");
    assert!(events.iter().any(|e| matches!(e,
        Event::AuraApplied { who, aura, stacks: 1, .. } if *who == FOE && *aura == ability("t.trauma"))));
    assert_eq!(w.aura_stat(FOE, Stat::HealingTaken), -200);
    // Healing on the wearer is 20% less while it lasts.
    assert_eq!(w.aura_scaled_heal(ME, FOE, 10_000), 8_000);
    let later = run(&mut w, 6_000);
    assert!(later.iter().any(|e| matches!(e,
        Event::AuraRemoved { who, aura } if *who == FOE && *aura == ability("t.trauma"))));
    assert_eq!(w.aura_stat(FOE, Stat::HealingTaken), 0);
}

#[test]
fn a_reapplied_aura_refreshes_and_stacks_up_to_its_limit() {
    let mut sunder = AuraDef::new(ability("t.sunder"), 10_000);
    sunder.max_stacks = 2;
    sunder.stats = vec![(Stat::DamageTaken, 100)];
    let mut w = world(vec![strike("t.hit", 0, vec![on_target(sunder)])]);
    for _ in 0..3 {
        use_(&mut w, ME, "t.hit");
        run(&mut w, 1_000);
    }
    let a: Vec<_> = w.auras_on(FOE).collect();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].stacks, 2);
    assert_eq!(w.aura_stat(FOE, Stat::DamageTaken), 200);
    // Damage taken +20%.
    assert_eq!(
        w.aura_scaled_damage(ME, FOE, 1_000, DamageType::Kinetic),
        1_200
    );
}

#[test]
fn a_root_holds_still_but_lets_it_act_and_a_slow_cuts_speed() {
    let mut root = AuraDef::new(ability("t.root"), 2_000);
    root.root = true;
    let mut slow = AuraDef::new(ability("t.slow"), 4_000);
    slow.slow = Some(50);
    let mut w = world(vec![
        strike("t.leap", 0, vec![on_target(root), on_target(slow)]),
        strike("t.poke", 100, vec![]),
    ]);
    use_(&mut w, ME, "t.leap");
    let at = w.unit(FOE).unwrap().position;
    w.step(&[(FOE, Intent::Move { x: 1.0, y: 0.0 })]);
    assert_eq!(w.unit(FOE).unwrap().position, at, "rooted");
    // Rooted, it can still act.
    assert!(w.check(FOE, ability("t.poke"), Some(ME)).is_ok());
    run(&mut w, 2_000);
    let speed = w.unit(FOE).unwrap().speed;
    assert_eq!(w.speed_of(FOE), speed / 2, "slowed after the root ends");
    w.step(&[(FOE, Intent::Move { x: 1.0, y: 0.0 })]);
    assert_eq!(w.unit(FOE).unwrap().position[0], at[0] + speed / 2);
}

#[test]
fn stuns_fill_resolve_and_a_full_bar_turns_the_next_one_away() {
    let mut stun = AuraDef::new(ability("t.stasis"), 4_000);
    stun.stun = true;
    stun.positive = false;
    let mut w = world(vec![strike("t.stasis_use", 0, vec![on_target(stun)])]);
    // The foe stuns the player (players carry resolve): a 4 s stun fills
    // 800 of 1000.
    let events = use_(&mut w, FOE, "t.stasis_use");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Stunned { who, .. } if *who == ME))
    );
    assert!(w.unit(ME).unwrap().staggered(w.now));
    assert_eq!(w.unit(ME).unwrap().resolve, 800);
    run(&mut w, 4_000);
    // It drains while not full; the second stun still holds, and fills it.
    let after_one = w.unit(ME).unwrap().resolve;
    assert!(after_one < 800 && after_one > 300, "{after_one}");
    let events = use_(&mut w, FOE, "t.stasis_use");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Stunned { who, .. } if *who == ME))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::ResolveFull { who, .. } if *who == ME))
    );
    run(&mut w, 4_000);
    // Immune now: the next stun does not land.
    let events = use_(&mut w, FOE, "t.stasis_use");
    assert!(!events.iter().any(|e| matches!(e, Event::Stunned { .. })));
    assert!(!w.unit(ME).unwrap().staggered(w.now));
    // Immunity runs out and the bar empties.
    run(&mut w, resolve_bar::IMMUNE_MS);
    assert_eq!(w.unit(ME).unwrap().resolve, 0);
    assert!(!w.resolve_immune(ME));
}

#[test]
fn an_absorb_takes_its_amount_then_comes_off() {
    let mut bubble = AuraDef::new(ability("t.bubble"), 30_000);
    bubble.absorb = Some(Absorb {
        amount: 1_500,
        cut: 1_000,
        force_tech: false,
    });
    let mut w = world(vec![
        strike("t.shield", 0, vec![on_self(bubble)]),
        strike("t.hit", 1_000, vec![]),
    ]);
    use_(&mut w, ME, "t.shield");
    let before = hp(&w, ME);
    use_(&mut w, FOE, "t.hit");
    assert_eq!(hp(&w, ME), before, "all absorbed");
    let events = use_(&mut w, FOE, "t.hit");
    assert_eq!(hp(&w, ME), before - 500, "500 left in the shield");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::AuraRemoved { who, .. } if *who == ME))
    );
}

#[test]
fn a_ward_cuts_force_damage_only() {
    let mut ward = AuraDef::new(ability("t.ward"), 12_000);
    ward.stats = vec![(Stat::Defence(Attack::Melee), 500)];
    ward.absorb = Some(Absorb {
        amount: 0,
        cut: 250,
        force_tech: true,
    });
    let mut zap = strike("t.zap", 1_000, vec![]);
    zap.attack = Attack::Force;
    let mut w = world(vec![strike("t.ward_use", 0, vec![on_self(ward)]), zap]);
    use_(&mut w, ME, "t.ward_use");
    assert_eq!(w.effective_stats(ME, Attack::Melee).defence, 500);
    let before = hp(&w, ME);
    use_(&mut w, FOE, "t.zap");
    assert_eq!(hp(&w, ME), before - 750);
}

#[test]
fn a_dot_ticks_on_its_rate_with_its_stacks() {
    let mut bleed = AuraDef::new(ability("t.bleed"), 6_000);
    bleed.positive = false;
    bleed.tick = Some(AuraTick {
        every: 2_000,
        amount: 300,
        heal: false,
        attack: Attack::Melee,
        damage_type: DamageType::Internal,
        can_crit: false,
    });
    let mut w = world(vec![strike("t.cut", 0, vec![on_target(bleed)])]);
    use_(&mut w, ME, "t.cut");
    let before = hp(&w, FOE);
    let events = run(&mut w, 6_100);
    let ticks = events
        .iter()
        .filter(|e| matches!(e, Event::Hit { ability, .. } if *ability == ability_id("t.bleed")))
        .count();
    assert_eq!(ticks, 3);
    assert_eq!(hp(&w, FOE), before - 900);
}

fn ability_id(n: &str) -> AbilityId {
    ability(n)
}

#[test]
fn a_health_buff_adds_and_takes_back_maximum_health() {
    let mut enure = AuraDef::new(ability("t.enure"), 10_000);
    enure.stats = vec![(Stat::MaxHealth, 300)];
    let mut w = world(vec![strike("t.enure_use", 0, vec![on_self(enure)])]);
    use_(&mut w, ME, "t.enure_use");
    assert_eq!(w.unit(ME).unwrap().max_hp, 130_000);
    assert_eq!(hp(&w, ME), 130_000);
    run(&mut w, 10_000);
    assert_eq!(w.unit(ME).unwrap().max_hp, 100_000);
    assert_eq!(hp(&w, ME), 100_000);
}

#[test]
fn damage_breaks_what_damage_breaks() {
    let mut lift = AuraDef::new(ability("t.lift"), 8_000);
    lift.stun = true;
    lift.breaks_on_damage = true;
    let mut w = world(vec![
        strike("t.lift_use", 0, vec![on_target(lift)]),
        strike("t.hit", 1_000, vec![]),
    ]);
    use_(&mut w, ME, "t.lift_use");
    assert!(w.unit(FOE).unwrap().staggered(w.now));
    let events = use_(&mut w, ME, "t.hit");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::AuraRemoved { who, .. } if *who == FOE))
    );
    assert!(!w.unit(FOE).unwrap().staggered(w.now));
}

#[test]
fn a_damage_buff_raises_the_hit_and_shows_in_the_log() {
    let mut fury = AuraDef::new(ability("t.fury"), 10_000);
    fury.stats = vec![(Stat::DamageDone, 100)];
    let mut w = world(vec![
        strike("t.fury_use", 0, vec![on_self(fury)]),
        strike("t.hit", 1_000, vec![]),
    ]);
    let events = use_(&mut w, ME, "t.fury_use");
    let line = events
        .iter()
        .filter(|e| matches!(e, Event::AuraApplied { .. }))
        .find_map(|e| {
            crate::combat_log::format_event(w.now, e, |u| format!("u{}", u.0), |_| "Fury".into())
        })
        .unwrap();
    assert!(line.contains("[ApplyEffect: Fury]"), "{line}");
    let before = hp(&w, FOE);
    use_(&mut w, ME, "t.hit");
    assert_eq!(before - hp(&w, FOE), 1_100);
}
