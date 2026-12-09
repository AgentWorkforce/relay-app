//! The prototype’s compact theme selector, using the existing appearance preference.
use super::*;

impl App {
    pub(super) fn appearance_section(&self, column: &gtk::Box) {
        let (section, group) = settings_section("Appearance", None);
        let options = hbox(2, &["settings-segment"]);
        let chosen = self.prefs().appearance();
        for (choice, title) in [
            (Appearance::System, "Match system"),
            (Appearance::Light, "Light"),
            (Appearance::Dark, "Dark"),
        ] {
            let option = gtk::ToggleButton::with_label(title);
            option.add_css_class("flat");
            // Keep the segmented control within the narrow content area at
            // high zoom. At normal width the labels retain one line.
            if let Some(label) = option.child().and_downcast::<gtk::Label>() {
                label.set_wrap(true);
                label.set_wrap_mode(gtk::pango::WrapMode::Word);
                label.set_justify(gtk::Justification::Center);
            }
            option.set_active(chosen == choice);
            widgets::name(&option, title);
            let choose = self.on(move |app| app.set_appearance(choice));
            option.connect_clicked(move |_| choose());
            options.append(&option);
        }
        self.append_zoom_row(
            &group,
            &settings_row("Theme", "", "", Some(options.upcast_ref()), &[]).0,
        );
        column.append(&section);
    }

    pub fn set_appearance(&self, choice: Appearance) {
        let _ = self.inner.prefs.borrow_mut().set_appearance(choice);
        self.inner.styling.set(choice);
        self.render_settings();
    }
}
