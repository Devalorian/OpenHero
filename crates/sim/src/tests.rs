use super::*;
use play::repeat::Repeater;
use play::rotation::{self, ability};

const ME: EntityId = EntityId(1);
const FOE: EntityId = EntityId(2);

fn world() -> World {
    let mut w = World::default();
    let mut me = Unit::new(ME, 100_000, [0, 0, 0], false);
    me.target = Some(FOE);
    me.resource = Pool::new(0, 1_200, 0, 0);
    w.units = vec![me, Unit::new(FOE, 50_000, [0, 300, 0], true)];
    let mut builder = AbilityDef::instant(ability("t.builder"), 1_000, 400);
    builder.builds = 100;
    let mut spender = AbilityDef::instant(ability("t.spender"), 4_000, 400);
    spender.cost = 300;
    let mut dot = AbilityDef::instant(ability("t.dot"), 500, 3_000);
    dot.debuff = Some((ability("t.dot_effect"), 18_000));
    let mut cast = AbilityDef::instant(ability("t.cast"), 6_000, 3_000);
    cast.activation = Some(Activation::Cast { ms: 2_000 });
    cast.interruptible = true;
    let mut cooldown = AbilityDef::instant(ability("t.big"), 9_000, 400);
    cooldown.cooldown = 30_000;
    w.abilities = vec![builder, spender, dot, cast, cooldown];
    w
}

fn run(w: &mut World, ms: Ms) {
    for _ in 0..ms / TICK {
        w.step(&[]);
    }
}

fn use_(w: &mut World, a: &str) -> Vec<Event> {
    w.step(&[(
        ME,
        Intent::Use {
            ability: ability(a),
            aim: Aim::None,
        },
    )]);
    w.events.clone()
}

#[test]
fn gcd_cooldown_and_cost() {
    let mut w = world();
    assert!(matches!(use_(&mut w, "t.big")[0], Event::Used { .. }));
    assert!(matches!(
        use_(&mut w, "t.builder")[0],
        Event::Refused {
            why: Refusal::Gcd,
            ..
        }
    ));
    run(&mut w, GCD);
    assert!(matches!(
        use_(&mut w, "t.big")[0],
        Event::Refused {
            why: Refusal::Cooling,
            ..
        }
    ));
    assert!(matches!(
        use_(&mut w, "t.spender")[0],
        Event::Refused {
            why: Refusal::Cost,
            ..
        }
    ));
    assert_eq!(w.unit(FOE).unwrap().hp, 50_000 - 9_000);
}

#[test]
fn moving_breaks_a_cast() {
    let mut w = world();
    use_(&mut w, "t.cast");
    run(&mut w, 1_000);
    w.step(&[(ME, Intent::Move { x: 1.0, y: 0.0 })]);
    assert!(
        w.events
            .iter()
            .any(|e| matches!(e, Event::CastBroken { .. }))
    );
    run(&mut w, 2_000);
    assert_eq!(w.unit(FOE).unwrap().hp, 50_000, "the cast never landed");
}

#[test]
fn a_cast_lands_when_it_fills() {
    let mut w = world();
    use_(&mut w, "t.cast");
    run(&mut w, 2_000);
    assert_eq!(w.unit(FOE).unwrap().hp, 50_000 - 6_000);
}

#[test]
fn alacrity_shortens_the_gcd() {
    let mut w = world();
    w.units[0].pace = 125;
    use_(&mut w, "t.builder");
    assert_eq!(w.units[0].gcd_until, w.now + 1_200);
}

/// The one-button rotation, driven by the sim's own view, plays a sensible
/// opener: debuff first, builder until it can spend, then spend.
#[test]
fn rotation_plays_through_the_sim() {
    let list = "use t.dot if ready, in_range, target_debuff_missing t.dot_effect\n\
                use t.spender if ready, in_range\n\
                use t.builder if ready, in_range\n";
    let p = rotation::parse(list).unwrap();
    let mut w = world();
    let mut used = vec![];
    for _ in 0..(12_000 / TICK) {
        let intents: Vec<_> = p
            .next(&w.view(ME))
            .map(|a| {
                (
                    ME,
                    Intent::Use {
                        ability: a,
                        aim: Aim::None,
                    },
                )
            })
            .into_iter()
            .collect();
        w.step(&intents);
        used.extend(w.events.iter().filter_map(|e| match e {
            Event::Used { ability, .. } => Some(*ability),
            _ => None,
        }));
        assert!(
            !w.events.iter().any(|e| matches!(e, Event::Refused { .. })),
            "the rotation never asks for what the sim refuses"
        );
    }
    let names = [
        "t.dot",
        "t.builder",
        "t.builder",
        "t.builder",
        "t.spender",
        "t.builder",
        "t.builder",
        "t.builder",
    ];
    assert_eq!(used, names.iter().map(|n| ability(n)).collect::<Vec<_>>());
}

/// Hold-to-attack: the basic attack goes again each GCD while held.
#[test]
fn hold_to_attack() {
    let mut w = world();
    let mut r = Repeater::default();
    r.press();
    let mut hits = 0;
    for _ in 0..(6_000 / TICK) {
        let ready = w.check(ME, ability("t.builder"), Some(FOE)).is_ok();
        let intents: Vec<_> = r
            .tick(ready)
            .then(|| {
                (
                    ME,
                    Intent::Use {
                        ability: ability("t.builder"),
                        aim: Aim::None,
                    },
                )
            })
            .into_iter()
            .collect();
        w.step(&intents);
        hits += w
            .events
            .iter()
            .filter(|e| matches!(e, Event::Hit { .. }))
            .count();
    }
    assert_eq!(hits, 4, "at 0, 1.5, 3 and 4.5 s");
}

#[test]
fn same_intents_same_world() {
    let script = |w: &mut World| {
        for i in 0..400u32 {
            let intent = match i % 7 {
                0 => Intent::Use {
                    ability: ability("t.builder"),
                    aim: Aim::None,
                },
                3 => Intent::Move { x: 0.3, y: -0.7 },
                5 => Intent::Use {
                    ability: ability("t.cast"),
                    aim: Aim::None,
                },
                _ => Intent::Use {
                    ability: ability("t.spender"),
                    aim: Aim::None,
                },
            };
            w.step(&[(ME, intent)]);
        }
        w.hash()
    };
    let (mut a, mut b) = (world(), world());
    assert_eq!(script(&mut a), script(&mut b));
    b.step(&[(ME, Intent::Move { x: 1.0, y: 0.0 })]);
    a.step(&[]);
    assert_ne!(a.hash(), b.hash());
}
