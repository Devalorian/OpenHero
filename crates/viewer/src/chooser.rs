//! The area picker: the list the viewer opens on when no area is named, so a
//! map can be tried without knowing its folder id or writing a preset.
//!
//! Picking one starts a second viewer with `OPENHERO_AREA` set to that id and
//! exits, the way the options screen starts the bounty hunter's ship: the map
//! is then built from nothing rather than swapped into a running world.

use bevy::prelude::Resource;
use swtor_world::arealist::Area;

/// How many rows the panel shows at once.
pub const ROWS: usize = 16;

/// The list, the cursor and the top row's index: everything the panel draws,
/// kept out of Bevy so the movement and the filter are testable without a
/// window.
#[derive(Resource, Debug, Clone, Default)]
pub struct Picker {
    /// Every area the install holds, before the filter narrows them.
    all: Vec<Area>,
    /// What has been typed, which the shown areas' names must hold.
    filter: String,
    /// The areas the filter leaves, in the order the list was made in.
    pub rows: Vec<Area>,
    pub selected: usize,
    pub top: usize,
}

impl Picker {
    pub fn new(areas: &[Area]) -> Self {
        let mut picker = Self {
            all: areas.to_vec(),
            ..Self::default()
        };
        picker.refilter();
        picker
    }

    /// How many areas the filter leaves, which is how many rows the panel
    /// could show.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The area the cursor is on.
    pub fn chosen(&self) -> Option<&Area> {
        self.rows.get(self.selected)
    }

    /// Moves the cursor by `by` rows and scrolls so it stays in view.
    pub fn step(&mut self, by: isize) {
        let last = self.rows.len().saturating_sub(1) as isize;
        self.selected = (self.selected as isize + by).clamp(0, last) as usize;
        self.follow();
    }

    /// Moves the cursor by `pages` pages of [`ROWS`] rows.
    pub fn page(&mut self, pages: isize) {
        self.step(pages * ROWS as isize);
    }

    pub fn first(&mut self) {
        self.selected = 0;
        self.follow();
    }

    pub fn last(&mut self) {
        self.selected = self.rows.len().saturating_sub(1);
        self.follow();
    }

    /// Adds typed text to the filter and shows only the areas whose name
    /// holds it, ignoring case. Control characters are dropped, so Enter, Tab
    /// and the like never reach the filter.
    pub fn type_text(&mut self, text: &str) {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if text.is_empty() {
            return;
        }
        self.filter.push_str(&text);
        self.refilter();
    }

    /// Removes the filter's last character; false when it was empty already,
    /// so Esc can quit rather than erase nothing.
    pub fn erase(&mut self) -> bool {
        if self.filter.pop().is_none() {
            return false;
        }
        self.refilter();
        true
    }

    /// Empties the filter and shows every area again; false when the filter
    /// was empty already.
    pub fn clear(&mut self) -> bool {
        if self.filter.is_empty() {
            return false;
        }
        self.filter.clear();
        self.refilter();
        true
    }

    /// What has been typed so far.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Every area the install holds, whatever the filter shows.
    pub fn total(&self) -> usize {
        self.all.len()
    }

    /// The panel's heading: how many maps the install holds, and what the
    /// filter leaves of them. Only rows with a numeric id are the install's
    /// maps; a row such as the practice arena is not counted.
    pub fn title(&self) -> String {
        let is_map = |area: &&Area| area.id.parse::<u64>().is_ok();
        let total = self.all.iter().filter(is_map).count();
        let shown = self.rows.iter().filter(is_map).count();
        if self.filter.is_empty() {
            return format!("Choose an area: {total} maps in the install");
        }
        if shown == 0 {
            return format!(
                "Choose an area: no map of {total} matches \"{}\"",
                self.filter
            );
        }
        format!(
            "Choose an area: {shown} of {total} maps match \"{}\"",
            self.filter
        )
    }

    /// Keeps only the areas whose name holds every word of the filter, in
    /// any order and ignoring case, and puts the cursor back on the first
    /// one. "sith warrior" finds "Prison Sith Warrior".
    fn refilter(&mut self) {
        let needle = self.filter.to_lowercase();
        let words: Vec<&str> = needle.split_whitespace().collect();
        self.rows = self
            .all
            .iter()
            .filter(|area| {
                let name = area.name.to_lowercase();
                words.iter().all(|w| name.contains(w))
            })
            .cloned()
            .collect();
        self.selected = 0;
        self.top = 0;
    }

    /// Moves the top row the least it can to keep the cursor inside the
    /// panel, and never past the last page.
    fn follow(&mut self) {
        if self.selected < self.top {
            self.top = self.selected;
        } else if self.selected >= self.top + ROWS {
            self.top = self.selected + 1 - ROWS;
        }
        let most = self.rows.len().saturating_sub(ROWS);
        self.top = self.top.min(most);
    }

    /// The rows the panel shows, from the top row.
    pub fn window(&self) -> std::ops::Range<usize> {
        let end = (self.top + ROWS).min(self.rows.len());
        self.top..end
    }

    /// One line per visible row, the cursor's marked with `"> "`, so the HUD
    /// can colour it without being told which row that is.
    pub fn lines(&self) -> Vec<String> {
        self.window()
            .map(|i| {
                let mark = if i == self.selected { "> " } else { "  " };
                format!("{mark}{}", self.rows[i].label())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn areas(count: usize) -> Vec<Area> {
        (0..count)
            .map(|i| Area {
                id: format!("461168600000000{i:04}"),
                name: format!("area {i:02}"),
            })
            .collect()
    }

    fn picker(count: usize) -> Picker {
        Picker::new(&areas(count))
    }

    #[test]
    fn the_cursor_stops_at_both_ends() {
        let mut p = picker(5);
        p.step(-1);
        assert_eq!(p.selected, 0);
        p.step(20);
        assert_eq!(p.selected, 4);
        assert_eq!(p.chosen().map(|a| a.name.as_str()), Some("area 04"));
    }

    #[test]
    fn the_top_row_follows_the_cursor_one_row_at_a_time() {
        let mut p = picker(40);
        assert_eq!(p.top, 0);
        p.step(ROWS as isize);
        assert_eq!(p.selected, 16);
        assert_eq!(p.top, 1, "the cursor sits on the last visible row");
        p.step(-16);
        assert_eq!(p.top, 0);
        p.last();
        assert_eq!(p.top, 40 - ROWS);
        assert_eq!(p.window().end, 40);
    }

    #[test]
    fn a_page_moves_sixteen_rows() {
        let mut p = picker(40);
        p.page(1);
        assert_eq!(p.selected, 16);
        p.page(1);
        assert_eq!(p.selected, 32);
        p.page(1);
        assert_eq!(p.selected, 39, "clamped to the last area");
        p.page(-3);
        assert_eq!(p.selected, 0);
    }

    #[test]
    fn the_lines_mark_the_cursor_and_only_the_visible_rows() {
        let mut p = picker(20);
        p.step(3);
        let lines = p.lines();
        assert_eq!(lines.len(), ROWS);
        assert_eq!(lines[3], "> area 03 (4611686000000000003)");
        assert_eq!(lines[0], "  area 00 (4611686000000000000)");
        assert!(lines.iter().filter(|l| l.starts_with('>')).count() == 1);
    }

    #[test]
    fn typing_narrows_the_list_to_matching_names() {
        let mut p = picker(40);
        p.type_text("area 0");
        assert_eq!(p.len(), 10, "area 00 to area 09");
        assert_eq!(p.total(), 40);
        assert_eq!(p.chosen().map(|a| a.name.as_str()), Some("area 00"));
        p.type_text("4");
        assert_eq!(p.len(), 1);
        assert_eq!(p.chosen().map(|a| a.name.as_str()), Some("area 04"));
    }

    #[test]
    fn the_filter_ignores_case_and_need_not_start_the_name() {
        let mut p = Picker::new(&[Area {
            id: "4611686198204660000".into(),
            name: "Republic Fleet".into(),
        }]);
        p.type_text("public fl");
        assert_eq!(p.len(), 1);
        p.type_text("EET");
        assert_eq!(p.len(), 1);
        p.type_text("sith");
        assert!(p.is_empty());
        assert_eq!(p.chosen(), None);
    }

    #[test]
    fn backspace_takes_a_letter_and_clear_empties_the_filter() {
        let mut p = picker(12);
        assert!(!p.erase(), "erasing an empty filter changes nothing");
        assert!(!p.clear(), "clearing an empty filter changes nothing");
        p.type_text("area 1");
        assert_eq!(p.len(), 2, "area 01 and area 11");
        assert!(p.erase());
        assert_eq!(p.filter(), "area ");
        assert_eq!(p.len(), 12);
        p.clear();
        assert_eq!(p.filter(), "");
        assert_eq!(p.len(), 12);
    }

    #[test]
    fn a_cursor_past_the_first_row_returns_to_it_when_the_filter_changes() {
        let mut p = picker(40);
        p.step(10);
        assert_eq!(p.selected, 10);
        p.type_text("area");
        assert_eq!(p.selected, 0);
        assert_eq!(p.top, 0);
        p.last();
        p.erase();
        assert_eq!(p.selected, 0);
    }

    #[test]
    fn control_characters_never_reach_the_filter() {
        let mut p = picker(4);
        p.type_text("\r");
        p.type_text("\t");
        assert_eq!(p.filter(), "");
        assert_eq!(p.len(), 4);
        p.type_text("area\r");
        assert_eq!(p.filter(), "area");
    }

    #[test]
    fn the_title_does_not_count_the_practice_arena_as_a_map() {
        let mut rows = vec![Area {
            id: "practice-arena".into(),
            name: "Practice arena".into(),
        }];
        rows.extend(areas(3));
        let mut p = Picker::new(&rows);
        assert_eq!(p.len(), 4);
        assert_eq!(p.title(), "Choose an area: 3 maps in the install");
        p.type_text("a");
        assert_eq!(p.title(), "Choose an area: 3 of 3 maps match \"a\"");
    }

    #[test]
    fn the_title_counts_the_maps_the_filter_leaves() {
        let mut p = picker(40);
        assert_eq!(p.title(), "Choose an area: 40 maps in the install");
        p.type_text("area 1");
        assert_eq!(p.title(), "Choose an area: 10 of 40 maps match \"area 1\"");
        p.type_text("zzz");
        assert_eq!(
            p.title(),
            "Choose an area: no map of 40 matches \"area 1zzz\""
        );
    }

    #[test]
    fn a_list_that_fits_scrolls_nothing_and_an_empty_one_has_no_choice() {
        let p = picker(4);
        assert_eq!(p.window(), 0..4);
        assert_eq!(p.chosen().map(|a| a.name.as_str()), Some("area 00"));
        let empty = picker(0);
        assert!(empty.is_empty());
        assert_eq!(empty.chosen(), None);
        assert!(empty.lines().is_empty());
    }
}
