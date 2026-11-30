//! A mod for SWTOR Mod Manager: one zip that holds `settings.txt` and one
//! `.node` per restyled NPC.
//!
//! The manager reads a zip's `settings.txt` for the lines that say what to
//! patch, and the first `#` line gives the mod its name in the list. A
//! `replacenode` line names an `npp.` record and the file holding the bytes
//! that replace its own. Those bytes are [`crate::record`]'s payload: the
//! record's field stream with the pad and header ids taken off, which is
//! what the manager's own mods carry.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::zipw::Zip;

/// One NPC's appearance, as the record will carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// The record's fully qualified name, `npp.…`.
    pub npc: String,
    pub payload: Vec<u8>,
}

/// A mod being written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mod {
    /// The name the manager lists the mod under.
    pub name: String,
    /// A sentence about the mod, written after its name in `settings.txt`.
    pub description: Option<String>,
    pub nodes: Vec<Node>,
}

impl Mod {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: None,
            nodes: vec![],
        }
    }

    /// Each node's file name, in the mod's order. A name is the mod's own
    /// short form and the record's tail, so a folder of node files can be
    /// read by a person; two records that come out the same get a number.
    pub fn files(&self) -> Vec<String> {
        let prefix = {
            let slug = slug(&self.name, 12);
            if slug.is_empty() {
                "look".to_string()
            } else {
                slug
            }
        };
        let mut used = HashSet::new();
        self.nodes
            .iter()
            .map(|node| {
                let tail = slug(node.npc.strip_prefix("npp.").unwrap_or(&node.npc), 70);
                let base = if tail.is_empty() {
                    format!("{prefix}.node")
                } else {
                    format!("{prefix}_{tail}.node")
                };
                let mut name = base.clone();
                let mut number = 2;
                while !used.insert(name.clone()) {
                    name = format!("{}.{number}.node", base.trim_end_matches(".node"));
                    number += 1;
                }
                name
            })
            .collect()
    }

    /// `settings.txt`: one `#` line naming the mod, then one line per node.
    /// The lines end the way the manager's own zips end them.
    pub fn settings(&self) -> String {
        let mut out = String::new();
        out.push('#');
        out.push_str(&self.name);
        if let Some(description) = &self.description {
            out.push(' ');
            out.push_str(description);
        }
        out.push_str("\r\n");
        for (node, file) in self.nodes.iter().zip(self.files()) {
            out.push_str(&format!("replacenode {} {file}\r\n", node.npc));
        }
        out
    }

    /// The zip's bytes: the manifest, then each node file.
    pub fn bytes(&self) -> Vec<u8> {
        let mut zip = Zip::new();
        zip.add("settings.txt", self.settings().into_bytes());
        for (node, file) in self.nodes.iter().zip(self.files()) {
            zip.add(file, node.payload.clone());
        }
        zip.bytes()
    }

    /// The zip's own file name, the way the manager's folder holds it.
    pub fn file_name(&self) -> String {
        zip_file_name(&self.name)
    }

    /// Writes the zip in `folder` and answers its path.
    pub fn write(&self, folder: &Path) -> Result<PathBuf, String> {
        let path = folder.join(self.file_name());
        std::fs::write(&path, self.bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }
}

/// The zip file name a mod of this name is written as, so a window can say
/// which file a save would make or replace before it is written.
pub fn zip_file_name(mod_name: &str) -> String {
    let slug = slug(mod_name, 60);
    if slug.is_empty() {
        "npc-look.zip".to_string()
    } else {
        format!("{slug}.zip")
    }
}

/// A name in the form a mod folder and a zip like: lower case letters and
/// digits, runs of anything else turned into one underscore, cut to `limit`.
fn slug(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
        if out.len() >= limit {
            break;
        }
    }
    out.trim_matches('_').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Mod {
        Mod {
            name: "Kira's New Coat".into(),
            description: Some("a test".into()),
            nodes: vec![
                Node {
                    npc: "npp.companion.jedi_knight.kira".into(),
                    payload: vec![1, 2, 3],
                },
                Node {
                    npc: "npp.location.ship.companion.t7".into(),
                    payload: vec![4],
                },
            ],
        }
    }

    #[test]
    fn the_manifest_names_every_node_and_the_mod() {
        let text = sample().settings();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "#Kira's New Coat a test");
        assert_eq!(
            lines[1],
            "replacenode npp.companion.jedi_knight.kira kira_s_new_c_companion_jedi_knight_kira.node"
        );
        assert_eq!(lines.len(), 3);
        assert!(text.ends_with("\r\n"));
    }

    #[test]
    fn file_names_are_unique_even_when_the_tails_match() {
        let mut two = sample();
        two.nodes[1].npc = two.nodes[0].npc.clone();
        let files = two.files();
        assert_ne!(files[0], files[1]);
        assert!(files[1].ends_with(".2.node"), "{files:?}");
    }

    #[test]
    fn the_zip_is_named_after_the_mod() {
        assert_eq!(zip_file_name("Kira's New Coat"), "kira_s_new_coat.zip");
        assert_eq!(zip_file_name("  "), "npc-look.zip");
    }

    #[test]
    fn the_zip_holds_the_manifest_and_the_nodes() {
        let mod_ = sample();
        let bytes = mod_.bytes();
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        for name in [&b"settings.txt"[..], &b"t7.node"[..]] {
            assert!(bytes.windows(name.len()).any(|window| window == name));
        }
    }
}
