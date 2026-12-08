//! SWTOR's random character names: the `randomnamegenerator_<species>_<gender>`
//! records each species row names (`chrBgRandomNamePerGender`).
//!
//! A generator is a set of name fragments (`namTypeFragmentList`: "Al",
//! "lee", "en", ...). A name starts on one of its beginning fragments
//! (`namTypeBeginningFragmentList`); each fragment lists the fragments that
//! may follow it, split four ways: likely or unlikely, and going on or
//! ending the name (`namFragment{Probable,Improbable}{NonTerminating,
//! Terminating}ConnectionList`). How many fragments a name has is bounded
//! by the generator's stats (`namStatsMinimum/Maximum/AverageFragmentsPerName`).

use fmt_swtor::gom::fields::{Field, Fields, Value};

const STATS: u64 = 0x4000_0005_fa3c_250f;
const FRAGMENTS: u64 = 0x4000_0005_fa3c_2510;
const BEGINNINGS: u64 = 0x4000_0005_fa3c_2511;
const MIN: u64 = 0x4000_0005_fa3c_2504;
const MAX: u64 = 0x4000_0005_fa3c_2505;
const AVERAGE: u64 = 0x4000_0005_fa3c_2506;
const LIKELY_ON: u64 = 0x4000_0005_fa3c_2508;
const LIKELY_END: u64 = 0x4000_0005_fa3c_2509;
const UNLIKELY_ON: u64 = 0x4000_0005_fa3c_250a;
const UNLIKELY_END: u64 = 0x4000_0005_fa3c_250b;
const TEXT: u64 = 0x4000_0005_fa3c_250c;

/// How often an unlikely connection is taken over a likely one.
const UNLIKELY_SHARE: u64 = 15;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fragment {
    pub text: String,
    pub likely_on: Vec<usize>,
    pub likely_end: Vec<usize>,
    pub unlikely_on: Vec<usize>,
    pub unlikely_end: Vec<usize>,
}

/// A name generator, read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Generator {
    pub fragments: Vec<Fragment>,
    pub beginnings: Vec<usize>,
    pub min: usize,
    pub max: usize,
    pub average: usize,
}

fn list(v: &Value) -> Vec<usize> {
    match v {
        Value::List(items) => items
            .iter()
            .filter_map(|i| match i {
                Value::Int(n) => usize::try_from(*n).ok(),
                _ => None,
            })
            .collect(),
        _ => vec![],
    }
}

fn int(fields: &[Field], id: u64) -> Option<usize> {
    fields
        .iter()
        .find(|f| f.id == id)
        .and_then(|f| match f.value {
            Value::Int(n) => usize::try_from(n).ok(),
            _ => None,
        })
}

impl Generator {
    pub fn read(fields: &Fields) -> Self {
        let mut g = Self {
            min: 2,
            max: 6,
            average: 3,
            ..Self::default()
        };
        for f in &fields.fields {
            match (f.id, &f.value) {
                (STATS, Value::Object(stats)) => {
                    g.min = int(stats, MIN).unwrap_or(g.min);
                    g.max = int(stats, MAX).unwrap_or(g.max);
                    g.average = int(stats, AVERAGE).unwrap_or(g.average);
                }
                (FRAGMENTS, Value::List(items)) => {
                    for item in items {
                        let Value::Object(fs) = item else { continue };
                        let mut frag = Fragment::default();
                        for f in fs {
                            match (f.id, &f.value) {
                                (TEXT, Value::Str(s)) => frag.text = s.clone(),
                                (LIKELY_ON, v) => frag.likely_on = list(v),
                                (LIKELY_END, v) => frag.likely_end = list(v),
                                (UNLIKELY_ON, v) => frag.unlikely_on = list(v),
                                (UNLIKELY_END, v) => frag.unlikely_end = list(v),
                                _ => {}
                            }
                        }
                        g.fragments.push(frag);
                    }
                }
                (BEGINNINGS, v) => g.beginnings = list(v),
                _ => {}
            }
        }
        g.min = g.min.max(1);
        g.max = g.max.max(g.min);
        g
    }

    /// A name from `seed`: a beginning, then fragments that may follow,
    /// ending with one that may end it, its length around the average.
    pub fn name(&self, seed: u64) -> Option<String> {
        let mut x = seed | 1;
        let mut next = |m: usize| -> usize {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % m.max(1) as u64) as usize
        };
        // Around the average: average - 1 ..= average + 1, inside the bounds.
        let target = (self.average + next(3))
            .saturating_sub(1)
            .clamp(self.min, self.max);
        let beginnings: Vec<usize> = self
            .beginnings
            .iter()
            .copied()
            .filter(|i| *i < self.fragments.len())
            .collect();
        let mut at = *beginnings.get(next(beginnings.len()))?;
        let mut name = self.fragments[at].text.clone();
        let mut count = 1;
        while count < self.max {
            let frag = &self.fragments[at];
            let end = count + 1 >= target;
            let (likely, unlikely) = if end {
                (&frag.likely_end, &frag.unlikely_end)
            } else {
                (&frag.likely_on, &frag.unlikely_on)
            };
            let pick_unlikely = (next(100) as u64) < UNLIKELY_SHARE || likely.is_empty();
            let pool = if pick_unlikely && !unlikely.is_empty() {
                unlikely
            } else {
                likely
            };
            let pool: Vec<usize> = pool
                .iter()
                .copied()
                .filter(|i| *i < self.fragments.len())
                .collect();
            if pool.is_empty() {
                // Nothing may follow on: stop if the name is long enough.
                if count >= self.min {
                    break;
                }
                return None;
            }
            at = pool[next(pool.len())];
            join(&mut name, &self.fragments[at].text);
            count += 1;
            if end {
                break;
            }
        }
        let mut chars = name.chars();
        let first = chars.next()?.to_uppercase().collect::<String>();
        Some(first + &chars.as_str().to_lowercase())
    }
}

/// Fragments chain by sharing a letter: "Ta" then "ar" is "Tar".
fn join(name: &mut String, next: &str) {
    let mut chars = next.chars();
    let shared = match (name.chars().last(), chars.clone().next()) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(&b),
        _ => false,
    };
    if shared {
        chars.next();
    }
    name.push_str(chars.as_str());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: u64, value: Value) -> Field {
        Field { id, kind: 0, value }
    }

    fn frag(text: &str, on: &[i64], end: &[i64]) -> Value {
        let l = |v: &[i64]| Value::List(v.iter().map(|i| Value::Int(*i)).collect());
        Value::Object(vec![
            f(TEXT, Value::Str(text.into())),
            f(LIKELY_ON, l(on)),
            f(LIKELY_END, l(end)),
            f(UNLIKELY_ON, l(&[])),
            f(UNLIKELY_END, l(&[])),
        ])
    }

    /// "Al" starts; it goes on to "ra" or ends on "ee"; "ra" ends on "en".
    fn generator() -> Generator {
        Generator::read(&Fields {
            header_ids: vec![],
            class: 0,
            fields: vec![
                f(
                    STATS,
                    Value::Object(vec![
                        f(MIN, Value::Int(2)),
                        f(MAX, Value::Int(3)),
                        f(AVERAGE, Value::Int(2)),
                    ]),
                ),
                f(
                    FRAGMENTS,
                    Value::List(vec![
                        frag("Al", &[1], &[2]),
                        frag("ra", &[], &[3]),
                        frag("ee", &[], &[]),
                        frag("en", &[], &[]),
                    ]),
                ),
                f(BEGINNINGS, Value::List(vec![Value::Int(0)])),
            ],
        })
    }

    #[test]
    fn fragments_sharing_a_letter_join_on_it() {
        let mut name = "Ta".to_string();
        for f in ["ar", "re", "ev", "vt", "ta"] {
            join(&mut name, f);
        }
        assert_eq!(name, "Tarevta");
    }

    #[test]
    fn reads_fragments_beginnings_and_bounds() {
        let g = generator();
        assert_eq!(g.fragments.len(), 4);
        assert_eq!(g.fragments[0].text, "Al");
        assert_eq!(g.beginnings, [0]);
        assert_eq!((g.min, g.max, g.average), (2, 3, 2));
    }

    #[test]
    fn names_follow_the_connections_and_end_on_an_ending() {
        let g = generator();
        for seed in 1..50 {
            let name = g.name(seed).unwrap();
            // "Al" + "ee" and "Al" + "ra" + "en" share no letters; see the
            // join test for the ones that do.
            assert!(["Alee", "Alraen"].contains(&name.as_str()), "{name}");
        }
    }
}
