//! `look <file>`: a package's appearance records worn over a record's own
//! look (`docs/MODS.md` §4.5).
//!
//! A record's look and a look file are both [`fmt_swtor::appearance`]'s: an
//! `Appearance` and a `Record`. This module only decides which look files
//! apply, in what order, and what to say about the ones that do not.

use std::path::PathBuf;

use fmt_swtor::appearance::{self, Appearance};
use tor_vfs::overlay::{LookFile, Plan, Problem};

/// A record's appearance with every `look` its overlays name applied, in load
/// order: a later look wins a slot the way a later `set` wins a field, and a
/// look's own `remove` drops a slot from the base. A `set` line wins over a
/// look, so a reader applies this first and the plan's field edits after
/// (`docs/MODS.md` §4.5). A disabled plan changes nothing: the record is
/// absent for this mod set.
///
/// `packages` is each package's `looks/` under the folder it came from
/// ([`tor_vfs::Install::looks`]): a `look` names a file in its *own* package,
/// so two mods may each own a `face.txt`, and neither reads the other's. A
/// file that is missing, cannot be read, or does not parse is reported at its
/// `look` line and skipped; the rest still apply, the same rule a broken
/// overlay line follows.
pub fn apply(
    base: &Appearance,
    plan: &Plan,
    packages: &[(PathBuf, Vec<LookFile>)],
) -> (Appearance, Vec<Problem>) {
    let mut appearance = base.clone();
    let mut problems = vec![];
    if plan.disabled {
        return (appearance, problems);
    }
    for look in &plan.looks {
        let file = packages
            .iter()
            .find(|(dir, _)| dir == &look.package)
            .and_then(|(_, files)| files.iter().find(|file| file.name == look.file));
        let Some(file) = file else {
            problems.push(Problem {
                line: look.line,
                message: format!("look {}: not in the package's looks/", look.file),
            });
            continue;
        };
        let text = match &file.text {
            Ok(text) => text,
            Err(e) => {
                problems.push(Problem {
                    line: look.line,
                    message: format!("look {}: {e}", look.file),
                });
                continue;
            }
        };
        match appearance::parse(text) {
            Ok(record) => appearance = record.apply(&appearance),
            Err(e) => problems.push(Problem {
                line: look.line,
                message: format!("look {}: {e}", look.file),
            }),
        }
    }
    (appearance, problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::appearance::Slot;
    use std::path::Path;
    use tor_vfs::overlay::{self, Value};

    fn base() -> Appearance {
        Appearance {
            body_type: "bfn".into(),
            slots: vec![
                Slot {
                    slot: "head".into(),
                    model: 1,
                    material: Some(2),
                    attachments: vec![],
                    hues: vec![],
                },
                Slot {
                    slot: "facepaint".into(),
                    model: 3,
                    material: None,
                    attachments: vec![],
                    hues: vec![],
                },
                Slot {
                    slot: "hair".into(),
                    model: 4,
                    material: None,
                    attachments: vec![],
                    hues: vec![],
                },
            ],
        }
    }

    fn files(rows: &[(&str, &str)]) -> Vec<LookFile> {
        rows.iter()
            .map(|(name, text)| LookFile {
                name: (*name).into(),
                text: Ok((*text).into()),
            })
            .collect()
    }

    /// The plan a records file of `text` builds for `npp.one`, read from
    /// `dir`'s package.
    fn plan_in(dir: &str, texts: &[&str]) -> Plan {
        let layers: Vec<overlay::Layer> = texts
            .iter()
            .map(|text| {
                overlay::parse(Path::new(dir).join("records/x.txt").as_path(), text)
                    .layer
                    .unwrap()
            })
            .collect();
        let refs: Vec<&overlay::Layer> = layers.iter().collect();
        let (plan, problems) = Plan::build("npp.one", &refs, &NoFields);
        assert_eq!(problems, []);
        plan
    }

    fn plan(text: &str) -> Plan {
        plan_in("", &[text])
    }

    /// The record a plan is built against: no guards in these tests, no
    /// fields to read.
    struct NoFields;

    impl overlay::Record for NoFields {
        fn get(&self, _: &overlay::FieldPath) -> Option<Value> {
            None
        }
        fn set(&mut self, _: &overlay::FieldPath, _: &Value) -> Result<(), String> {
            Ok(())
        }
        fn add(&mut self, _: &overlay::FieldPath, _: &Value) -> Result<(), String> {
            Ok(())
        }
        fn remove(&mut self, _: &overlay::FieldPath, _: &Value) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn a_look_replaces_a_slot_and_drops_what_it_removes() {
        let plan = plan("record npp.one\nlook jaesadark.txt\n");
        let (worn, problems) = apply(
            &base(),
            &plan,
            &[(
                PathBuf::new(),
                files(&[(
                    "jaesadark.txt",
                    "body bfn\nslot head 9 7\nremove facepaint\n",
                )]),
            )],
        );
        assert_eq!(problems, []);
        assert_eq!(worn.slot("head").unwrap().model, 9);
        assert_eq!(worn.slot("head").unwrap().material, Some(7));
        assert!(worn.slot("facepaint").is_none(), "the look drops it");
        assert_eq!(
            worn.slot("hair").unwrap().model,
            4,
            "a slot it does not name is left alone"
        );
        assert_eq!(worn.body_type, "bfn");
    }

    #[test]
    fn a_look_comes_from_its_own_package() {
        let plan = plan_in("/mods/two", &["record npp.one\nlook face.txt\n"]);
        let (worn, problems) = apply(
            &base(),
            &plan,
            &[
                (
                    PathBuf::from("/mods/one"),
                    files(&[("face.txt", "slot head 20 -\n")]),
                ),
                (
                    PathBuf::from("/mods/two"),
                    files(&[("face.txt", "slot head 30 -\n")]),
                ),
            ],
        );
        assert_eq!(problems, []);
        assert_eq!(
            worn.slot("head").unwrap().model,
            30,
            "the look beside its own records/, not another mod's file of the same name"
        );
    }

    #[test]
    fn later_looks_win_and_a_missing_file_is_reported_at_its_line() {
        let plan = plan_in(
            "",
            &[
                "record npp.one\nlook one.txt\n",
                "record npp.one\nlook two.txt\n",
            ],
        );
        let (worn, problems) = apply(
            &base(),
            &plan,
            &[(PathBuf::new(), files(&[("one.txt", "slot head 5 -\n")]))],
        );
        assert_eq!(
            worn.slot("head").unwrap().model,
            5,
            "the look before the missing one still applies"
        );
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].line, 2);
        assert!(problems[0].message.contains("not in the package's looks/"));

        // Two looks that both name the head: the later one wins.
        let plan = plan_in(
            "",
            &[
                "record npp.one\nlook one.txt\n",
                "record npp.one\nlook two.txt\n",
            ],
        );
        let (worn, problems) = apply(
            &base(),
            &plan,
            &[(
                PathBuf::new(),
                files(&[
                    ("one.txt", "slot head 5 -\n"),
                    ("two.txt", "slot head 6 -\n"),
                ]),
            )],
        );
        assert_eq!(problems, []);
        assert_eq!(worn.slot("head").unwrap().model, 6);
    }

    #[test]
    fn a_broken_look_is_reported_and_the_rest_still_apply() {
        let plan = plan("record npp.one\nlook good.txt\nlook bad.txt\n");
        let (worn, problems) = apply(
            &base(),
            &plan,
            &[(
                PathBuf::new(),
                files(&[("good.txt", "slot head 8 -\n"), ("bad.txt", "body\n")]),
            )],
        );
        assert_eq!(worn.slot("head").unwrap().model, 8);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].line, 3, "the `look` line in its own file");
        assert!(
            problems[0].message.contains("look bad.txt"),
            "{}",
            problems[0].message
        );
    }

    #[test]
    fn an_unreadable_look_is_reported_and_the_rest_still_apply() {
        let plan = plan("record npp.one\nlook good.txt\nlook bad.txt\n");
        let mut rows = files(&[("good.txt", "slot head 8 -\n")]);
        rows.push(LookFile {
            name: "bad.txt".into(),
            text: Err("stream did not contain valid UTF-8".into()),
        });
        let (worn, problems) = apply(&base(), &plan, &[(PathBuf::new(), rows)]);
        assert_eq!(worn.slot("head").unwrap().model, 8);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].line, 3);
        assert!(
            problems[0].message.contains("look bad.txt: stream did not"),
            "{}",
            problems[0].message
        );
    }

    #[test]
    fn a_disabled_record_wears_no_look() {
        let mut plan = plan("record npp.one\nlook face.txt\n");
        plan.disabled = true;
        let (worn, problems) = apply(
            &base(),
            &plan,
            &[(PathBuf::new(), files(&[("face.txt", "slot head 9 -\n")]))],
        );
        assert_eq!(problems, []);
        assert_eq!(worn, base(), "an absent record wears nothing");
    }
}
