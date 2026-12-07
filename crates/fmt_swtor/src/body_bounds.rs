//! Body-type bounds XML parser (`<spec>` and `<bounds>` elements) used by
//! `_fxUseBodyTypeScale` to scale FX offsets and emitters relative to a
//! character's body-type bounding box.

use std::collections::BTreeMap;

/// Bounding-box dimensions in HeroEngine decameter units for one body-type spec.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyTypeBounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl BodyTypeBounds {
    /// Returns the bounding-box size `(max - min)` in HeroEngine units.
    pub fn extents(&self) -> [f32; 3] {
        [
            (self.max[0] - self.min[0]).abs(),
            (self.max[1] - self.min[1]).abs(),
            (self.max[2] - self.min[2]).abs(),
        ]
    }

    /// Computes a normalized scale factor relative to a reference humanoid
    /// baseline (`reference_extents`, defaulting to `(0.06, 0.18, 0.06)` HE units = `(0.6, 1.8, 0.6)` m).
    pub fn scale_relative_to(&self, reference_extents: [f32; 3]) -> [f32; 3] {
        let ext = self.extents();
        [
            if reference_extents[0] > 1e-5 {
                (ext[0] / reference_extents[0]).clamp(0.25, 4.0)
            } else {
                1.0
            },
            if reference_extents[1] > 1e-5 {
                (ext[1] / reference_extents[1]).clamp(0.25, 4.0)
            } else {
                1.0
            },
            if reference_extents[2] > 1e-5 {
                (ext[2] / reference_extents[2]).clamp(0.25, 4.0)
            } else {
                1.0
            },
        ]
    }
}

/// Parsed table of body-type specs to bounding boxes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BodyTypeBoundsTable {
    pub specs: BTreeMap<String, BodyTypeBounds>,
}

impl BodyTypeBoundsTable {
    /// Looks up a body-type spec by case-insensitive name (e.g. `"bmn"`, `"bfn"`, `"bma"`).
    pub fn get(&self, name: &str) -> Option<BodyTypeBounds> {
        let key = name.trim().to_ascii_lowercase();
        self.specs.get(&key).copied()
    }

    /// Computes a scale factor relative to `"bmn"` (or `(0.06, 0.18, 0.06)` HE units if absent).
    pub fn scale_for(&self, name: &str) -> [f32; 3] {
        let Some(bounds) = self.get(name) else {
            return [1.0, 1.0, 1.0];
        };
        let reference = self
            .get("bmn")
            .or_else(|| self.get("bmnnew"))
            .map(|b| b.extents())
            .unwrap_or([0.06, 0.18, 0.06]);
        bounds.scale_relative_to(reference)
    }
}

/// Parses a HeroEngine body-type bounds XML document containing `<spec>` and
/// `<bounds>` elements.
pub fn read(bytes: &[u8]) -> Result<BodyTypeBoundsTable, String> {
    let text = crate::mat::decode_text(bytes).map_err(|e| e.0)?;
    parse(&text)
}

/// Parses a body-type bounds XML document from text.
pub fn parse(text: &str) -> Result<BodyTypeBoundsTable, String> {
    let root = crate::mat::read_xml(text).map_err(|e| e.0)?;
    let mut table = BodyTypeBoundsTable::default();
    collect_specs(&root, &mut table);
    Ok(table)
}

fn collect_specs(el: &crate::mat::Element, table: &mut BodyTypeBoundsTable) {
    if el.name.eq_ignore_ascii_case("spec") {
        let name = el
            .attribute("name")
            .or_else(|| el.attribute("id"))
            .or_else(|| el.attribute("type"))
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !name.is_empty()
            && let Some(bounds) = parse_bounds_in(el)
        {
            table.specs.insert(name, bounds);
        }
    }
    for child in &el.children {
        collect_specs(child, table);
    }
}

fn parse_bounds_in(spec_el: &crate::mat::Element) -> Option<BodyTypeBounds> {
    let b_el = spec_el
        .children
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case("bounds"))?;
    let min = b_el
        .attribute("min")
        .and_then(crate::fxspec::parse_vec3)
        .or_else(|| {
            let x = b_el.attribute("minX")?.parse().ok()?;
            let y = b_el.attribute("minY")?.parse().ok()?;
            let z = b_el.attribute("minZ")?.parse().ok()?;
            Some([x, y, z])
        });
    let max = b_el
        .attribute("max")
        .and_then(crate::fxspec::parse_vec3)
        .or_else(|| {
            let x = b_el.attribute("maxX")?.parse().ok()?;
            let y = b_el.attribute("maxY")?.parse().ok()?;
            let z = b_el.attribute("maxZ")?.parse().ok()?;
            Some([x, y, z])
        });
    if let (Some(min), Some(max)) = (min, max) {
        return Some(BodyTypeBounds { min, max });
    }
    // Fallback: `<bounds>(minx,miny,minz) (maxx,maxy,maxz)</bounds>` or 6 floats.
    let nums: Vec<f32> = b_el
        .text
        .split(|c: char| c == ',' || c == '(' || c == ')' || c.is_whitespace())
        .filter_map(|t| t.parse::<f32>().ok())
        .collect();
    if nums.len() >= 6 {
        Some(BodyTypeBounds {
            min: [nums[0], nums[1], nums[2]],
            max: [nums[3], nums[4], nums[5]],
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_body_type_bounds_xml_and_computes_relative_scale() {
        let xml = r#"
            <bodyTypeBounds>
                <spec name="bmn"><bounds min="(-0.03,0.0,-0.03)" max="(0.03,0.18,0.03)" /></spec>
                <spec name="bma"><bounds minX="-0.045" minY="0.0" minZ="-0.045" maxX="0.045" maxY="0.216" maxZ="0.045" /></spec>
            </bodyTypeBounds>
        "#;
        let table = parse(xml).unwrap();
        assert_eq!(table.specs.len(), 2);
        let scale = table.scale_for("bma");
        assert!((scale[0] - 1.5).abs() < 1e-4);
        assert!((scale[1] - 1.2).abs() < 1e-4);
        assert!((scale[2] - 1.5).abs() < 1e-4);
    }
}
