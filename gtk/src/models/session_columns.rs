//! Local table presentation; never changes upload or messaging state.
use super::LocalSessionSortColumn;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const DEFAULT_WINDOW_WIDTH: i32 = 1280;
pub const DEFAULT_WINDOW_HEIGHT: i32 = 800;
pub const SESSION_COLUMNS_KEY: &str = "sessionColumns.v1";
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionColumn {
    Session,
    Machine,
    Project,
    Updated,
    Relay,
    Upload,
    Harness,
    Directory,
    #[serde(rename = "sessionID")]
    SessionID,
    Status,
    Model,
    Reasoning,
    Created,
}
impl SessionColumn {
    pub const ALL: [Self; 13] = [
        Self::Session,
        Self::Machine,
        Self::Status,
        Self::Updated,
        Self::Relay,
        Self::Upload,
        Self::Project,
        Self::Harness,
        Self::Directory,
        Self::SessionID,
        Self::Model,
        Self::Reasoning,
        Self::Created,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Self::Session => "Session",
            Self::Machine => "Machine",
            Self::Project => "Project",
            Self::Updated => "Updated",
            Self::Relay => "Messages",
            Self::Upload => "Upload",
            Self::Harness => "Agent tool",
            Self::Directory => "Directory",
            Self::SessionID => "Session ID",
            Self::Status => "Status",
            Self::Model => "Model",
            Self::Reasoning => "Reasoning",
            Self::Created => "Created",
        }
    }
    pub fn width(self) -> i32 {
        match self {
            Self::Session => 260,
            Self::Project => 160,
            Self::Machine => 112,
            Self::Harness => 140,
            Self::Updated => 72,
            Self::Relay => 64,
            Self::Upload => 104,
            Self::Directory | Self::SessionID => 220,
            Self::Status => 88,
            Self::Reasoning => 130,
            Self::Model | Self::Created => 200,
        }
    }
    pub fn minimum_width(self) -> i32 {
        match self {
            Self::Session => 120,
            Self::Relay => 64,
            _ => 80,
        }
    }
    pub fn default_visible(self) -> bool {
        Self::ALL[..6].contains(&self)
    }
    pub fn sort_column(self) -> Option<LocalSessionSortColumn> {
        Some(match self {
            Self::Session => LocalSessionSortColumn::Session,
            Self::Machine => return None,
            Self::Project => LocalSessionSortColumn::Project,
            Self::Updated => LocalSessionSortColumn::Updated,
            Self::Relay => LocalSessionSortColumn::Relay,
            Self::Upload => LocalSessionSortColumn::Upload,
            Self::Harness => LocalSessionSortColumn::Harness,
            Self::Model => LocalSessionSortColumn::Model,
            Self::Reasoning => LocalSessionSortColumn::Reasoning,
            Self::Status => LocalSessionSortColumn::Status,
            Self::Created => LocalSessionSortColumn::Created,
            Self::Directory => LocalSessionSortColumn::Directory,
            Self::SessionID => LocalSessionSortColumn::SessionID,
        })
    }
    pub fn id(self) -> String {
        serde_json::to_value(self)
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionColumnLayout {
    pub order: Vec<SessionColumn>,
    hidden: HashSet<SessionColumn>,
    widths: HashMap<SessionColumn, i32>,
    compact: bool,
}
impl Default for SessionColumnLayout {
    fn default() -> Self {
        Self {
            order: SessionColumn::ALL.to_vec(),
            widths: HashMap::new(),
            compact: false,
            hidden: SessionColumn::ALL
                .into_iter()
                .filter(|c| !c.default_visible())
                .collect(),
        }
    }
}
impl SessionColumnLayout {
    pub fn from_value(value: Option<&Value>) -> Self {
        let mut result = Self::default();
        let Some(entries) = value.and_then(Value::as_array) else {
            return result;
        };
        let mut seen = Vec::new();
        for entry in entries {
            let Some(column) = entry
                .get("id")
                .and_then(|v| serde_json::from_value::<SessionColumn>(v.clone()).ok())
            else {
                continue;
            };
            if seen.contains(&column) {
                continue;
            }
            seen.push(column);
            if let Some(width) = entry
                .get("width")
                .and_then(Value::as_f64)
                .filter(|w| w.is_finite())
            {
                result.set_width(column, width.round() as i32);
            }
            result.hidden.retain(|c| *c != column);
            if !entry
                .get("visible")
                .and_then(Value::as_bool)
                .unwrap_or(column.default_visible())
            {
                result.hidden.insert(column);
            }
        }
        for column in SessionColumn::ALL {
            if !seen.contains(&column) {
                seen.push(column);
            }
        }
        result.order = seen;
        if result.visible().is_empty() {
            result.hidden.retain(|c| *c != result.order[0]);
        }
        result
    }
    pub fn visible(&self) -> Vec<SessionColumn> {
        self.order
            .iter()
            .copied()
            .filter(|c| !self.hidden.contains(c))
            .collect()
    }
    pub fn expanding_column(&self) -> Option<SessionColumn> {
        let visible = self.visible();
        if visible.contains(&SessionColumn::Session) {
            Some(SessionColumn::Session)
        } else {
            visible.last().copied()
        }
    }
    pub fn width(&self, column: SessionColumn) -> i32 {
        self.widths.get(&column).copied().unwrap_or(column.width())
    }
    /// A view-only projection; never persist it over the person's Display choices.
    pub fn presented(&self, available_width: i32) -> Self {
        let visible = self.visible();
        let required =
            64 + visible.len() as i32 * 12 + visible.iter().map(|c| self.width(*c)).sum::<i32>();
        if available_width <= 0 || (available_width > 760 && available_width >= required) {
            return self.clone();
        }
        let mut result = self.clone();
        if available_width <= 760 {
            result.apply_compact_columns();
        }
        result.hide_columns_to_fit(available_width, true);
        if result.minimum_fitted_width() > available_width && !result.compact {
            result.apply_compact_columns();
        }
        result.hide_columns_to_fit(available_width, false);
        if let Some(expanding) = result.expanding_column() {
            let kept = result.visible();
            let fixed = 64
                + kept.len() as i32 * 12
                + kept
                    .iter()
                    .filter(|column| **column != expanding)
                    .map(|column| result.width(*column))
                    .sum::<i32>();
            result.widths.insert(
                expanding,
                (available_width - fixed).max(expanding.minimum_width()),
            );
        }
        result
    }

    fn core_column(column: SessionColumn) -> bool {
        matches!(
            column,
            SessionColumn::Session
                | SessionColumn::Status
                | SessionColumn::Updated
                | SessionColumn::Relay
                | SessionColumn::Upload
        )
    }

    fn minimum_fitted_width(&self) -> i32 {
        let visible = self.visible();
        64 + visible.len() as i32 * 12
            + visible
                .iter()
                .map(|column| {
                    if Some(*column) == self.expanding_column() {
                        column.minimum_width()
                    } else {
                        self.width(*column)
                    }
                })
                .sum::<i32>()
    }

    fn apply_compact_columns(&mut self) {
        let visible = self.visible();
        let mut kept: Vec<_> = visible
            .iter()
            .copied()
            .filter(|column| Self::core_column(*column))
            .collect();
        if kept.is_empty() {
            kept.extend(visible.first().copied());
        }
        self.hidden
            .extend(visible.into_iter().filter(|column| !kept.contains(column)));
        self.compact = true;
        for column in kept {
            self.widths.insert(
                column,
                if column == SessionColumn::Upload {
                    24
                } else {
                    column.width()
                },
            );
        }
    }

    fn hide_columns_to_fit(&mut self, width: i32, optional_only: bool) {
        let expanding = self.expanding_column();
        for column in self
            .visible()
            .into_iter()
            .rev()
            .filter(|column| Some(*column) != expanding)
        {
            if self.minimum_fitted_width() <= width {
                break;
            }
            if !optional_only || !Self::core_column(column) {
                self.hidden.insert(column);
            }
        }
    }
    pub fn hides_upload_label(&self) -> bool {
        self.compact
    }
    /// What a drawn table depends on: the visible columns in order with
    /// their widths, and whether the upload label is hidden. The expanding
    /// column's width is left out (as 0): it follows the window by the pixel,
    /// and its cells are resized in place rather than rebuilt.
    pub fn drawn_shape(&self) -> (Vec<(SessionColumn, i32)>, bool) {
        let expanding = self.expanding_column();
        let columns = self
            .visible()
            .into_iter()
            .map(|column| {
                let width = if Some(column) == expanding {
                    0
                } else {
                    self.width(column)
                };
                (column, width)
            })
            .collect();
        (columns, self.compact)
    }
    pub fn has_widths(&self) -> bool {
        !self.widths.is_empty()
    }
    pub fn set_width(&mut self, column: SessionColumn, width: i32) {
        self.widths
            .insert(column, width.clamp(column.minimum_width(), 1200));
    }
    pub fn set_visible(&mut self, column: SessionColumn, visible: bool) {
        if visible {
            self.hidden.retain(|c| *c != column);
        } else if self.visible().len() > 1 && !self.hidden.contains(&column) {
            self.hidden.insert(column);
        }
    }
    pub fn move_to(&mut self, column: SessionColumn, target: SessionColumn) {
        let (Some(from), Some(to)) = (
            self.order.iter().position(|c| *c == column),
            self.order.iter().position(|c| *c == target),
        ) else {
            return;
        };
        self.order.remove(from);
        self.order.insert(to, column);
    }
    pub fn value(&self) -> Value {
        json!(self
            .order
            .iter()
            .map(|c| {
                let mut entry = json!({"id": c, "visible": !self.hidden.contains(c)});
                if let Some(width) = self.widths.get(c) {
                    entry["width"] = json!(width);
                }
                entry
            })
            .collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_narrow_window_moving_by_a_pixel_keeps_the_drawn_shape() {
        // The expanding column follows the window; its cells are resized in
        // place, so the table must not be rebuilt (and lose its scroll
        // position) for it.
        let saved = SessionColumnLayout::default();
        let (narrow, wider) = (saved.presented(740), saved.presented(743));
        assert_ne!(narrow.value(), wider.value());
        assert_eq!(narrow.drawn_shape(), wider.drawn_shape());
        let session = narrow.drawn_shape().0;
        assert!(session.contains(&(SessionColumn::Session, 0)));
        // A column appearing or a fixed width changing is a new shape.
        assert_ne!(narrow.drawn_shape(), saved.presented(2000).drawn_shape());
        let mut resized = saved.clone();
        resized.set_width(SessionColumn::Updated, 200);
        assert_ne!(
            resized.presented(2000).drawn_shape(),
            saved.presented(2000).drawn_shape()
        );
    }
    #[test]
    fn compact_table_fits_minimum_window_without_overwriting_display_choices() {
        let mut saved = SessionColumnLayout::default();
        saved.set_width(SessionColumn::Session, 555);
        saved.set_width(SessionColumn::Upload, 350);
        saved.set_visible(SessionColumn::Project, true);
        let compact = saved.presented(980 - 272);
        let visible = compact.visible();
        let required =
            64 + visible.len() as i32 * 12 + visible.iter().map(|c| compact.width(*c)).sum::<i32>();
        assert!(required <= 708);
        assert!(!visible.contains(&SessionColumn::Machine));
        assert!(!visible.contains(&SessionColumn::Project));
        assert_eq!(compact.width(SessionColumn::Upload), 24);
        assert!(compact.hides_upload_label());
        assert_eq!(compact.width(SessionColumn::Session), 336);
        assert_eq!(saved.presented(2000), saved);
        let intermediate = SessionColumnLayout::default().presented(800);
        assert!(intermediate.visible().contains(&SessionColumn::Machine));
        assert!(
            64 + intermediate.visible().len() as i32 * 12
                + intermediate
                    .visible()
                    .iter()
                    .map(|c| intermediate.width(*c))
                    .sum::<i32>()
                <= 800
        );
        assert!(!intermediate.hides_upload_label());
        assert!(!saved.presented(2000).hides_upload_label());
    }
    #[test]
    fn optional_columns_keep_session_minimum_and_fit_the_available_width() {
        let mut saved = SessionColumnLayout::default();
        saved.set_visible(SessionColumn::Model, true);
        saved.set_visible(SessionColumn::Directory, true);
        for width in [708, 800, 828, 1008] {
            let shown = saved.presented(width);
            assert!(shown.width(SessionColumn::Session) >= 120);
            let needed = 64
                + shown.visible().len() as i32 * 12
                + shown
                    .visible()
                    .iter()
                    .map(|column| shown.width(*column))
                    .sum::<i32>();
            assert!(needed <= width, "{width}: {needed}");
        }
        assert!(!saved
            .presented(1008)
            .visible()
            .contains(&SessionColumn::Model));
        saved.set_width(SessionColumn::Upload, 1200);
        let fallback = saved.presented(1008);
        assert!(fallback.hides_upload_label());
        assert!(fallback.width(SessionColumn::Session) >= 120);
        let needed = 64
            + fallback.visible().len() as i32 * 12
            + fallback
                .visible()
                .iter()
                .map(|column| fallback.width(*column))
                .sum::<i32>();
        assert!(needed <= 1008);
    }
    #[test]
    fn session_takes_spare_width_and_defaults_fit_the_window() {
        let mut layout = SessionColumnLayout::default();
        assert_eq!(layout.expanding_column(), Some(SessionColumn::Session));
        assert!(layout.width(SessionColumn::Session) >= 260);
        assert!(
            100 + layout
                .visible()
                .iter()
                .map(|c| layout.width(*c))
                .sum::<i32>()
                + 5 * 16
                + 48
                <= DEFAULT_WINDOW_WIDTH
        );
        layout.move_to(SessionColumn::Upload, SessionColumn::Session);
        assert_eq!(layout.expanding_column(), Some(SessionColumn::Session));
        layout.set_visible(SessionColumn::Session, false);
        assert_eq!(layout.expanding_column(), layout.visible().last().copied());
    }
    #[test]
    fn widths_restore_clamp_and_survive_hide_and_move() {
        let mut layout = SessionColumnLayout::from_value(Some(&json!([
            {"id": "session", "visible": true, "width": 555},
            {"id": "project", "visible": true, "width": -1},
            {"id": "updated", "width": 9000},
            {"id": "status", "width": "bad"}
        ])));
        layout.set_visible(SessionColumn::Session, false);
        layout.move_to(SessionColumn::Session, SessionColumn::Upload);
        assert_eq!(layout.width(SessionColumn::Session), 555);
        assert_eq!(layout.width(SessionColumn::Project), 80);
        assert_eq!(layout.width(SessionColumn::Updated), 1200);
        assert_eq!(layout.width(SessionColumn::Status), 88);
        assert_eq!(
            SessionColumnLayout::from_value(Some(&layout.value())),
            layout
        );
        assert!(!SessionColumnLayout::default().has_widths());
    }
    #[test]
    fn hide_last_move_and_restore() {
        let mut layout = SessionColumnLayout::default();
        assert_eq!(layout.visible(), SessionColumn::ALL[..6]);
        layout.move_to(SessionColumn::Updated, SessionColumn::Session);
        layout.set_visible(SessionColumn::Project, false);
        layout.set_visible(SessionColumn::Directory, true);
        assert_eq!(
            layout.visible(),
            vec![
                SessionColumn::Updated,
                SessionColumn::Session,
                SessionColumn::Machine,
                SessionColumn::Status,
                SessionColumn::Relay,
                SessionColumn::Upload,
                SessionColumn::Directory
            ]
        );
        assert_eq!(
            SessionColumnLayout::from_value(Some(&layout.value())),
            layout
        );
        for column in layout.visible() {
            layout.set_visible(column, false);
        }
        assert_eq!(layout.visible(), vec![SessionColumn::Directory]);
    }
    #[test]
    fn corrupted_old_and_empty_preferences_recover() {
        assert_eq!(
            SessionColumnLayout::from_value(Some(&json!("broken"))),
            SessionColumnLayout::default()
        );
        let layout = SessionColumnLayout::from_value(Some(&json!([
            {"id": "updated", "visible": false}, {"id": "retired", "visible": true}, {"id": "updated", "visible": true}
        ])));
        assert_eq!(layout.order[0], SessionColumn::Updated);
        assert!(!layout.visible().contains(&SessionColumn::Updated));
        assert_eq!(layout.order.len(), SessionColumn::ALL.len());
        let hidden = json!(SessionColumn::ALL.map(|c| json!({"id":c, "visible":false})));
        assert_eq!(
            SessionColumnLayout::from_value(Some(&hidden)).visible(),
            vec![SessionColumn::Session]
        );
    }
    #[test]
    fn preferences_survive_a_restart_and_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        let mut preferences = crate::prefs::Preferences::load(path.clone());
        let mut layout = SessionColumnLayout::default();
        layout.set_width(SessionColumn::Session, 700);
        layout.set_width(SessionColumn::Upload, 350);
        layout.move_to(SessionColumn::Upload, SessionColumn::Session);
        layout.set_visible(SessionColumn::Project, false);
        preferences
            .set(SESSION_COLUMNS_KEY, layout.value())
            .unwrap();
        let mut restored = crate::prefs::Preferences::load(path.clone());
        assert_eq!(
            SessionColumnLayout::from_value(restored.get(SESSION_COLUMNS_KEY)),
            layout
        );
        restored
            .set(SESSION_COLUMNS_KEY, SessionColumnLayout::default().value())
            .unwrap();
        assert_eq!(
            SessionColumnLayout::from_value(
                crate::prefs::Preferences::load(path).get(SESSION_COLUMNS_KEY)
            ),
            SessionColumnLayout::default()
        );
    }
}

#[cfg(test)]
mod sorting_tests {
    use super::*;
    #[test]
    fn every_column_has_a_matching_sort() {
        for column in SessionColumn::ALL {
            assert_eq!(
                column.sort_column().map(|sort| sort.title()),
                if column == SessionColumn::Machine {
                    None
                } else if column == SessionColumn::Harness {
                    Some("Harness")
                } else {
                    Some(column.title())
                }
            );
        }
        assert!(!LocalSessionSortColumn::Created.starts_ascending());
    }
}
