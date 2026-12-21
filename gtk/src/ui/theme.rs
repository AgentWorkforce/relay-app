//! Light and dark, or whatever the desktop uses: the Mac's Appearance
//! setting.
//!
//! The window's regions and controls are styled from one palette per theme.
//! "Match system" follows the XDG desktop portal's `color-scheme` (GNOME,
//! KDE, Hyprland's portal and others publish it) and, without a portal, the
//! GTK theme's name. On Windows it follows the app mode in the registry
//! (`AppsUseLightTheme`), which Windows has no portal for.

use crate::prefs::{Appearance, UiZoom};
use gtk::{gdk, gio, glib, prelude::*};
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A theme's colors, by the names the stylesheet uses.
pub struct Palette(pub [(&'static str, &'static str); 38]);

// The desktop design's palette (relay-web `tools/design/desktop/spec`, Part A
// §1.1), tints mixed over their surface as on the Mac. Keep these paired with
// macOS `CloudTheme`.
pub const LIGHT: Palette = Palette([
    ("window", "#ffffff"),
    ("panel", "#ffffff"),
    ("panel_alt", "#f4f4f5"),
    ("card", "#f7f8f8"),
    ("border", "rgba(74, 144, 194, 0.16)"),
    ("text", "#20282e"),
    ("secondary", "#4a555c"),
    ("tertiary", "#8d9ca7"),
    ("accent", "#4a90c2"),
    ("accent_text", "#ffffff"),
    ("accent_soft", "#ebf3f8"),
    ("hover", "#f4f4f5"),
    ("pressed", "#ebf3f8"),
    ("green", "#1d9f73"),
    ("message_connecting", "#b27a00"),
    ("orange", "#b27a00"),
    ("red", "#c2414a"),
    ("input", "#ffffff"),
    ("warn_soft", "rgba(232, 162, 0, 0.12)"),
    ("error_soft", "rgba(217, 91, 99, 0.14)"),
    ("selection", "#ebf3f8"),
    ("switch_off", "#dbddde"),
    ("switch_thumb", "#ffffff"),
    ("hero", "#0a1a26"),
    ("sidebar", "#f6f9fc"),
    ("input_border", "rgba(74, 144, 194, 0.30)"),
    ("ring", "#4a90c2"),
    ("code_bg", "#0d1723"),
    ("code_fg", "#dbe5f0"),
    // Inbox tints (Part B §0): hairline, the tag fills and question purple.
    ("hairline", "#edeeee"),
    ("approval_fill", "#e2edf5"),
    ("question", "#7a4fd0"),
    ("question_fill", "#f0e8fe"),
    ("danger_fill", "#f9e5e6"),
    ("danger_fill_hover", "#f6d8da"),
    ("success_fill", "#dbf0e9"),
    ("bulk_bar", "#1a222b"),
    ("warning_fill", "#ece6d8"),
]);

pub const DARK: Palette = Palette([
    ("window", "#0f1b29"),
    ("panel", "#182a3e"),
    ("panel_alt", "#1a2633"),
    ("card", "#172330"),
    ("border", "rgba(116, 184, 226, 0.16)"),
    ("text", "#edf4fb"),
    ("secondary", "#a8b8c8"),
    ("tertiary", "#738394"),
    ("accent", "#74b8e2"),
    ("accent_text", "#0b1825"),
    ("accent_soft", "#192b3c"),
    ("hover", "#1a2633"),
    ("pressed", "#192b3c"),
    ("green", "#63d18b"),
    ("message_connecting", "#e8a200"),
    ("orange", "#e8a200"),
    ("red", "#e5767d"),
    ("input", "#0f1b29"),
    ("warn_soft", "rgba(232, 162, 0, 0.12)"),
    ("error_soft", "rgba(229, 118, 125, 0.14)"),
    ("selection", "#192b3c"),
    ("switch_off", "#323e4b"),
    ("switch_thumb", "#ffffff"),
    ("hero", "#0a1a26"),
    ("sidebar", "#0a1520"),
    ("input_border", "rgba(116, 184, 226, 0.28)"),
    ("ring", "#74b8e2"),
    ("code_bg", "#0d1723"),
    ("code_fg", "#dbe5f0"),
    ("hairline", "#212c3a"),
    ("approval_fill", "#1f3447"),
    ("question", "#b893f9"),
    ("question_fill", "#27294a"),
    ("danger_fill", "#2f2532"),
    ("danger_fill_hover", "#3f2a37"),
    ("success_fill", "#1c3839"),
    ("bulk_bar", "#263240"),
    ("warning_fill", "#2f3129"),
]);

/// The stylesheet, with `$name` for each palette color.
const TEMPLATE: &str = r#"
window, window.background, popover > contents { background-color: $window; color: $text; font-family: Inter, sans-serif; font-size: 13px; }
/* The Mac hides its title bar: GTK's own decoration is flat, in the window's color, with the window controls and no title. */
window > .titlebar, headerbar.default-decoration { background: $window; color: $text; border: none; box-shadow: none; min-height: 34px; padding: 0 4px; }
/* Signed in, the Mac's header runs to the top edge under the window controls: the decoration takes the header's color, so the two read as one 64-point band. */
window.workspace:not(.welcome) > .titlebar, window.workspace:not(.welcome) headerbar.default-decoration { background: $sidebar; }
headerbar.default-decoration .title, headerbar.default-decoration windowtitle { opacity: 0; }
windowcontrols button { background: transparent; border: none; box-shadow: none; border-radius: 6px; min-height: 24px; min-width: 24px; padding: 2px; margin: 0 1px; }
windowcontrols button:hover:not(:disabled) { background-color: $hover; }
windowcontrols button:active:not(:disabled) { background-color: $pressed; }
/* Over the signed-out split the decoration continues both halves: the brand panel's color, then the light sign-in panel's, whose controls are dark. */
window.welcome > .titlebar, window.welcome headerbar.default-decoration { background: linear-gradient(to right, #03070d 56.5%, #071016 56.5%); }
window.welcome windowcontrols button { color: #eef4fa; }
window.welcome windowcontrols button:hover:not(:disabled) { background-color: #172836; }
window.welcome windowcontrols button:active:not(:disabled) { background-color: #d9e6f2; }
tooltip { font-size: 13px; }
label { color: $text; }
label.secondary, .secondary, label.subtitle, label.muted { color: $secondary; }
label.tertiary { color: $tertiary; }
label.ok, .ok { color: $green; }
label.warn, .warn { color: $orange; }
label.error, .error { color: $red; }
label.accent { color: $accent; }
label.mono { font-family: monospace; }
separator { background-color: $border; min-width: 1px; min-height: 1px; }



.sidebar { background-color: $sidebar; }
.workspace-menu > button { min-height: 44px; padding: 0 10px; border-radius: 7px; background: transparent; border-color: transparent; }
.workspace-menu > button:hover { background-color: $hover; }
.workspace-badge { background-color: $accent_soft; color: $accent; border-radius: 8px; min-width: 32px; min-height: 32px; }
.section-title { font-size: 11px; font-weight: 500; color: $secondary; }
.sidebar button.sidebar-row { background: transparent; border: 0; border-radius: 8px; padding: 0 6px 0 7px; min-height: 30px; font-size: 13px; box-shadow: none; }
.sidebar button.sidebar-row:hover:not(:disabled) { background-color: $hover; }
.sidebar button.sidebar-row.selected { background-color: $accent_soft; }
.sidebar button.sidebar-row.selected label.row-title { font-weight: 500; color: $text; }
.sidebar button.sidebar-row image { color: $secondary; }
.sidebar button.sidebar-row.selected image { color: $accent; }
.count { font-size: 11px; color: $secondary; }
.badge { background-color: $accent; color: $accent_text; border-radius: 8px; padding: 0 6px; font-size: 10px; font-weight: 500; }

.topbar { min-height: 64px; }
button.header-account { padding: 0; min-height: 34px; box-shadow: none; border: 0; background: transparent; }
/* Full bleed, like the Mac's: the 24-point gutters are padding inside the band, not margins around it. */
.global-header { min-height: 40px; background: $window; padding: 0 24px 0 0; }
.header-side { background: $sidebar; padding-left: 24px; border-right: 1px solid $border; margin-right: 12px; }
.header-side.sidebar-hidden { background: transparent; border-right-color: transparent; }
.header-rule-side { background: $sidebar; border-right: 1px solid $border; }
.page-title { font-size: 15px; font-weight: 500; }
.page-scope { font-size: 15px; color: $secondary; }
.page-subtitle { font-size: 11px; color: $secondary; }


button.header-tab { min-height: 44px; padding: 0 8px; border-radius: 0; border: 0; border-bottom: 2px solid transparent; box-shadow: none; background: transparent; color: $secondary; }
button.header-tab:hover:not(:disabled) { color: $text; border-bottom-color: $border; }
button.header-tab.selected { color: $text; border-bottom-color: $accent; }
/* The Agents page's tree, like the Codex sidebar: a guide line per level, a tick to each row. */
.task-tree-row { border-radius: 7px; }
.task-tree-row:hover { background-color: $hover; }
.task-tree-heading { font-weight: 600; }
.task-tree-guide { border-left: 1px solid $border; margin-left: 9px; }
.task-tree-guide.task-tree-tick { background-image: linear-gradient($border, $border); background-size: 8px 1px; background-position: left center; background-repeat: no-repeat; }
.task-square { border-radius: 2px; min-width: 8px; min-height: 8px; }
.task-square-green { background-color: $green; }
.task-square-orange { background-color: $orange; }
button.task-tree-pr { min-height: 22px; padding: 0 6px; font-size: 11px; font-weight: 600; }
button.task-tree-pr.pr-passing label { color: $green; }
button.task-tree-pr.pr-failing label { color: $red; }
button.task-tree-pr.pr-merged label { color: #8957e5; }
button.task-tree-pr.pr-neutral label { color: $secondary; }
.dot { border-radius: 50%; min-width: 6px; min-height: 6px; }
.dot-green { background-color: $green; }
.dot-orange { background-color: $orange; }
.dot-accent { background-color: $accent; }
.dot-grey { background-color: $tertiary; }
.ring-green { border: 2px solid $green; border-radius: 50%; }
.ring-orange { border: 2px solid $orange; border-radius: 50%; }
.ring-accent { border: 2px solid $accent; border-radius: 50%; }
.ring-grey { border: 2px solid $tertiary; border-radius: 50%; }

button { background-image: none; background-color: $panel_alt; color: $text; border: 1px solid $border; border-radius: 7px; padding: 4px 12px; box-shadow: none; text-shadow: none; min-height: 24px; }
button:hover:not(:disabled) { background-color: $hover; }
button:active:not(:disabled), button:checked { background-color: $pressed; }
button:disabled { opacity: 0.5; }
/* A text button is 28 points overall, the Mac's control and primary height. */
button.text-button { padding-top: 2px; padding-bottom: 2px; min-height: 22px; }
button label { color: inherit; }
button.session-action { min-height: 18px; padding: 9px 12px; border-radius: 6px; }
button.session-action .agent-icon { min-width: 0; min-height: 0; }
button.destructive { color: $red; }
button.destructive label { color: $red; }
button.flat, button.icon { background: transparent; border-color: transparent; padding: 2px 6px; }
button.flat:hover:not(:disabled), button.icon:hover:not(:disabled) { background-color: $hover; }
button.link { background: transparent; border: 0; padding: 0; color: $accent; }
button.link label { color: $accent; }
button.link:hover:not(:disabled) label { text-decoration-line: underline; }

entry, textview.compose { background-color: $input; color: $text; border: 1px solid $input_border; border-radius: 7px; padding: 4px 8px; box-shadow: none; caret-color: $text; }
textview.compose text { background-color: $input; color: $text; }
entry:focus { border-color: $ring; }
entry:hover:not(:disabled) { border-color: $secondary; }
entry.search { font-size: 12px; }
entry selection, textview selection { background-color: $selection; color: $text; }
entry.search { border-radius: 7px; min-height: 26px; }

.row { border-radius: 8px; }
.row.hover { background-color: $hover; }
.row-title { font-size: 13px; }
.row-subtitle { font-size: 11px; color: $secondary; }
.agent-icon { background-color: $panel_alt; border-radius: 8px; min-width: 32px; min-height: 32px; font-size: 11px; font-weight: 500; color: $secondary; }
.section-header { font-size: 11px; font-weight: 500; color: $secondary; min-height: 26px; }
.section-detail { font-size: 11px; color: $secondary; }
.empty-note { font-size: 11px; color: $secondary; }
.detail-panel { background-color: $card; border-radius: 8px; }
.detail-label { font-size: 11px; color: $secondary; }
.detail-value { font-size: 11px; }
.overview { background-color: $accent_soft; border-radius: 7px; padding: 9px; }
.tool-heading { font-size: 11px; font-weight: 500; color: $secondary; }
.caption { font-size: 11px; color: $secondary; }
/* A co-branded build's "for <customer>" line, as macOS's CoBrandLineView: 13pt, the name medium. */
.cobrand-for { font-size: 13px; }
.cobrand-name { font-size: 13px; font-weight: 500; }

.banner { border-radius: 8px; padding: 8px; }
.banner label { font-size: 11px; }
.banner-warn { background-color: $warn_soft; }
.banner-neutral { background-color: $panel_alt; }

.card { background-color: $card; border: 1px solid $border; border-radius: 10px; padding: 16px; }
/* The Skip panel (ui/skip_panel.rs), as the Mac's SkipPanelView. */
.skip-mark { background-color: $hover; border-radius: 999px; }
.skip-mark image { color: $accent; }
button.skip-mark-button { padding: 0; min-width: 0; min-height: 0; border-radius: 999px; }
.skip-title { font-size: 14px; font-weight: 500; }
.skip-subtitle { font-size: 11px; }
.skip-about-title { font-size: 15px; font-weight: 500; }
.skip-ability { font-size: 13px; font-weight: 500; }
.skip-body { font-size: 13px; }
.skip-small { font-size: 12px; }
.skip-heading { font-size: 11px; font-weight: 500; letter-spacing: 0.6px; }
.skip-card { background-color: $card; border: 1px solid $border; border-radius: 10px; padding: 12px; }
.skip-bubble { background-color: $card; border: 1px solid $border; border-radius: 10px; padding: 9px 12px; }
.skip-bubble-mine { background-color: $hover; border-radius: 10px; padding: 9px 12px; }
button.skip-suggestion { background-color: $card; border: 1px solid $border; border-radius: 8px; padding: 6px 10px; box-shadow: none; }
button.skip-suggestion:hover { background-color: $hover; }
button.skip-link { padding: 2px 4px; color: $accent; }
button.skip-link label, button.skip-link image { color: $accent; }
.skip-dictation, .skip-conversation { border-radius: 999px; min-width: 32px; min-height: 32px; padding: 0; }
.skip-dictation { background: $panel_alt; color: $secondary; border: 1px solid $border; }
.skip-conversation { background: #cc3b40; color: white; border: none; }
.skip-conversation:hover { background: #b93338; }
.orchestrator-chip { background: $panel_alt; border: 1px solid $border; border-radius: 6px; padding: 0 4px 0 8px; min-height: 24px; }
.session-table-pager { min-height: 48px; border-top: 1px solid $border; padding: 0 18px; font-size: 13px; }
.session-table-pager dropdown > button { min-height: 26px; border: 0; background: $card; border-radius: 6px; padding: 0 8px; font-size: 13px; box-shadow: none; }
.session-table-pager button.flat { min-width: 28px; min-height: 28px; padding: 0; }
/* Prototype table geometry and typography, matching SessionTableAppearance.swift. */
.sessions-table { background: $window; }
.sessions-bulk-bar { min-height: 44px; padding: 0 6px 0 16px; border-radius: 12px; background-color: $bulk_bar; color: rgba(255,255,255,0.92); font-size: 13px; box-shadow: 0 8px 28px rgba(0,0,0,0.18); }
.sessions-bulk-bar label { color: rgba(255,255,255,0.92); }
.sessions-bulk-bar button { color: rgba(255,255,255,0.92); background: transparent; border: 0; box-shadow: none; min-height: 28px; padding: 0 6px; }
.sessions-bulk-bar button:hover { background-color: rgba(255,255,255,0.10); }
.sessions-bulk-bar button.link { text-decoration: underline; color: rgba(255,255,255,0.75); }
.sessions-bulk-bar .sessions-bulk-separator { min-width: 1px; min-height: 20px; margin: 12px 0; background-color: rgba(255,255,255,0.12); }
.sessions-bulk-bar button.sessions-bulk-close { min-width: 28px; padding: 0; font-size: 16px; }
.session-table-header { min-height: 32px; padding: 0 18px; border-bottom: 1px solid $border; }
.session-table-header button { padding: 0; border: 0; box-shadow: none; min-height: 0; background: transparent; font-size: 12px; font-weight: 400; color: $tertiary; }
.session-table-header button.sort-active { color: $text; }
.session-table-row { min-height: 56px; padding: 0 18px; color: $secondary; }
.session-table-row.stripe { background: $card; }
.session-table-row:hover, .session-table-row.selected { background: $hover; }
.session-table-remote { min-height: 56px; padding: 0; border: 0; }
.session-table-remote label.row-title { font-size: 14px; font-weight: 500; }
.session-table-row label { font-size: 13px; font-weight: 400; }
.session-table-row label.row-title { font-size: 14px; font-weight: 500; color: $text; }
.session-table-row label.caption { font-size: 13px; }
.session-table-row button { padding: 0; margin: 0; border: 0; border-radius: 0; box-shadow: none; background: transparent; min-height: 0; }
.session-table-row checkbutton, .session-table-header checkbutton { min-width: 28px; min-height: 20px; padding: 0; margin: 0; }
.session-table-row checkbutton check, .session-table-header checkbutton check { min-width: 9px; min-height: 9px; margin: 0; padding: 0; border: 1px solid $tertiary; border-radius: 2px; background: transparent; }
.session-table-row checkbutton check:checked, .session-table-header checkbutton check:checked { background: $accent; }
.session-table-row switch { min-width: 30px; min-height: 18px; border: 0; background: alpha($text, 0.16); margin: 0; padding: 0; }
.session-table-row switch:checked { background: $accent; }
.session-table-row switch:disabled { opacity: 0.4; }
.session-table-row switch slider { min-width: 14px; min-height: 14px; border: 0; margin: 2px; background: white; padding: 0; }
.session-table-avatar { background: white; border-radius: 100%; }
.agent-tile.session-table-badge { min-width: 11px; min-height: 11px; padding: 0; border-radius: 100%; border: 1.5px solid white; background: $window; }
.session-table-status.idle .dot { background: #7cab95; }
.session-table-status.active .dot { box-shadow: 0 0 0 3px rgba(99,209,139,0.25); }
.session-display-options { font-size: 13px; }
.session-filter-options button.session-filter-option { padding: 0 10px; border-radius: 8px; font-size: 13px; color: $secondary; background: transparent; border: 0; }
.session-filter-options button.session-filter-option:hover { color: $text; background-color: $hover; }
.session-filter-options .dot { min-width: 7px; min-height: 7px; }
/* The Inbox (desktop design Part B §1): rows, tags, the card and its decision bar, and the Undo bar. */
.owner-inbox-list { border-right: 1px solid $hairline; }
entry.owner-inbox-search, .owner-inbox-search { min-height: 28px; border-radius: 6px; background: $card; border: 0; box-shadow: none; }
.owner-inbox-search:focus-within { background: $window; box-shadow: 0 0 0 1px $input_border; }
button.owner-inbox-row { border-radius: 0; padding: 0; background: transparent; border: 0; border-bottom: 1px solid $hairline; box-shadow: none; }
button.owner-inbox-row:hover { background: $hover; }
button.owner-inbox-row.selected { background: $card; }
button.owner-inbox-row:focus-visible { outline: 2px solid $ring; outline-offset: -2px; }
.owner-inbox-row-title { font-size: 14px; font-weight: 500; color: $text; }
.owner-inbox-faint, .owner-inbox-faint label { color: $tertiary; }
.owner-inbox-urgent, .owner-inbox-urgent label, .owner-inbox-urgent image { color: $orange; }
.owner-inbox-tag { font-size: 12px; font-weight: 500; padding: 0 6px; border-radius: 6px; min-height: 16px; }
.owner-inbox-card .owner-inbox-tag { padding: 2px 8px; }
.owner-inbox-tag.approval { color: $accent; background: $approval_fill; }
.owner-inbox-tag.question { color: $question; background: $question_fill; }
.owner-inbox-tag.approved { color: $green; background: $success_fill; }
.owner-inbox-tag.denied { color: $red; background: $danger_fill; }
.dot-purple { background-color: $question; }
.dot-blue { background-color: $accent; }
.dot-faint { background-color: $tertiary; }
.dot-red { background-color: #d95b63; }
.owner-inbox-undo .dot, .session-filter-options .dot-purple, .session-filter-options .dot-blue, .session-filter-options .dot-faint { min-width: 8px; min-height: 8px; }
.owner-inbox-who { font-size: 13px; font-weight: 500; margin-bottom: 4px; }
.owner-inbox-title { font-size: 24px; font-weight: 500; letter-spacing: -0.3px; }
.owner-inbox-strong-caption { font-size: 12px; font-weight: 500; }
.owner-inbox-quote { font-size: 14px; border-left: 2px solid $hairline; padding-left: 14px; }
button.owner-inbox-link { min-height: 24px; padding: 0 0 0 14px; color: $secondary; font-size: 13px; background: transparent; box-shadow: none; }
button.owner-inbox-link label { color: $secondary; }
button.owner-inbox-link:hover label { color: $text; }
.owner-inbox-facts { background: $card; border-radius: 12px; font-size: 13px; }
.owner-inbox-facts separator { background: $hairline; min-height: 1px; }
.owner-inbox-raw { font-size: 12px; background: $card; border-radius: 8px; padding: 12px 16px; }
.owner-inbox-decision { background: $window; }
button.owner-inbox-decide { min-height: 36px; border-radius: 8px; font-size: 13px; font-weight: 500; }
button.owner-inbox-choice { min-height: 36px; border-radius: 8px; background: $card; border: 1px solid $hairline; box-shadow: none; padding: 6px 12px; }
button.owner-inbox-choice:hover { background: $hover; }
.session-request { padding: 16px 16px 12px 16px; border-radius: 12px; background-color: $warning_fill; }
.session-request-head, .session-request-head label { font-size: 12px; color: $secondary; }
.session-request-head .session-request-urgent { color: $orange; }
.session-request-head .session-request-more { color: $tertiary; }
.session-request-title { font-size: 14px; font-weight: 500; color: $text; }
.session-request button.owner-inbox-deny { min-height: 28px; border-radius: 6px; padding: 0 10px; }
.session-request button.primary { min-height: 32px; padding: 0 14px; }
.session-request-decided { padding: 10px 16px; }
.session-request-decided .session-request-outcome { font-size: 13px; font-weight: 500; color: $text; }
.dot-amber { background-color: $orange; }
.session-request-dot { min-width: 8px; min-height: 8px; }
button.owner-inbox-deny { background: $danger_fill; color: $red; border: 0; box-shadow: none; }
button.owner-inbox-deny label, button.owner-inbox-deny image { color: $red; }
button.owner-inbox-deny:hover:not(:disabled) { background: $danger_fill_hover; }
.owner-inbox-key { font-size: 12px; opacity: 0.55; margin-left: 2px; }
textview.owner-inbox-answer, .owner-inbox-answer text { background: $card; border-radius: 8px; padding: 8px 12px; font-size: 14px; }
.owner-inbox-answer:focus-within { box-shadow: 0 0 0 2px $ring; }
.owner-inbox-quiet-status { min-height: 36px; border: 1px solid $hairline; border-radius: 8px; }
.owner-inbox-undo { background: $text; border-radius: 8px; font-size: 13px; }
.owner-inbox-undo label { color: $window; }
.owner-inbox-strong { font-weight: 500; }
.owner-inbox-undo-title { opacity: 0.6; }
button.owner-inbox-undo-button { min-height: 28px; border-radius: 6px; padding: 0 10px; background: alpha($window, 0.14); border: 0; box-shadow: none; font-weight: 500; }
.owner-inbox-keybox { font-size: 11px; opacity: 0.5; border: 1px solid currentColor; border-radius: 4px; padding: 0 4px; }
.session-display-options flowboxchild { padding: 0; margin: 0; border: 0; }
.session-display-options button.session-column-chip { min-height: 22px; padding: 0 7px; border-radius: 6px; font-size: 12px; color: $secondary; background: transparent; border: 1px solid $border; }
.session-display-options button.session-column-chip:checked { background: $card; color: $text; }
.session-display-options dropdown > button { min-height: 26px; padding: 0 8px; border-radius: 6px; border: 0; }
.session-display-options switch { min-width: 30px; min-height: 18px; padding: 0; border: 0; }
.session-display-options switch slider { min-width: 14px; min-height: 14px; margin: 2px; border: 0; }
.session-table-search { padding: 24px 18px 16px 18px; }
.session-table-search entry { min-height: 32px; padding: 0 10px; border: 0; border-radius: 8px; background: $card; font-size: 13px; box-shadow: none; }
.session-table-search > menubutton > button, .session-table-search > button.toggle { min-height: 32px; padding: 0 12px; border: 0; border-radius: 8px; background: transparent; font-size: 14px; font-weight: 400; box-shadow: none; }
.session-table-search > menubutton > button:hover, .session-table-search > menubutton > button:checked, .session-table-search > button.toggle:hover, .session-table-search > button.toggle:checked { background: $hover; }
/* Home, Sessions' agent chats and Your machines (ui/home.rs, ui/agent_chats.rs, ui/machine_page.rs), as the Mac's HomePage, AgentChatsPanel and WorkspaceNavigation. */
.command-menu { background-color: $window; border-radius: 12px; }
.command-menu-search { min-height: 48px; padding: 0 12px 0 14px; }
.command-menu-search entry { background: transparent; border: 0; box-shadow: none; font-size: 14px; }
.command-menu-kbd { font-size: 12px; font-weight: 500; color: $secondary; padding: 0 5px; border-radius: 6px; box-shadow: inset 0 0 0 1px $border; }
.command-menu-list { padding: 0 6px 6px 6px; }
.command-menu-group { font-size: 12px; font-weight: 500; color: $secondary; padding: 10px 8px 4px 8px; }
.command-menu-item { min-height: 36px; padding: 0 8px; border-radius: 6px; font-size: 13px; }
.command-menu-item.command-menu-highlighted { background-color: $hover; }
.command-menu-foot { min-height: 40px; padding: 0 14px; }
.message-pick-to { min-height: 44px; padding: 0 20px; }
.message-pick-to entry { background: transparent; border: 0; box-shadow: none; min-height: 42px; font-size: 14px; }
.message-pick-chip { min-height: 26px; padding: 0 4px 0 8px; border-radius: 6px; background-color: $card; }
.message-pick-chip button { min-width: 18px; min-height: 18px; padding: 0; }
.message-pick-chip-name, .message-pick-name { font-weight: 500; font-size: 13px; }
.message-pick-list { padding: 8px; }
.message-pick-section { padding: 6px 12px; }
.message-pick-option { min-height: 48px; padding: 0 12px; border-radius: 8px; }
.message-pick-option.message-pick-highlighted { background-color: $hover; }
.message-pick-foot { padding: 10px 12px 12px 20px; }
.new-session-button { min-height: 28px; padding: 0 10px; color: $secondary; }
.new-session-button:hover { color: $text; }
.new-session-notice { color: $secondary; margin-right: 6px; }
.new-session-head { padding: 14px 12px 10px 20px; }
.new-session-title { font-size: 14px; font-weight: 500; color: $text; }
.new-session-prompt, .new-session-prompt text { background: transparent; font-size: 14px; }
.new-session-prompt { padding: 16px 20px; }
.new-session-placeholder { color: $tertiary; font-size: 14px; margin: 16px 20px; }
.new-session-error { margin: 0 20px 6px 20px; font-size: 12px; }
.new-session-foot { padding: 10px 12px 12px 12px; }
.new-session-select > button { min-height: 26px; padding: 0 6px 0 8px; border-radius: 6px; font-size: 12px; background: $card; box-shadow: inset 0 0 0 1px $border; }
.new-session-choice { font-size: 13px; }
.new-session-choice-label { padding: 6px 10px; font-size: 13px; }
.new-session-send { min-width: 32px; min-height: 32px; padding: 0; border-radius: 8px; background: #2f7bb0; color: white; }
.new-session-send:disabled { background: $card; color: $tertiary; }
.running-now-resize { min-width: 6px; margin-right: -6px; }
.running-now { border-left: 1px solid $border; background-color: $window; }
.running-now-head { min-height: 40px; padding: 0 8px 0 16px; border-bottom: 1px solid $hairline; }
.running-now-title { font-size: 13px; font-weight: 500; color: $text; }
.running-now-body { padding: 12px 10px 24px 10px; }
.running-now-label { font-size: 12px; color: $tertiary; padding: 0 6px 4px 6px; }
button.running-now-row { min-height: 44px; padding: 6px 6px 6px 7px; border-radius: 8px; background: transparent; box-shadow: none; }
button.running-now-row:hover { background-color: $hover; }
.running-now-name { font-size: 13px; color: $text; }
.running-now-now, .running-now-count { font-size: 12px; color: $tertiary; }
.running-now-count { font-feature-settings: "tnum"; }
button.running-now-waiting { min-height: 30px; padding: 0 8px; border-radius: 8px; border: 0; box-shadow: none; background-color: $warn_soft; }
button.running-now-waiting, button.running-now-waiting label, button.running-now-waiting image { color: $orange; font-weight: 500; }
.running-now-status { min-width: 12px; min-height: 12px; border-radius: 50%; font-size: 9px; font-weight: 700; }
.running-now-status.waiting { background-color: $orange; color: $window; }
.running-now-status.running { border: 1.5px solid $green; min-width: 9px; min-height: 9px; }
.running-now-empty { font-size: 13px; margin: 8px; }
.running-now-badge { min-width: 13px; min-height: 13px; border-radius: 7px; padding: 0 3px; font-size: 9px; font-weight: 600; background-color: $accent; color: #ffffff; box-shadow: 0 0 0 2px $window; }
.home-page { background-color: $window; }
.home-heading { font-size: 24px; font-weight: 500; }
/* Skip's Home in the design: the rotating word, Suggestions rows, the + menu card and context chips (ui/skip_panel), as the Mac's HomeAsk.swift. */
.home-heading-word { color: $ring; }
.home-heading-rotate { min-height: 32px; }
label.ask-list-title { font-size: 12px; font-weight: 500; color: $secondary; padding: 8px 12px 6px 12px; }
button.ask-suggest { min-height: 40px; padding: 0 12px; border: 0; border-radius: 8px; background: transparent; box-shadow: none; }
button.ask-suggest:hover:not(:disabled), button.ask-suggest:focus-visible { background-color: $panel_alt; }
label.ask-suggest-text { font-size: 14px; font-weight: 400; color: $text; }
.ask-muted { color: $secondary; }
button.ask-suggest image.ask-go { color: $secondary; opacity: 0; transition: opacity 120ms ease-in-out; }
button.ask-suggest:hover image.ask-go, button.ask-suggest:focus-visible image.ask-go { opacity: 1; }
.ask-tray { padding: 6px; background-color: $card; border: 1px solid $border; border-radius: 12px; box-shadow: 0 16px 40px rgba(0, 0, 0, 0.18); margin-bottom: 8px; }
label.ask-tray-title { font-size: 12px; font-weight: 500; color: $secondary; padding: 6px 10px 4px 10px; }
label.ask-tray-empty { font-size: 13px; color: $secondary; padding: 10px; }
button.ask-row { min-height: 36px; padding: 0 10px; border: 0; border-radius: 8px; background: transparent; box-shadow: none; }
button.ask-row:hover:not(:disabled), button.ask-row:focus-visible { background-color: $panel_alt; }
label.ask-row-name { font-size: 14px; font-weight: 400; color: $text; }
label.ask-row-hint { font-size: 13px; color: $secondary; }
.ask-check { color: $ring; }
button.ask-back { min-height: 0; padding: 6px 8px 4px 4px; border: 0; background: transparent; box-shadow: none; font-size: 12px; font-weight: 500; color: $secondary; }
button.ask-back:hover { color: $text; }
button.ask-back label, button.ask-back image { color: inherit; }
entry.ask-search { min-height: 30px; margin: 0 4px 4px 4px; border: 0; border-radius: 8px; background: $panel_alt; box-shadow: none; font-size: 13px; }
button.ask-plus { min-width: 32px; min-height: 32px; padding: 0; border-radius: 8px; color: $secondary; }
button.ask-plus.open { background-color: $panel_alt; color: $text; }
button.ask-plus image { transition: -gtk-icon-transform 240ms cubic-bezier(0.2, 0, 0, 1); }
button.ask-plus.open image { -gtk-icon-transform: rotate(45deg); }
label.ask-chip-label { font-size: 12px; font-weight: 500; }
button.ask-chip-remove { min-width: 16px; min-height: 16px; padding: 0; border-radius: 4px; color: $secondary; }
.home-composer { padding: 14px; background-color: $card; border: 1px solid $input_border; border-radius: 12px; }
.home-composer:focus-within { border-color: $accent; }
.home-composer entry.flat, .home-composer entry.flat:focus { background: transparent; border: 0; box-shadow: none; outline: none; font-size: 14px; }
.home-section-title { font-size: 15px; font-weight: 500; }
.home-card { background-color: $card; border: 1px solid $border; border-radius: 10px; }
button.topic-header, button.topic-chat { background: transparent; border: 0; border-radius: 7px; box-shadow: none; padding: 0; }
button.topic-header:hover:not(:disabled), button.topic-chat:hover:not(:disabled) { background-color: $hover; }
label.topic-title { font-size: 14px; font-weight: 500; }
label.topic-meta { font-size: 12px; color: $secondary; }
label.topic-requests { font-weight: 500; color: $orange; }
label.topic-tag { font-size: 11px; color: $secondary; border: 1px solid $border; border-radius: 999px; padding: 2px 6px; }
.header-title { font-size: 13px; font-weight: 500; color: $text; }
button.crumb-parent { background: transparent; border: 0; box-shadow: none; padding: 0; min-height: 0; font-size: 13px; font-weight: 400; color: $secondary; }
button.crumb-parent:hover { color: $text; }
image.crumb-separator { color: $tertiary; }
button.sidebar-disclosure { background: transparent; border: 0; box-shadow: none; padding: 6px 10px 4px 10px; min-height: 0; }
button.sidebar-disclosure image { color: $secondary; }
.machine-page button.sidebar-row { background: transparent; border: 0; border-radius: 7px; box-shadow: none; }
.machine-page button.sidebar-row:hover:not(:disabled) { background-color: $hover; }
.agent-chats button.sidebar-row { padding: 0 6px; }
.warn label, .warn image, image.warn { color: $orange; }
.settings-page-title { font-size: 18px; font-weight: 500; }
.settings-page-description { font-size: 13px; color: $secondary; }
.settings-section-title { font-size: 14px; font-weight: 500; }
.settings-more { padding: 0; min-height: 28px; background: none; box-shadow: none; }
.settings-more:hover .settings-section-title { opacity: 0.8; }
.settings-section-description { font-size: 12px; color: $secondary; }
.settings-group { background-color: $card; border: 0; border-radius: 12px; }
.settings-icon { color: $secondary; min-width: 24px; min-height: 28px; }
.settings-profile-name { font-size: 15px; font-weight: 500; }
.settings-provider-name { font-size: 18px; font-weight: 500; }
.settings-content button.text-button:not(.flat) { min-height: 28px; padding: 0 10px; font-size: 13px; font-weight: 400; border: 0; border-radius: 6px; background: $hover; color: $text; }
.settings-content button.text-button:not(.flat):hover:not(:disabled) { background: $hover; }
.settings-content button.text-button.primary { padding: 0 12px; background: $text; color: $window; font-weight: 500; }
.settings-content button.text-button.primary label { color: inherit; }
.settings-content button.text-button:disabled { opacity: 0.35; }
.request-compact { border-bottom: 1px solid $border; }
.request-compact:last-child { border-bottom: 0; }
.request-compact > title { padding: 8px 16px; min-height: 24px; }
.request-compact > title > expander { min-width: 0; min-height: 0; opacity: 0; margin: 0; }
.request-compact-row label { font-size: 12px; font-feature-settings: "tnum"; }
.request-failed-dot { background: $red; }
.request-compact > box { padding: 0 16px 12px; }
.diagnostic-disclosure { background: $card; border: 1px solid $border; border-radius: 8px; padding: 16px; }
.settings-content switch { min-width: 30px; min-height: 18px; padding: 0; border: 0; background: alpha($text, 0.16); }
.settings-content switch:checked { background: $accent; }
.settings-content switch:disabled { opacity: 0.4; }
.settings-content switch slider { min-width: 14px; min-height: 14px; margin: 2px; padding: 0; border: 0; background: white; }
.settings-row { min-height: 28px; }
.settings-segment { background: $hover; border-radius: 8px; padding: 2px; }
.settings-segment button { min-height: 24px; padding: 0 10px; margin: 0; border: 0; border-radius: 6px; font-size: 13px; font-weight: 400; color: $secondary; }
.settings-stepper button, .settings-stepper menubutton { min-width: 26px; min-height: 24px; padding: 0; }
.settings-stepper menubutton button { min-width: 44px; padding: 0; }
.settings-segment button:checked { background: $window; color: $text; box-shadow: 0 1px 2px alpha(#000000, 0.08); }
.settings-row-title { font-weight: 500; }
.settings-row-detail { font-size: 12px; color: $secondary; }
.policy-row { border-radius: 0; }
.policy-row.selected { background-color: $accent_soft; }
.appearance-option { background: transparent; border: 2px solid $border; border-radius: 10px; padding: 6px; }
.appearance-option.selected { border-color: $accent; }
.person-card { background-color: $card; border: 1px solid $border; border-radius: 10px; }
.presence-count { background-color: alpha($green, 0.15); border-radius: 9px; padding: 0 7px; font-size: 11px; }
.avatar { background-color: $accent_soft; color: $accent; border-radius: 50%; font-weight: 500; }
.headline { font-size: 16px; font-weight: 500; }
.pill { background-color: $panel_alt; border-radius: 12px; padding: 2px 10px; font-size: 12px; }
image.accent { color: $accent; }
list.conversations { background-color: transparent; }
list.conversations > row { border-radius: 8px; }
.title-action { min-width: 16px; min-height: 18px; padding: 2px; color: $secondary; }
.session-title-cell .title-action { min-height: 20px; padding: 0 3px; }
.session-header-title, entry.session-title-entry, entry.session-title-entry text { font-size: 13px; font-weight: 500; }
entry.session-title-entry, entry.session-title-entry:focus, entry.session-title-entry:focus-within { min-height: 0; padding: 0; margin: 0; border: 0; border-radius: 0; background: transparent; box-shadow: none; outline: none; }
entry.session-title-entry text { margin: 0; padding: 0; background: transparent; }
.session-activity label { font-size: 10px; }
.transcript-user { padding: 12px 20px; background-color: alpha($panel_alt, 0.6); border-radius: 16px; }
.transcript-author { font-size: 12px; font-weight: 500; color: $secondary; }
.transcript-tool-group > title { padding: 8px 0; font-size: 12px; color: $secondary; }
.transcript-text { font-size: 14px; line-height: 2; }
/* The session composer: one chat-bubble shell (Cloud's --radius-bubble-lg) around the growing input and Send, with one focus ring. */
/* Chat: the header's tabs, the agent list and the docked composer (Pear's chat, in the Cloud palette). */
.chat-sidebar { background-color: $sidebar; }
/* The list's divider: a hairline with a grab area wide enough to drag. */
paned.chat-split > separator { min-width: 7px; background-color: transparent; background-image: linear-gradient(to right, transparent 3px, $border 3px, $border 4px, transparent 4px); }
paned.chat-split > separator:hover { background-image: linear-gradient(to right, transparent 2px, $ring 2px, $ring 5px, transparent 5px); }
label.chat-status { font-size: 10px; font-weight: 500; border-radius: 9px; padding: 0 7px; color: $secondary; background-color: alpha($secondary, 0.14); }
label.chat-status.working, .presence-badge.working { color: $green; background-color: alpha($green, 0.16); }
label.chat-status.offline { color: $tertiary; background-color: transparent; }
label.chat-glance { font-size: 12px; color: $secondary; }
.chat-header { background-color: $panel; }
.chat-dock { background-color: $window; }
.chat-pending { opacity: 0.7; }
textview.chat-message-input { font-size: 15px; padding-top: 6px; padding-bottom: 6px; }
label.chat-message-placeholder { font-size: 15px; margin-top: 6px; }
.chat-composer.chat-composer-stacked { border-radius: 16px; padding: 8px 8px 6px 14px; }
.chat-attachment { background-color: $panel_alt; border: 1px solid $border; border-radius: 6px; padding: 2px 4px 2px 8px; }
picture.chat-inline-image { border-radius: 8px; border: 1px solid $border; }
.chat-details { background-color: $window; padding: 24px 20px; font-size: 13px; }
.session-details-resizer { background-image: linear-gradient(to right, transparent 3px, $border 3px, $border 4px, transparent 4px); }
.session-details-resizer:hover, .session-details-resizer:focus { background-image: linear-gradient(to right, transparent 2px, $ring 2px, $ring 5px, transparent 5px); }
.session-details-section { color: $tertiary; font-size: 12px; font-weight: 500; margin-bottom: 8px; }
.session-details-property { min-height: 32px; font-size: 13px; }
.session-details-label { color: $secondary; }
.session-details-primary button.session-action { min-height: 32px; padding: 0 14px; border-radius: 8px; font-size: 13px; font-weight: 500; background-color: $text; color: $window; border: none; }
.session-details-primary button.session-action:hover { opacity: 0.9; }
.session-details-menu { min-width: 32px; min-height: 32px; padding: 0; }
.session-details-primary button.session-details-menu, .session-details-primary menubutton.session-details-menu > button { min-width: 32px; min-height: 32px; padding: 0; border: none; border-radius: 6px; }
button.session-details-fold { min-width: 28px; min-height: 28px; padding: 0; border: none; border-radius: 8px; margin-top: 24px; margin-right: 16px; background: transparent; color: $secondary; }
button.session-details-fold:hover { background-color: $hover; color: $text; }
.session-details-compact button.session-details-fold { margin-top: 16px; margin-right: 12px; }
.session-details-compact .chat-details { padding: 16px 16px 24px; }
.session-details-name { border-radius: 6px; padding: 0 6px; min-height: 28px; }
.session-details-name:hover, .session-details-name:focus-within { background-color: $hover; }
.session-details-name entry { background: transparent; border: none; box-shadow: none; padding: 0; min-height: 28px; font-size: 13px; }
.session-details-name image { opacity: 0; color: $tertiary; }
.session-details-name:hover image, .session-details-name:focus-within image { opacity: 1; }
.session-details-ask { min-height: 36px; border-radius: 8px; padding: 0 5px 0 10px; background-color: $window; box-shadow: inset 0 0 0 1px $border; }
.session-details-ask.focused { box-shadow: inset 0 0 0 1px alpha($ring, 0.55), 0 0 0 4px alpha($ring, 0.16); }
.session-details-ask-entry { min-height: 0; padding: 0; border: none; box-shadow: none; background: transparent; font-size: 14px; }
.session-details-ask-entry:focus { border: none; box-shadow: none; outline: none; }
button.session-details-ask-send { min-width: 26px; min-height: 26px; padding: 0; border: none; border-radius: 6px; }
button.session-details-ask-key { min-height: 18px; padding: 0 5px; border: 1px solid $border; border-radius: 4px; font-size: 12px; color: $secondary; background: transparent; }
.session-ask-card { padding: 14px; border-radius: 10px; background-color: $card; box-shadow: inset 0 0 0 1px $border; }
.session-ask-card-title { font-size: 13px; color: $secondary; }
.session-ask-card-subtitle { font-size: 12px; }
.session-ask-card-body { font-size: 14px; }
.session-ask-card-body.error { color: $red; }
button.session-ask-card-more { padding: 0; min-height: 0; font-size: 13px; color: $secondary; background: transparent; }
button.session-ask-suggestion, button.session-ask-action { min-height: 30px; padding: 0 10px; border-radius: 8px; font-size: 13px; background-color: transparent; box-shadow: inset 0 0 0 1px $border; }
button.chat-jump { border-radius: 999px; min-width: 36px; min-height: 36px; padding: 0; background-color: $card; border: 1px solid $border; box-shadow: 0 2px 8px rgba(0,0,0,0.35); }
label.chat-unread { background-color: $accent; color: #fff; border-radius: 9px; padding: 0 6px; font-size: 11px; font-weight: 500; min-width: 8px; }
.relay-turn { border-left: 3px solid $accent; padding-left: 10px; }
.skip-task { background-color: $card; border: 1px solid $border; border-radius: 10px; padding: 12px; }
label.skip-task-title { font-weight: 500; }
label.skip-task-fact { font-size: 11px; font-weight: 500; color: $secondary; }
.skip-task-agent { border-top: 1px solid $border; padding-top: 6px; }
label.skip-task-agent-name { font-weight: 500; }
label.relay-marker { font-size: 11px; font-weight: 500; color: $accent; }
.chat-working { padding: 4px 2px; }
.chat-composer { background-color: $card; border: 1px solid $border; border-radius: 20px 20px 20px 3px; padding: 6px 6px 6px 14px; }
.chat-composer.typing { border-color: $ring; box-shadow: inset 0 0 0 1px $ring; }
textview.chat-input, textview.chat-input text { background: transparent; color: $text; border: 0; outline: none; box-shadow: none; padding: 0; caret-color: $text; }
textview.chat-input { padding-top: 5px; padding-bottom: 5px; }
textview.home-message-input { font-size: 14px; padding: 0; }
label.home-message-placeholder { font-size: 14px; }
.presence-badge { border-radius: 9px; padding: 0 7px; font-size: 10px; font-weight: 500; color: $secondary; background-color: alpha($secondary, 0.14); }
.presence-badge.online { color: $green; background-color: alpha($green, 0.14); }
.transcript-latest-row { border-top: 1px solid $border; }
.transcript-latest { background-color: $panel_alt; border: 1px solid $border; border-radius: 18px; padding: 6px 12px; }
.transcript-activity { padding: 12px; background-color: $panel; border: 1px solid $border; border-radius: 10px; }
.transcript-activity > title:hover:not(:disabled) { background-color: $hover; }
.transcript-code-block { padding: 10px; background-color: $code_bg; border: 1px solid $border; border-radius: 8px; }
.transcript-code-block label { color: $code_fg; }
.transcript-code-block .caption { color: #7c8a9b; }
.transcript-code { font-size: 12px; padding: 6px; }
.transcript-heading { font-size: 14px; font-weight: 500; margin-top: 6px; }
.transcript-heading-one { font-size: 20px; }
.transcript-heading-two { font-size: 18px; }
.transcript-quote { border-left: 3px solid $accent; padding-left: 10px; color: $secondary; }

list.conversations > row:hover:not(:disabled) { background-color: $hover; }
list.conversations > row:selected { background-color: $selection; color: $text; }
.table-header { border-bottom: 1px solid $border; padding: 0 10px 5px 10px; }
.table-divider { background-color: $border; min-width: 1px; margin-top: 2px; margin-bottom: 0; }
checkbutton:focus:not(:focus-visible), checkbutton:focus:not(:focus-visible) check { outline: none; }
.agent-tile { background-color: alpha($text, 0.045); border-radius: 8px; min-width: 32px; min-height: 32px; font-size: 11px; font-weight: 500; color: $secondary; }
.agent-icon.brand-muse, .agent-tile.brand-muse { background-color: #4091ff; color: #ffffff; }
.agent-icon.brand-grok, .agent-tile.brand-grok { background-color: #000000; color: #ffffff; border: 1px solid alpha($text, 0.14); }
.agent-icon.brand-claude, .agent-tile.brand-claude { background-color: #d97757; color: #ffffff; }
.agent-icon.brand-circle, .agent-tile.brand-circle { border-radius: 50%; }
.agent-icon.brand-square, .agent-tile.brand-square { border-radius: 6px; }
.session-title { font-size: 13px; font-weight: 500; }
.session-active { font-size: 12px; color: $secondary; }
.status-pill { border-radius: 999px; padding: 3px 8px; }
.status-pill .status-title { font-size: 11px; font-weight: 500; }
.status-pill.status-green { background-color: alpha($green, 0.12); }
.status-pill.status-green label { color: $green; }
.status-pill.status-accent { background-color: alpha($accent, 0.12); }
.status-pill.status-accent label { color: $accent; }
.status-pill.status-orange { background-color: alpha($orange, 0.12); }
.status-pill.status-orange label { color: $orange; }
.status-pill.status-secondary { background-color: alpha($secondary, 0.12); }
.status-pill.status-secondary.faint { background-color: alpha($secondary, 0.08); }
.status-pill.status-secondary label { color: $secondary; }
progressbar.mini trough, progressbar.mini progress { min-height: 3px; }
progressbar.mini.status-orange progress { background-color: $orange; }
progressbar.mini.status-secondary progress { background-color: $secondary; }
switch.mini { min-width: 28px; min-height: 16px; border-radius: 8px; }
switch.mini slider { min-width: 14px; min-height: 14px; margin: 1px; }

columnview, listview { background-color: $window; color: $text; }
columnview > listview > row:hover:not(:disabled) { background-color: $hover; }
columnview > listview > row:selected { background-color: $selection; color: $text; }
columnview > header > button { background-color: $window; color: $secondary; border: 0; border-bottom: 1px solid $border; border-radius: 0; font-size: 11px; font-weight: 500; padding: 6px 8px; }
scrolledwindow, scrolledwindow viewport { background-color: transparent; border: 0; }
scrolledwindow undershoot, scrolledwindow overshoot { background: none; }
popover.menu > contents { background-color: $window; color: $text; border: 1px solid $border; }
popover.menu modelbutton { padding: 6px 12px; }
popover.menu modelbutton:hover:not(:disabled) { background-color: $accent; color: $accent_text; }
popover.menu modelbutton:hover:not(:disabled) label { color: $accent_text; }
tooltip, tooltip.background { background-color: $panel_alt; color: $text; border: 1px solid $border; }
tooltip label { color: $text; }
progressbar trough { background-color: $panel_alt; border: 0; border-radius: 3px; min-height: 4px; }
progressbar progress { background-color: $accent; border: 0; border-radius: 3px; min-height: 4px; margin: 0; }
switch { background-color: $switch_off; border: 0; border-radius: 14px; box-shadow: none; }
switch:checked { background-color: #2f7bb0; }
switch:hover:not(:disabled), switch:focus-visible { outline: 2px solid $ring; outline-offset: 2px; }
switch:checked slider { background-color: $switch_thumb; }
switch slider { background-image: none; background-color: $switch_thumb; border: 0; border-radius: 50%; box-shadow: 0 1px 2px alpha(#000000, 0.25); min-width: 16px; min-height: 16px; }
dropdown > button { padding: 2px 8px; }
.cloud-select > button, button.cloud-control { background: $window; border: 1px solid $input_border; border-radius: 6px; font-size: 12px; min-height: 24px; padding: 1px 10px; box-shadow: none; }
.cloud-select > button:hover:not(:disabled), button.cloud-control:hover:not(:disabled), .cloud-option:hover:not(:disabled) { background: $hover; }
.session-search-bar { background-color: $card; border: 0; border-radius: 8px; padding: 0 10px; min-height: 32px; }
.bookmarked > button { color: $accent; }
.saved-view-delete { opacity: 0.6; }
.saved-view-row:hover .saved-view-delete, .saved-view-delete:focus { opacity: 1; }
.session-search-bar.search-open { border-color: $input_border; }
.session-search-bar .cloud-select > button { background: transparent; border: none; padding: 0; }
.session-filter-check { background-color: #2C6A9C; color: #ffffff; border-radius: 50%; padding: 3px; min-width: 12px; min-height: 12px; }
.session-filter-chip { background-color: $panel_alt; border: 1px solid $border; border-radius: 5px; padding: 4px 8px; min-height: 18px; font-size: 11px; box-shadow: none; }
.session-filter-chip:hover { background-color: $hover; }
button.session-filter-remove { background: transparent; border: none; box-shadow: none; padding: 0 2px; min-width: 18px; min-height: 20px; border-radius: 3px; }
button.session-filter-remove:hover { background-color: $hover; }
.session-popover > contents { background-color: $card; }
.animated-search > contents { transform-origin: 50% 0%; transform: scale(1); opacity: 1; transition: transform 200ms cubic-bezier(0.2, 0.8, 0.2, 1), opacity 200ms ease-out; }
.animated-search.search-collapsed > contents { transform: scale(0.98, 0.08); opacity: 0; }
.cloud-select.flat > button { background: transparent; border-color: transparent; }
.cloud-select.flat > button:hover:not(:disabled) { background-color: $hover; }
.cloud-option { background: transparent; border: none; border-radius: 4px; box-shadow: none; padding: 2px 10px; min-height: 24px; font-size: 12px; }
check, radio { background-image: none; background-color: $input; border: 1px solid $tertiary; color: $accent_text; box-shadow: none; }
check { border-radius: 4px; }
/* Checked marks take the brand blue with a white tick in both themes, like the Mac's session checkboxes. */
check:checked, radio:checked { background-image: none; background-color: $accent; border-color: $accent; color: #ffffff; }
check:disabled, radio:disabled { opacity: 0.5; }
scrollbar { background-color: transparent; border: 0; }
scrollbar slider { background-color: alpha($secondary, 0.5); border-radius: 8px; min-width: 6px; min-height: 6px; }
expander title arrow { color: $secondary; }

.signin-splash { background-color: #03070d; padding: 0; }
.signin-splash label { color: #ffffff; }
.signin-splash .harness { background-color: alpha(#ffffff, 0.1); border-radius: 9px; min-width: 40px; min-height: 40px; font-weight: 700; color: #ffffff; }
.signin-panel { background-color: #071016; }
.signin-panel button.primary label { font-size: 15px; }
.signin-panel label { color: #eef4fa; }
.signin-panel label.secondary { color: #7c8a9b; }
.signin-panel label.error { color: #d93025; }
.signin-title { font-size: 28px; font-weight: 600; letter-spacing: -0.5px; }
.signin-subtitle { font-size: 15px; }
.signin-panel button { background-color: #f1f2f4; color: #1d1f23; border-color: #d5d8de; min-height: 40px; }
.signin-panel button label { color: #1d1f23; }
/* The panel is light in both themes, so its hover and press never take the dark palette's. */
.signin-panel button:hover:not(:disabled) { background-color: #e7eff7; }
.signin-panel button:active:not(:disabled), .signin-panel button:checked { background-color: #d9e6f2; }
.signin-panel button.link, .signin-panel button.link:hover:not(:disabled), .signin-panel button.link:active:not(:disabled) { background: transparent; border: 0; box-shadow: none; min-height: 0; padding: 0; }
.signin-panel button.link label { color: #7c8a9b; }
/* The primary action: an ink fill with the surface's color as its label; it inverts with the theme (desktop spec, Part A §6.3). */
button.primary { background: $text; color: $window; border: none; border-radius: 8px; font-size: 12px; font-weight: 500; box-shadow: none; text-shadow: none; }
button.primary label { color: $window; }
button.primary:hover:not(:disabled) { background: mix($text, $window, 0.1); }
button.primary:active:not(:disabled) { background: mix($text, $window, 0.18); }
button.primary:disabled { opacity: 0.35; }
button.primary:focus-visible { outline: 2px solid $ring; outline-offset: 2px; }
/* The signed-out screens keep the brand action, independent of the theme, until they are restyled. */
.signin-panel button.primary { background: #2d6a9c; color: #ffffff; border: 1.5px solid #234969; border-radius: 10px 10px 10px 3px; font-weight: 500; }
.signin-panel button.primary label { color: #ffffff; }
.signin-panel button.primary:hover:not(:disabled) { background: #26557e; border-color: #234969; }
.signin-panel button.primary:active:not(:disabled) { background: shade(#26557e, 0.92); }
.signin-panel button.primary:focus-visible { outline-offset: 3px; }
/* Authentication buttons follow the website's white provider controls. */
.signin-panel button.provider-signin { background: #ffffff; color: #0d1a27; border: 1px solid alpha(#0d1a27, 0.14); border-radius: 12px 12px 12px 4px; padding: 0 12px; box-shadow: 0 1px 2px alpha(#0d1a27, 0.12); }
.signin-panel button.provider-signin label { color: #0d1a27; font-size: 15px; font-weight: 600; }
.signin-panel button.provider-signin:hover:not(:disabled) { background: #eef4f9; }
.signin-panel button.provider-signin:active:not(:disabled) { background: #e4edf5; }
.signin-panel button.workspace-choice { background: #13202b; border-color: alpha(#eef4fa, 0.18); border-radius: 8px; padding: 14px; }
.signin-panel button.workspace-choice label { color: #eef4fa; }
.signin-panel button.workspace-choice:hover:not(:disabled) { background: #1c3040; }
.signin-panel button.workspace-choice:active:not(:disabled) { background: #243d50; }
.signin-works-caption { font-family: monospace; font-size: 11px; letter-spacing: 0.4px; }
.signin-divider { min-height: 0; background: transparent; border-top: 1px dashed alpha(#7c8a9b, 0.35); }
.signin-legal button.link label { font-size: 11px; }
.loading-bar { background-color: $accent; border-radius: 2px; }
.avatar-picture { border-radius: 50%; }
.placeholder-title { font-size: 15px; font-weight: 500; }

/* Last, so no generic button rule above outranks them. */
/* The logo is a plain button on the Mac: it returns to Sessions and never shows a hover, pressed or focus box. */
button.header-brand, button.header-brand:hover, button.header-brand:hover:not(:disabled), button.header-brand:active, button.header-brand:active:not(:disabled), button.header-brand:checked, button.header-brand:focus, button.header-brand:focus-visible { background: transparent; background-color: transparent; border: none; box-shadow: none; outline: none; padding: 0; }
/* The search field is one rounded field: the magnifier and the placeholder are plain, never a box. */
.session-search-bar menubutton.search-icon > button, .session-search-bar menubutton.search-icon > button:hover:not(:disabled), .session-search-bar menubutton.search-icon > button:active:not(:disabled), .session-search-bar menubutton.search-icon > button:checked, .session-search-bar button.search-query, .session-search-bar button.search-query:hover:not(:disabled), .session-search-bar button.search-query:active:not(:disabled) { background: transparent; border: none; box-shadow: none; outline: none; }
.session-search-bar menubutton.search-icon > button { padding: 0; min-width: 20px; min-height: 26px; color: $secondary; }
.session-search-bar button.search-query { padding: 0 4px; min-height: 26px; font-size: 13px; }
.session-search-bar .search-shortcut { font-family: monospace; font-size: 11px; color: $secondary; border: 1px solid $border; border-radius: 4px; padding: 0 5px; }
/* The header's icon controls (saved views): 32-point squares, borderless until hovered. */
menubutton.header-icon > button { background: transparent; border: none; box-shadow: none; border-radius: 7px; padding: 0; min-width: 32px; min-height: 32px; }
menubutton.header-icon > button:hover:not(:disabled), menubutton.header-icon > button:checked { background-color: $hover; }
"#;

/// Light or dark, as drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

/// The stylesheet for `theme` at 100 percent.
pub fn css(theme: Theme) -> String {
    css_at(theme, UiZoom::ACTUAL_SIZE)
}

/// The stylesheet for `theme` with every size scaled to `zoom`.
pub fn css_at(theme: Theme, zoom: UiZoom) -> String {
    scale_pixels(&colored(theme), zoom)
}

/// The template with `theme`'s colors filled in, its sizes as written.
fn colored(theme: Theme) -> String {
    let palette = match theme {
        Theme::Light => &LIGHT,
        Theme::Dark => &DARK,
    };
    // Longer names first, so `$accent` never eats `$accent_soft`.
    let mut colors: Vec<_> = palette.0.iter().collect();
    colors.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    let mut text = TEMPLATE.to_string();
    for (name, value) in colors {
        text = text.replace(&format!("${name}"), value);
    }
    text
}

/// Every `<number>px` in `css` scaled to `zoom` by [`UiZoom::scale`]: font
/// sizes, padding, margins, corners, minimum sizes, spacing and shadows.
/// Hairlines under 2px (borders, separators, letter spacing) stay as they
/// are, so lines stay crisp; at 100 percent the text comes back unchanged.
pub fn scale_pixels(css: &str, zoom: UiZoom) -> String {
    let mut scaled = String::with_capacity(css.len() + css.len() / 16);
    let mut rest = css;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let (before, from_digit) = rest.split_at(start);
        scaled.push_str(before);
        let number_end = from_digit
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(from_digit.len());
        let (number, after) = from_digit.split_at(number_end);
        let starts_a_value =
            !before.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '#');
        let is_pixels = after.strip_prefix("px").is_some_and(|unit_end| {
            !unit_end.starts_with(|c: char| c.is_alphanumeric() || c == '-')
        });
        match number.parse::<i32>() {
            Ok(pixels) if starts_a_value && is_pixels && pixels >= 2 => {
                scaled.push_str(&zoom.scale(pixels).to_string());
            }
            _ => scaled.push_str(number),
        }
        rest = after;
    }
    scaled.push_str(rest);
    scaled
}

/// Sets `settings`' `gtk-xft-dpi` to the desktop's own value times `zoom`;
/// at 100 percent it goes back to following the desktop.
fn follow_desktop_dpi(settings: &gtk::Settings, zoom: UiZoom) {
    settings.reset_property("gtk-xft-dpi");
    if zoom.is_actual_size() {
        return;
    }
    let desktop = settings.gtk_xft_dpi();
    let base = if desktop > 0 { desktop } else { 96 * 1024 };
    settings.set_gtk_xft_dpi((f64::from(base) * zoom.factor()).round() as i32);
}

/// What `color-scheme` says: 1 dark, 2 light, anything else no preference.
pub fn scheme_prefers_dark(value: u32) -> Option<bool> {
    match value {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

type ThemeChanged = Box<dyn Fn(Theme)>;

struct Inner {
    choice: Cell<Appearance>,
    zoom: Cell<UiZoom>,
    provider: gtk::CssProvider,
    /// The portal's answer; `None` without a portal or a preference.
    system_dark: Cell<Option<bool>>,
    /// The desktop's own GTK theme, read before this app replaces it.
    desktop_theme: String,
    applied: Cell<Option<Theme>>,
    on_change: RefCell<Option<ThemeChanged>>,
    #[cfg_attr(windows, allow(dead_code))]
    portal: RefCell<Option<gio::DBusProxy>>,
}

/// Applies the chosen theme and follows the system while it is "Match
/// system". Cheap to clone; every clone is the same appearance.
#[derive(Clone)]
pub struct Styling {
    inner: Rc<Inner>,
}

impl Styling {
    /// Installs the stylesheet on the default display and starts following
    /// the portal.
    pub fn start(choice: Appearance, zoom: UiZoom) -> Styling {
        super::fonts::register();
        let settings = gtk::Settings::default();
        let desktop_theme = settings
            .as_ref()
            .and_then(|settings| settings.gtk_theme_name())
            .map(|name| name.to_string())
            .unwrap_or_default();
        let provider = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
        let styling = Styling {
            inner: Rc::new(Inner {
                choice: Cell::new(choice),
                zoom: Cell::new(zoom),
                provider,
                system_dark: Cell::new(None),
                desktop_theme,
                applied: Cell::new(None),
                on_change: RefCell::new(None),
                portal: RefCell::new(None),
            }),
        };
        #[cfg(not(windows))]
        styling.watch_portal();
        #[cfg(windows)]
        styling.watch_windows();
        super::zoom::set_current(zoom);
        styling.apply();
        styling.apply_dpi();
        styling
    }

    /// Runs `on_change` after every change of the drawn theme.
    pub fn on_change(&self, on_change: impl Fn(Theme) + 'static) {
        *self.inner.on_change.borrow_mut() = Some(Box::new(on_change));
    }

    pub fn choice(&self) -> Appearance {
        self.inner.choice.get()
    }

    pub fn theme(&self) -> Theme {
        match self.inner.choice.get() {
            Appearance::Light => Theme::Light,
            Appearance::Dark => Theme::Dark,
            Appearance::System if self.system_prefers_dark() => Theme::Dark,
            Appearance::System => Theme::Light,
        }
    }

    pub fn set(&self, choice: Appearance) {
        self.inner.choice.set(choice);
        self.apply();
    }

    pub fn zoom(&self) -> UiZoom {
        self.inner.zoom.get()
    }

    /// Takes the stylesheet off the display when the app is done but its
    /// process goes on, as with each GTK test case: every stylesheet left
    /// on the display is matched for every widget drawn after it.
    pub fn remove(&self) {
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_remove_provider_for_display(&display, &self.inner.provider);
        }
    }

    /// Draws everything at `zoom`: the stylesheet, the desktop's font
    /// resolution and the sizes widgets were given in code.
    pub fn set_zoom(&self, zoom: UiZoom) {
        if self.inner.zoom.replace(zoom) != zoom {
            super::zoom::set_current(zoom);
            load_css(&self.inner.provider, &css_at(self.theme(), zoom));
            self.apply_dpi();
        }
    }

    /// `gtk-xft-dpi`, which sizes the text of controls the stylesheet does
    /// not give a size: the desktop's value (96 dpi without one) times the
    /// zoom. The desktop's value is read afresh each time, after dropping
    /// this app's own, so a change of the desktop's text scaling made since
    /// is followed; at 100 percent the desktop's value is left in charge.
    fn apply_dpi(&self) {
        if let Some(settings) = gtk::Settings::default() {
            follow_desktop_dpi(&settings, self.zoom());
        }
    }

    fn apply(&self) {
        let theme = self.theme();
        load_css(&self.inner.provider, &css_at(theme, self.zoom()));
        if let Some(settings) = gtk::Settings::default() {
            // Adwaita, which every GTK 4 ships, under this app's palette: the
            // desktop's own theme would show through in controls it draws.
            settings.set_gtk_theme_name(Some("Adwaita"));
            prefer_scheme(&settings, theme);
        }
        if self.inner.applied.replace(Some(theme)) != Some(theme) {
            if let Some(on_change) = self.inner.on_change.borrow().as_ref() {
                on_change(theme);
            }
        }
    }

    fn system_prefers_dark(&self) -> bool {
        self.inner
            .system_dark
            .get()
            .unwrap_or_else(|| self.inner.desktop_theme.to_lowercase().contains("dark"))
    }

    /// Windows' app mode (Settings > Personalization > Colors), read now and
    /// followed.
    #[cfg(windows)]
    fn watch_windows(&self) {
        self.inner.system_dark.set(windows_prefers_dark());
        let weak = Rc::downgrade(&self.inner);
        // A registry read every two seconds costs less than a thread
        // waiting on `RegNotifyChangeKeyValue`, and follows the switch as
        // promptly as the person notices.
        glib::timeout_add_seconds_local(2, move || {
            let Some(inner) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let dark = windows_prefers_dark();
            if inner.system_dark.replace(dark) != dark {
                let styling = Styling { inner };
                if styling.choice() == Appearance::System {
                    styling.apply();
                }
            }
            glib::ControlFlow::Continue
        });
    }

    /// `org.freedesktop.appearance color-scheme`, read now and followed.
    /// Without a portal the GTK theme's name decides.
    #[cfg(not(windows))]
    fn watch_portal(&self) {
        let Ok(portal) = gio::DBusProxy::for_bus_sync(
            gio::BusType::Session,
            gio::DBusProxyFlags::NONE,
            None,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
            gio::Cancellable::NONE,
        ) else {
            return;
        };
        if let Ok(value) = portal.call_sync(
            "Read",
            Some(&("org.freedesktop.appearance", "color-scheme").to_variant()),
            gio::DBusCallFlags::NONE,
            1000,
            gio::Cancellable::NONE,
        ) {
            self.inner.system_dark.set(scheme_of(&value));
        }
        let weak = Rc::downgrade(&self.inner);
        portal.connect_local("g-signal", false, move |values| {
            let signal = values.get(2)?.get::<String>().ok()?;
            let parameters = values.get(3)?.get::<glib::Variant>().ok()?;
            let inner = weak.upgrade()?;
            if signal != "SettingChanged" || parameters.n_children() < 3 {
                return None;
            }
            let namespace = parameters.child_value(0).str().map(str::to_owned);
            let key = parameters.child_value(1).str().map(str::to_owned);
            if namespace.as_deref() == Some("org.freedesktop.appearance")
                && key.as_deref() == Some("color-scheme")
            {
                inner.system_dark.set(scheme_of(&parameters.child_value(2)));
                let styling = Styling { inner };
                if styling.choice() == Appearance::System {
                    styling.apply();
                }
            }
            None
        });
        *self.inner.portal.borrow_mut() = Some(portal);
    }
}

/// Tells GTK's own drawing which scheme to use: `gtk-interface-color-scheme`
/// where GTK has it (4.20 and later), else the dark-theme preference it
/// replaces.
fn prefer_scheme(settings: &gtk::Settings, theme: Theme) {
    const SCHEME: &str = "gtk-interface-color-scheme";
    let nick = match theme {
        Theme::Light => "light",
        Theme::Dark => "dark",
    };
    let scheme = settings
        .find_property(SCHEME)
        .filter(|spec| spec.flags().contains(glib::ParamFlags::WRITABLE))
        .and_then(|spec| glib::EnumClass::with_type(spec.value_type()))
        .and_then(|class| class.to_value_by_nick(nick));
    match scheme {
        Some(value) => settings.set_property_from_value(SCHEME, &value),
        None => settings.set_gtk_application_prefer_dark_theme(theme == Theme::Dark),
    }
}

/// Loads `css` into `provider`.
pub fn load_css(provider: &gtk::CssProvider, css: &str) {
    provider.load_from_data(css);
}

/// Whether Windows' app mode is dark: `AppsUseLightTheme` is 0 under
/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`;
/// `None` where the value is missing (before Windows 10 1809).
#[cfg(windows)]
fn windows_prefers_dark() -> Option<bool> {
    use agent_relay_desktop_core::install::windows::registry;
    registry::read_dword(
        registry::Root::CurrentUser,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )
    .map(|light| light == 0)
}

/// A `u32` however deeply the portal wraps it in variants and tuples.
#[cfg(not(windows))]
fn scheme_of(value: &glib::Variant) -> Option<bool> {
    let mut value = value.clone();
    loop {
        if let Some(number) = value.get::<u32>() {
            return scheme_prefers_dark(number);
        }
        if let Some(inner) = value.as_variant() {
            value = inner;
        } else if value.is_container() && value.n_children() > 0 {
            value = value.child_value(0);
        } else {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_100_percent_the_stylesheet_is_unchanged() {
        for theme in [Theme::Light, Theme::Dark] {
            assert_eq!(css(theme), colored(theme), "{theme:?}");
            assert_eq!(css_at(theme, UiZoom::ACTUAL_SIZE), colored(theme));
        }
        let sample = "a { padding: 0 6px; border: 1px solid #12px; margin: -0.5px; x: 1.5px; }";
        assert_eq!(scale_pixels(sample, UiZoom::ACTUAL_SIZE), sample);
    }

    #[test]
    fn at_150_percent_every_size_is_half_again_in_whole_pixels() {
        let zoom = UiZoom::from_percent(150);
        assert_eq!(
            scale_pixels(
                "window { font-size: 13px; min-height: 34px; padding: 0 6px; border-radius: 999px; }",
                zoom
            ),
            "window { font-size: 20px; min-height: 51px; padding: 0 9px; border-radius: 1499px; }"
        );
        // Hairlines, fractions, colors and names keep what they say.
        let kept = "a { border: 1px solid #222px; outline-offset: -1px; letter-spacing: 0.2px; b2px: 4pxa; }";
        assert_eq!(scale_pixels(kept, zoom), kept);
        let light = css_at(Theme::Light, zoom);
        assert!(light.contains("font-size: 20px"), "13px fonts become 20px");
        assert!(!light.contains("font-size: 13px"));
        assert!(light.contains("1px solid"), "borders stay one pixel");
        assert_eq!(
            light.matches("px").count(),
            css(Theme::Light).matches("px").count()
        );
    }

    #[test]
    fn every_palette_color_is_filled_in() {
        for theme in [Theme::Light, Theme::Dark] {
            let text = css(theme);
            assert!(!text.contains('$'), "{theme:?} leaves a $name");
        }
        assert!(css(Theme::Dark).contains("#0f1b29"));
        assert!(css(Theme::Light).contains("#ffffff"));
    }

    #[test]
    fn primary_buttons_are_ink_and_sign_in_keeps_the_brand() {
        for (theme, ink, surface) in [
            (Theme::Light, "#20282e", "#ffffff"),
            (Theme::Dark, "#edf4fb", "#0f1b29"),
        ] {
            let css = css(theme);
            let primary = rules_for(&css, "button.primary");
            assert_eq!(primary.len(), 1, "{theme:?}");
            assert!(primary[0].contains(&format!("background: {ink};")));
            assert!(primary[0].contains(&format!("color: {surface};")));
            assert!(primary[0].contains("border-radius: 8px;"));
            assert!(primary[0].contains("box-shadow: none;"));
            let brand = rules_for(&css, ".signin-panel button.primary");
            assert_eq!(brand.len(), 1, "{theme:?}");
            assert!(brand[0].contains("background: #2d6a9c;"));
            assert!(brand[0].contains("color: #ffffff;"));
            assert!(brand[0].contains("border: 1.5px solid #234969;"));
            assert!(brand[0].contains("border-radius: 10px 10px 10px 3px;"));
            // The brand rule must follow the generic one to win.
            assert!(
                css.find(".signin-panel button.primary {").unwrap()
                    > css.find("\nbutton.primary {").unwrap()
            );
        }
    }

    /// The rule that sets `selector`'s own declarations, wherever it sits in
    /// a selector list.
    fn rules_for<'a>(css: &'a str, selector: &str) -> Vec<&'a str> {
        css.lines()
            .filter(|line| {
                line.split('{')
                    .next()
                    .is_some_and(|selectors| selectors.split(',').any(|s| s.trim() == selector))
            })
            .collect()
    }

    #[test]
    fn the_logo_never_shows_a_hover_pressed_or_focus_box() {
        for theme in [Theme::Light, Theme::Dark] {
            let css = css(theme);
            let brand = css
                .find("button.header-brand:hover:not(:disabled)")
                .unwrap();
            // GTK takes the later of two equally specific rules, so the
            // brand's must follow every generic button hover.
            for generic in [
                "button:hover:not(:disabled)",
                "button.flat:hover:not(:disabled)",
                "button:active:not(:disabled), button:checked",
            ] {
                assert!(
                    css.find(generic).unwrap() < brand,
                    "{generic} after the brand"
                );
            }
            for state in [
                "button.header-brand:hover:not(:disabled)",
                "button.header-brand:active:not(:disabled)",
                "button.header-brand:focus-visible",
            ] {
                let rules = rules_for(&css, state);
                assert_eq!(rules.len(), 1, "{state}");
                assert!(rules[0].contains("background-color: transparent;"));
                assert!(rules[0].contains("outline: none;"));
                assert!(rules[0].contains("box-shadow: none;"));
            }
        }
    }

    #[test]
    fn the_search_icon_is_plain_inside_one_field() {
        let css = css(Theme::Light);
        let hover = rules_for(
            &css,
            ".session-search-bar menubutton.search-icon > button:hover:not(:disabled)",
        );
        assert_eq!(hover.len(), 1);
        assert!(hover[0].contains("background: transparent;"));
        assert!(hover[0].contains("border: none;"));
        assert!(
            css.find(".cloud-select.flat > button:hover:not(:disabled)")
                .unwrap()
                < css
                    .find(".session-search-bar menubutton.search-icon > button:hover")
                    .unwrap()
        );
        assert!(css.contains(
            ".global-header { min-height: 40px; background: #ffffff; padding: 0 24px 0 0; }"
        ));
    }

    #[test]
    fn checkboxes_take_the_brand_blue_without_a_click_ring() {
        for theme in [Theme::Light, Theme::Dark] {
            let css = css(theme);
            let checked = rules_for(&css, "check:checked");
            let accent = if theme == Theme::Light { "#4a90c2" } else { "#74b8e2" };
            assert!(checked[0].contains(&format!("background-color: {accent};")));
            let unfocused = rules_for(&css, "checkbutton:focus:not(:focus-visible) check");
            assert!(unfocused[0].contains("outline: none;"));
        }
    }

    #[test]
    fn the_portal_scheme_reads_as_dark_light_or_none() {
        assert_eq!(scheme_prefers_dark(1), Some(true));
        assert_eq!(scheme_prefers_dark(2), Some(false));
        assert_eq!(scheme_prefers_dark(0), None);
    }
}
