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

use crate::aura::{Check, Deed, Immunity, MetaMod, MetaStat, On, PERMANENT, Reaction, Whom};

fn reaction(on: On, checks: Vec<Check>, to: Whom, deeds: Vec<Deed>) -> Reaction {
    Reaction {
        on,
        every: 0,
        checks,
        to,
        deeds,
    }
}

#[test]
fn a_passive_procs_a_buff_on_a_critical_hit() {
    let mut surge = AuraDef::new(ability("t.surge"), 6_000);
    surge.stats = vec![(Stat::DamageDone, 100)];
    let mut passive = AuraDef::new(ability("t.passive"), PERMANENT);
    passive.hidden = true;
    passive.reactions = vec![reaction(
        On::DamageDealt,
        vec![Check::Critical],
        Whom::Wearer,
        vec![Deed::Apply(Box::new(surge))],
    )];
    let mut w = world(vec![strike("t.hit", 1_000, vec![])]);
    w.apply_aura(ME, ME, &passive);
    // No critical: nothing.
    use_(&mut w, ME, "t.hit");
    assert!(!w.auras_on(ME).any(|a| a.def.id == ability("t.surge")));
    // Every hit a critical now.
    w.units[0].stats.crit = 1_000;
    run(&mut w, 1_000);
    use_(&mut w, ME, "t.hit");
    assert!(w.auras_on(ME).any(|a| a.def.id == ability("t.surge")));
    // The passive itself never runs out.
    run(&mut w, 60_000);
    assert!(w.auras_on(ME).any(|a| a.def.id == ability("t.passive")));
    assert!(!w.auras_on(ME).any(|a| a.def.id == ability("t.surge")));
}

#[test]
fn charges_build_on_use_and_the_tray_shows_them() {
    let mut focus = AuraDef::new(ability("t.focus"), 30_000);
    focus.charges = Some((1, 3));
    focus.reactions = vec![reaction(
        On::AbilityUsed,
        vec![Check::Ability(vec![ability("t.hit")])],
        Whom::Wearer,
        vec![Deed::Charges { tags: vec![], n: 1 }],
    )];
    let mut w = world(vec![
        strike("t.focus_use", 0, vec![on_self(focus)]),
        strike("t.hit", 100, vec![]),
        strike("t.other", 100, vec![]),
    ]);
    use_(&mut w, ME, "t.focus_use");
    let charges = |w: &World| w.auras_on(ME).next().map(|a| (a.charges, a.quantity()));
    assert_eq!(charges(&w), Some((1, 1)));
    use_(&mut w, ME, "t.other");
    assert_eq!(charges(&w), Some((1, 1)));
    for _ in 0..4 {
        run(&mut w, 100);
        use_(&mut w, ME, "t.hit");
    }
    // Up to its limit.
    assert_eq!(charges(&w), Some((3, 3)));
}

#[test]
fn spent_charges_take_the_aura_off_and_its_clean_up_runs() {
    let mut after = AuraDef::new(ability("t.after"), 5_000);
    after.stats = vec![(Stat::DamageDone, 50)];
    let mut proc_ = AuraDef::new(ability("t.proc"), 30_000);
    proc_.charges = Some((2, 2));
    proc_.reactions = vec![
        reaction(
            On::AbilityUsed,
            vec![],
            Whom::Wearer,
            vec![Deed::Charges {
                tags: vec![],
                n: -1,
            }],
        ),
        reaction(
            On::Removed,
            vec![],
            Whom::Wearer,
            vec![Deed::Apply(Box::new(after))],
        ),
    ];
    let mut w = world(vec![
        strike("t.proc_use", 0, vec![on_self(proc_)]),
        strike("t.hit", 100, vec![]),
    ]);
    use_(&mut w, ME, "t.proc_use");
    use_(&mut w, ME, "t.hit");
    assert!(w.auras_on(ME).any(|a| a.def.id == ability("t.proc")));
    run(&mut w, 100);
    use_(&mut w, ME, "t.hit");
    assert!(!w.auras_on(ME).any(|a| a.def.id == ability("t.proc")));
    assert!(w.auras_on(ME).any(|a| a.def.id == ability("t.after")));
}

#[test]
fn a_timer_reaction_runs_only_when_the_aura_runs_its_time() {
    let mut bomb = AuraDef::new(ability("t.bomb"), 3_000);
    bomb.positive = false;
    bomb.reactions = vec![reaction(
        On::Expired,
        vec![],
        Whom::Wearer,
        vec![Deed::Damage(AuraTick {
            every: 1_000,
            amount: 500,
            heal: false,
            attack: Attack::Tech,
            damage_type: DamageType::Elemental,
            can_crit: false,
        })],
    )];
    let mut w = world(vec![strike("t.plant", 0, vec![on_target(bomb)])]);
    use_(&mut w, ME, "t.plant");
    let before = hp(&w, FOE);
    run(&mut w, 2_000);
    assert_eq!(hp(&w, FOE), before);
    run(&mut w, 1_500);
    assert_eq!(before - hp(&w, FOE), 500);
    // Taken off early, it does nothing.
    use_(&mut w, ME, "t.plant");
    w.remove_aura(FOE, ability("t.bomb"));
    let before = hp(&w, FOE);
    run(&mut w, 4_000);
    assert_eq!(hp(&w, FOE), before);
}

#[test]
fn a_cancelled_buff_comes_off_but_not_a_debuff_or_a_passive() {
    let ward = AuraDef::new(ability("t.ward"), 10_000);
    let mut slow = AuraDef::new(ability("t.slow"), 10_000);
    slow.positive = false;
    slow.slow = Some(50);
    let passive = AuraDef::new(ability("t.passive"), PERMANENT);
    let mut w = world(vec![]);
    w.apply_aura(ME, ME, &ward);
    w.apply_aura(FOE, ME, &slow);
    w.apply_aura(ME, ME, &passive);
    for id in ["t.ward", "t.slow", "t.passive"] {
        w.cancel_aura(ME, ability(id));
    }
    let left: Vec<_> = w.auras_on(ME).map(|a| a.def.id).collect();
    assert_eq!(left, vec![ability("t.slow"), ability("t.passive")]);
}

#[test]
fn speed_buffs_and_immunity_to_control() {
    let mut sprint = AuraDef::new(ability("t.sprint"), 10_000);
    sprint.speed = Some(150);
    sprint.immune = Immunity {
        control: true,
        damage: false,
    };
    let mut stun = AuraDef::new(ability("t.stun"), 3_000);
    stun.positive = false;
    stun.stun = true;
    let mut w = world(vec![]);
    let base = w.speed_of(ME);
    w.apply_aura(ME, ME, &sprint);
    assert_eq!(w.speed_of(ME), base * 150 / 100);
    w.apply_aura(FOE, ME, &stun);
    assert!(!w.auras_on(ME).any(|a| a.def.stun));
    assert!(!w.unit(ME).unwrap().staggered(w.now));
}

#[test]
fn talents_change_an_abilitys_damage_and_cooldown_and_procs_reset_it() {
    let mut talent = AuraDef::new(ability("t.talent"), PERMANENT);
    talent.meta = vec![
        MetaMod {
            abilities: vec![ability("t.hit")],
            tags: vec![],
            stat: MetaStat::Damage,
            value: 200,
        },
        MetaMod {
            abilities: vec![ability("t.hit")],
            tags: vec![],
            stat: MetaStat::Cooldown,
            value: -4_000,
        },
    ];
    let mut hit = strike("t.hit", 1_000, vec![]);
    hit.cooldown = 10_000;
    let mut w = world(vec![hit, strike("t.reset", 0, vec![])]);
    w.apply_aura(ME, ME, &talent);
    let before = hp(&w, FOE);
    use_(&mut w, ME, "t.hit");
    assert_eq!(before - hp(&w, FOE), 1_200);
    let (ready, _) = w.cooldown_of(ME, ability("t.hit")).unwrap();
    assert_eq!(ready - w.now, 6_000);
    w.move_cooldown(ME, ability("t.hit"), None);
    assert!(w.cooldown_of(ME, ability("t.hit")).is_none());
}

#[test]
fn a_passive_builds_a_tagged_counter_and_its_glow_waits_for_the_count() {
    // Centering: each hit puts the counter on (or refreshes it) and adds a
    // charge by its tag; the glow lights at three.
    let mut counter = AuraDef::new(ability("t.centering"), 60_000);
    counter.tags = vec![77];
    counter.charges = Some((1, 3));
    counter.procs = vec![(ability("t.zen"), 3)];
    let mut passive = AuraDef::new(ability("t.passive"), PERMANENT);
    passive.reactions = vec![reaction(
        On::DamageDealt,
        vec![],
        Whom::Wearer,
        vec![
            Deed::Apply(Box::new(counter)),
            Deed::Charges {
                tags: vec![77],
                n: 1,
            },
        ],
    )];
    let mut w = world(vec![strike("t.hit", 100, vec![])]);
    w.apply_aura(ME, ME, &passive);
    use_(&mut w, ME, "t.hit");
    assert!(w.proc_glows(ME).is_empty());
    run(&mut w, 100);
    use_(&mut w, ME, "t.hit");
    assert_eq!(
        w.proc_glows(ME),
        vec![(ability("t.centering"), ability("t.zen"))]
    );
    // A dispel by tag takes it off, and the glow goes out.
    let mut cleanse = AuraDef::new(ability("t.cleanse"), 1_000);
    cleanse.reactions = vec![reaction(
        On::AbilityUsed,
        vec![],
        Whom::Wearer,
        vec![Deed::RemoveTagged(vec![77])],
    )];
    w.apply_aura(ME, ME, &cleanse);
    run(&mut w, 100);
    use_(&mut w, ME, "t.hit");
    // The hit itself puts a fresh counter back on at one charge.
    assert!(w.proc_glows(ME).is_empty());
}

#[test]
fn an_immunity_by_tag_keeps_tagged_debuffs_off_and_avoided_attacks_proc() {
    let mut ward = AuraDef::new(ability("t.ward"), 10_000);
    ward.immune_tags = vec![5];
    ward.reactions = vec![reaction(
        On::Avoided,
        vec![],
        Whom::Wearer,
        vec![Deed::Heal(100)],
    )];
    let mut poison = AuraDef::new(ability("t.poison"), 5_000);
    poison.positive = false;
    poison.tags = vec![5];
    let mut w = world(vec![strike("t.hit", 1_000, vec![])]);
    w.apply_aura(ME, ME, &ward);
    w.apply_aura(FOE, ME, &poison);
    assert!(!w.auras_on(ME).any(|a| a.def.id == ability("t.poison")));
    // Every attack on ME is avoided: the ward heals 10%.
    w.units[0].stats.defence = 1_000;
    w.units[0].hp = 50_000;
    w.units[1].stats.accuracy = 0;
    use_(&mut w, FOE, "t.hit");
    assert_eq!(hp(&w, ME), 60_000);
}
