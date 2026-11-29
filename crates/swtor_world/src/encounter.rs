//! One encounter's arena, built from the install: who stands where, and the
//! sim's abilities built from each combatant's own records.
//!
//! `combat::definition` turns a record into a `sim::AbilityDef`; this module
//! assembles those definitions and the units that use them into the
//! `sim::World` one encounter runs in. The arena is data: a combatant's
//! placement, the caster its numbers are read for (table key, level and bonus
//! damage), its unit (hit points, stats, resource pool and brain) and the
//! records it fights with. The positions of a real encounter come from an
//! area's spawners later; here any record source builds the world, so tests
//! run it on their own records.
//!
//! Nothing about a cast is invented: the caller gives each choice its
//! [`Shape`] (GCD, activation, interruptibility), because no field names
//! those yet (`[verify]`).

use crate::abilities::Ability;
use crate::catalog::PrototypeSource;
use crate::combat::{self, Caster, Keys, Shape, Tables};
use fmt_swtor::gom::known;
use play::{AbilityId, EntityId};
use std::collections::HashMap;

/// One ability a combatant fights with: the install's `abl.…` name, and the
/// shape the caller chose for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub ability: String,
    pub shape: Shape,
}

impl Choice {
    /// A choice with the builder's default shape: instant, on the GCD, not
    /// interruptible.
    pub fn new(ability: impl Into<String>) -> Choice {
        Choice {
            ability: ability.into(),
            shape: Shape::default(),
        }
    }
}

/// One combatant in the arena: its unit, the caster its numbers are read for,
/// and the abilities it fights with.
#[derive(Debug, Clone, PartialEq)]
pub struct Combatant {
    pub unit: sim::Unit,
    pub caster: Caster,
    pub abilities: Vec<Choice>,
}

/// One encounter's arena: its combatants, exactly one of them the player
/// (the unit that is not hostile).
#[derive(Debug, Clone, PartialEq)]
pub struct Arena {
    pub combatants: Vec<Combatant>,
}

impl Arena {
    /// The player's combatant, when the arena names exactly one.
    pub fn player(&self) -> Option<&Combatant> {
        let mut players = self.combatants.iter().filter(|c| !c.unit.hostile);
        let first = players.next()?;
        players.next().is_none().then_some(first)
    }

    /// How far the arena reaches from the player, in centimetres: the
    /// furthest combatant's distance, so there is no edge invented here.
    pub fn radius(&self) -> i32 {
        let Some(player) = self.player() else {
            return 0;
        };
        self.combatants
            .iter()
            .map(|c| distance(player.unit.position, c.unit.position))
            .max()
            .unwrap_or(0)
    }
}

/// The built encounter: the world it runs in, the player and every enemy.
#[derive(Debug, Clone)]
pub struct Encounter {
    pub world: sim::World,
    pub player: EntityId,
    pub enemies: Vec<EntityId>,
}

/// Centimetres between two sim positions.
fn distance(a: [i32; 3], b: [i32; 3]) -> i32 {
    let d: i64 = (0..3)
        .map(|i| {
            let d = (a[i] - b[i]) as i64;
            d * d
        })
        .sum();
    sim::isqrt(d) as i32
}

/// Builds an arena's world from records: each combatant's abilities are read
/// and built by `combat::definition` (the record's cooldown, cost, range and
/// damage or heal, at its caster's table key and level), the units are placed
/// as the arena has them, and each ability sits in the world once.
///
/// Problems are returned rather than skipped: a record that cannot be read, a
/// table row a key lacks, two combatants who build one ability differently
/// (the sim keeps one definition per ability id), or an arena without exactly
/// one player.
pub fn build(
    source: &dyn PrototypeSource,
    arena: &Arena,
    keys: &Keys,
    kinds: &known::ActionKinds,
) -> Result<Encounter, Vec<String>> {
    let mut problems = Vec::new();
    if arena.player().is_none() {
        problems.push("an arena needs exactly one player (a unit that is not hostile)".to_string());
    }
    let (tables, _) = Tables::read(source);
    let mut defs: Vec<sim::AbilityDef> = Vec::new();
    let mut built: HashMap<AbilityId, (sim::AbilityDef, Caster)> = HashMap::new();
    for member in &arena.combatants {
        for choice in &member.abilities {
            let id = play::rotation::ability(&choice.ability);
            let def = source.fields_by_name(&choice.ability).and_then(|fields| {
                let a = Ability::from_record_with(&choice.ability, &fields, kinds);
                combat::definition(&a, &tables, keys, member.caster, choice.shape)
            });
            let def = match def {
                Ok(def) => def,
                Err(error) => {
                    problems.push(format!("{}: {error}", choice.ability));
                    continue;
                }
            };
            match built.get(&id) {
                Some((first, caster)) if *first != def => problems.push(format!(
                    "{} is built two different ways (level {} and {}, bonus damage {} and {}, or a different shape); the sim holds one definition per ability id",
                    choice.ability, caster.level, member.caster.level, caster.bonus_damage, member.caster.bonus_damage
                )),
                Some(_) => {}
                None => {
                    built.insert(id, (def.clone(), member.caster));
                    defs.push(def);
                }
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let mut world = sim::World::default();
    world.abilities = defs;
    let mut player = None;
    let mut enemies = Vec::new();
    for member in &arena.combatants {
        if member.unit.hostile {
            enemies.push(member.unit.id);
        } else if player.is_none() {
            player = Some(member.unit.id);
        }
        world.units.push(member.unit.clone());
    }
    Ok(Encounter {
        world,
        player: player.expect("checked above"),
        enemies,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gom::fields::{Field, Fields, Value};
    use std::collections::HashMap;
    use swtor_prep::combat::Pool;
    use swtor_prep::stats::NpcRank;

    // The fields an ability's record holds its numbers in
    // (`fmt_swtor::gom::known`, checked on real abilities).
    const COOLDOWN: u64 = 0x4000_0000_3d2e_41ff;
    const FORCE_COST: u64 = 0x4000_0000_3d2e_421c;
    const RANGE: u64 = 0x4000_0000_3d2e_4220;
    /// An action type that heals, named only by this test: the reader claims
    /// none until `tor ability --actions` finds the real one.
    const HEALS: i64 = 92;

    fn levels(base: i64) -> Value {
        Value::Map(
            (1..=5)
                .map(|level| (Value::Int(level), Value::Int(base * level)))
                .collect(),
        )
    }

    fn table_fields(rows: &[(i64, i64)]) -> Fields {
        Fields {
            header_ids: vec![],
            class: 0,
            fields: vec![Field {
                id: 1,
                kind: 8,
                value: Value::Map(
                    rows.iter()
                        .map(|(key, base)| (Value::Int(*key), levels(*base)))
                        .collect(),
                ),
            }],
        }
    }

    fn action(kind: i64) -> Value {
        let params = Value::Map(vec![
            (Value::Int(known::PARAM_COEFFICIENT), Value::Float(1.0)),
            (
                Value::Int(known::PARAM_STANDARD_HEALTH_MIN),
                Value::Float(0.1),
            ),
            (
                Value::Int(known::PARAM_STANDARD_HEALTH_MAX),
                Value::Float(0.2),
            ),
        ]);
        Value::List(vec![Value::Object(vec![
            Field {
                id: known::ACTION_TYPE,
                kind: 0,
                value: Value::Enum(kind),
            },
            Field {
                id: known::FLOAT_PARAMS,
                kind: 0,
                value: params,
            },
        ])])
    }

    fn record(kind: i64, numbers: &[(u64, Value)]) -> Fields {
        let mut fields = vec![Field {
            id: known::EFFECTS,
            kind: 0,
            value: action(kind),
        }];
        fields.extend(numbers.iter().map(|(id, value)| Field {
            id: *id,
            kind: 0,
            value: value.clone(),
        }));
        Fields {
            header_ids: vec![],
            class: 0,
            fields,
        }
    }

    struct Fixture(HashMap<String, Fields>);

    impl PrototypeSource for Fixture {
        fn fields_by_name(&self, name: &str) -> Result<Fields, String> {
            self.0
                .get(name)
                .cloned()
                .ok_or_else(|| format!("no fixture {name}"))
        }
        fn fields_and_name_by_id(&self, id: u64) -> Result<(String, Fields), String> {
            Err(format!("no fixture id {id:#x}"))
        }
    }

    fn fixture() -> Fixture {
        Fixture(HashMap::from([
            (
                known::STANDARD_DAMAGE.to_string(),
                table_fields(&[(3, 100), (7, 200)]),
            ),
            (
                known::STANDARD_HEALING.to_string(),
                table_fields(&[(3, 150), (7, 300)]),
            ),
            (
                "abl.fixture.hit/2/1".to_string(),
                record(
                    known::ACTION_DAMAGE,
                    &[
                        (COOLDOWN, Value::Float(15.0)),
                        (FORCE_COST, Value::Float(20.0)),
                        (RANGE, Value::Float(3.0)),
                    ],
                ),
            ),
            ("abl.fixture.mend/2/1".to_string(), record(HEALS, &[])),
        ]))
    }

    fn keyed() -> Keys {
        Keys {
            player: 3,
            ..Keys::default()
        }
    }

    fn player() -> Caster {
        Caster {
            attacker: combat::Attacker::Player,
            level: 50,
            bonus_damage: 0.0,
        }
    }

    fn foe() -> Caster {
        Caster {
            attacker: combat::Attacker::Rank(NpcRank::Standard),
            level: 50,
            bonus_damage: 0.0,
        }
    }

    fn arena(player_ability: &str, enemy_ability: &str) -> Arena {
        let spell = play::rotation::ability(enemy_ability);
        let mut enemy = sim::Unit::new(EntityId(10), 60_000, [300, 400, 0], true);
        enemy.brain = Some(sim::ai::Brain::new([300, 400, 0], vec![spell], 400));
        Arena {
            combatants: vec![
                Combatant {
                    unit: sim::Unit::new(EntityId(1), 300_000, [0, 0, 0], false),
                    caster: player(),
                    abilities: vec![Choice::new(player_ability)],
                },
                Combatant {
                    unit: enemy,
                    caster: foe(),
                    abilities: vec![Choice::new(enemy_ability)],
                },
            ],
        }
    }

    #[test]
    fn an_arena_places_its_combatants_and_builds_their_abilities() {
        let arena = arena("abl.fixture.hit/2/1", "abl.fixture.hit/2/1");
        let encounter = build(&fixture(), &arena, &keyed(), &known::ActionKinds::default())
            .expect("the arena builds");
        assert_eq!(encounter.player, EntityId(1));
        assert_eq!(encounter.enemies, vec![EntityId(10)]);
        assert_eq!(encounter.world.units.len(), 2);
        assert_eq!(
            encounter.world.unit(EntityId(10)).unwrap().position,
            [300, 400, 0]
        );
        assert!(
            encounter.world.unit(EntityId(10)).unwrap().brain.is_some(),
            "the enemy keeps its brain"
        );
        assert_eq!(
            encounter.world.abilities.len(),
            1,
            "one ability read once, though both sides use it"
        );
        let def = encounter
            .world
            .ability(play::rotation::ability("abl.fixture.hit/2/1"))
            .expect("the built ability");
        assert_eq!(def.cooldown, 15_000);
        assert_eq!(def.cost, 2_000, "20 Force in hundredths");
        assert_eq!(def.range, 3_000, "3 units of 10 m is 30 m");
        assert_eq!(def.damage, 3_000, "level 2's 0.1..0.2 of 200, middled");
    }

    #[test]
    fn two_casters_who_build_one_ability_differently_are_refused() {
        let mut arena = arena("abl.fixture.hit/2/1", "abl.fixture.hit/2/1");
        arena.combatants[1].caster.bonus_damage = 100.0;
        let error = build(&fixture(), &arena, &keyed(), &known::ActionKinds::default())
            .expect_err("one id, two definitions");
        assert!(
            error.iter().any(|p| p.contains("two different ways")),
            "{error:?}"
        );
    }

    #[test]
    fn a_record_that_cannot_be_read_is_named() {
        let arena = arena("abl.missing", "abl.fixture.hit/2/1");
        let error = build(&fixture(), &arena, &keyed(), &known::ActionKinds::default())
            .expect_err("no such record");
        assert!(error.iter().any(|p| p.contains("abl.missing")), "{error:?}");
    }

    #[test]
    fn an_arena_needs_exactly_one_player() {
        let mut arena = arena("abl.fixture.hit/2/1", "abl.fixture.hit/2/1");
        arena.combatants[1].unit.hostile = false;
        let error = build(&fixture(), &arena, &keyed(), &known::ActionKinds::default())
            .expect_err("two players");
        assert!(error.iter().any(|p| p.contains("one player")), "{error:?}");
    }

    #[test]
    fn the_radius_reaches_the_furthest_combatant() {
        let arena = arena("abl.fixture.hit/2/1", "abl.fixture.hit/2/1");
        assert_eq!(arena.radius(), 500, "300 by 400 cm from the player");
    }

    #[test]
    fn the_action_kinds_decide_whether_a_record_is_a_heal() {
        let arena = arena("abl.fixture.mend/2/1", "abl.fixture.hit/2/1");
        let kinds = known::ActionKinds {
            damage: &[known::ACTION_DAMAGE],
            heal: &[HEALS],
        };
        let encounter = build(&fixture(), &arena, &keyed(), &kinds).expect("the arena builds");
        let def = encounter
            .world
            .ability(play::rotation::ability("abl.fixture.mend/2/1"))
            .expect("the built heal");
        let heal = def.heal.expect("a heal, once its action type is named");
        assert_eq!(heal.coefficient, 1.0);
        assert_eq!(heal.standard_health, 300.0, "level 2 for key 3: 150 x 2");
        assert_eq!(heal.share, (0.1, 0.2));
        // With no healing type named, the same record builds as nothing.
        let encounter = build(&fixture(), &arena, &keyed(), &known::ActionKinds::default())
            .expect("it still builds");
        assert!(
            encounter
                .world
                .ability(play::rotation::ability("abl.fixture.mend/2/1"))
                .unwrap()
                .heal
                .is_none()
        );
    }

    #[test]
    fn a_combatants_pool_and_hit_points_are_kept() {
        let mut arena = arena("abl.fixture.hit/2/1", "abl.fixture.hit/2/1");
        arena.combatants[0].unit.resource = Pool::new(800, 1_000, 0, 0);
        let encounter = build(&fixture(), &arena, &keyed(), &known::ActionKinds::default())
            .expect("the arena builds");
        let player = encounter.world.unit(EntityId(1)).unwrap();
        assert_eq!(player.hp, 300_000);
        assert_eq!(player.resource.current, 800);
        assert_eq!(player.resource.max, 1_000);
    }
}
