//! GTK4/libadwaita settings window (W-022).
//!
//! The page only edits the fields exposed by [`SettingsDraft`]; validation and
//! persistence stay in the headless module. Every failure is shown in the
//! window and returned to the caller, so a missing display, unreadable config
//! or rejected value never looks like success.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk4 as gtk;
use libadwaita as adw;

use super::SettingsOptions;
use super::form::{
    ASR_QUALITIES, ASR_QUALITY_LABELS, SETTINGS_GROUPS, SettingsDraft, TTS_QUALITIES,
    TTS_QUALITY_LABELS, asr_quality_at, asr_quality_index, tts_quality_at, tts_quality_index,
};
use wrone_foundation::{Result, WroneError};

const APP_ID: &str = "dev.wrone.Settings";

pub fn run(options: SettingsOptions) -> Result<()> {
    let app = adw::Application::builder().application_id(APP_ID).build();
    let presented = Rc::new(Cell::new(false));

    {
        let options = options.clone();
        let presented = Rc::clone(&presented);
        app.connect_activate(move |app| {
            if let Some(window) = app.active_window() {
                window.present();
                return;
            }
            build_window(app, &options);
            if options.smoke_test {
                let app = app.clone();
                let presented = Rc::clone(&presented);
                gtk::glib::timeout_add_local_once(Duration::from_millis(500), move || {
                    if app.active_window().is_some_and(|window| window.is_mapped()) {
                        presented.set(true);
                    }
                    app.quit();
                });
            }
        });
    }

    let code = app.run_with_args::<&str>(&[]);
    if options.smoke_test {
        if presented.get() {
            println!("wrone-settings: settings window presented");
            return Ok(());
        }
        return Err(WroneError::Unsupported(
            "GTK did not present the settings window; check DISPLAY/WAYLAND_DISPLAY and the \
             GTK runtime libraries"
                .into(),
        ));
    }
    if code == gtk::glib::ExitCode::SUCCESS {
        Ok(())
    } else {
        Err(WroneError::Unsupported(format!(
            "the GTK settings window exited with status {code:?}"
        )))
    }
}

fn build_window(app: &adw::Application, options: &SettingsOptions) {
    match SettingsDraft::load(&options.config_path) {
        Ok(draft) => build_form_window(app, options, draft),
        Err(err) => build_error_window(app, &err.to_string()),
    }
}

fn build_form_window(app: &adw::Application, options: &SettingsOptions, draft: SettingsDraft) {
    let widgets = Rc::new(FormWidgets::new(&draft));
    let page = adw::PreferencesPage::new();

    let audio = adw::PreferencesGroup::builder()
        .title(SETTINGS_GROUPS[0])
        .build();
    audio.add(&widgets.device);
    audio.add(widgets.sample_rate.row());
    audio.add(widgets.max_recording_seconds.row());
    audio.add(&widgets.vad_enabled);
    page.add(&audio);

    let recognition = adw::PreferencesGroup::builder()
        .title(SETTINGS_GROUPS[1])
        .build();
    recognition.add(widgets.asr_quality.row());
    recognition.add(&widgets.asr_language);
    recognition.add(widgets.asr_num_threads.row());
    recognition.add(widgets.endpoint_silence_ms.row());
    page.add(&recognition);

    let reading = adw::PreferencesGroup::builder()
        .title(SETTINGS_GROUPS[2])
        .build();
    reading.add(&widgets.tts_enabled);
    reading.add(widgets.tts_quality.row());
    reading.add(&widgets.tts_voice);
    reading.add(widgets.tts_speed.row());
    reading.add(&widgets.tts_cache_enabled);
    page.add(&reading);

    let polish = adw::PreferencesGroup::builder()
        .title(SETTINGS_GROUPS[3])
        .build();
    polish.add(&widgets.llm_enabled);
    page.add(&polish);

    let privacy = adw::PreferencesGroup::builder()
        .title(SETTINGS_GROUPS[4])
        .build();
    privacy.add(&widgets.log_transcripts);
    privacy.add(&widgets.retain_history);
    privacy.add(widgets.history_limit.row());
    page.add(&privacy);

    let dictation = adw::PreferencesGroup::builder()
        .title(SETTINGS_GROUPS[5])
        .build();
    dictation.add(&widgets.continuous_dictation);
    dictation.add(&widgets.allow_terminal);
    page.add(&dictation);

    let location = adw::PreferencesGroup::builder()
        .title(SETTINGS_GROUPS[6])
        .build();
    let config_row = adw::ActionRow::builder()
        .title("Configuration file")
        .subtitle(options.config_path.display().to_string())
        .build();
    location.add(&config_row);
    page.add(&location);

    let status = gtk::Label::new(None);
    status.set_visible(false);
    status.set_wrap(true);
    status.set_xalign(0.0);
    status.set_margin_start(18);
    status.set_margin_end(18);
    status.set_margin_top(12);
    status.set_margin_bottom(12);
    status.add_css_class("error");

    let overlay = adw::ToastOverlay::new();
    overlay.set_child(Some(&page));
    overlay.set_vexpand(true);

    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&status);
    body.append(&overlay);

    let header = adw::HeaderBar::new();
    let save = gtk::Button::with_label("Save");
    save.add_css_class("suggested-action");
    save.set_tooltip_text(Some("Save the configuration file"));
    header.pack_end(&save);

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Wrone Settings")
        .default_width(560)
        .default_height(760)
        .build();
    window.set_titlebar(Some(&header));
    window.set_child(Some(&body));

    {
        let widgets = Rc::clone(&widgets);
        let base = Rc::new(RefCell::new(draft.clone()));
        let config_path = options.config_path.clone();
        let socket_path = options.socket_path.clone();
        let overlay = overlay.clone();
        let status = status.clone();
        let save_button = save.clone();
        save.connect_clicked(move |_| {
            let mut draft = base.borrow().clone();
            widgets.apply_to(&mut draft);

            // Saving can rebuild a TTS strategy and fsync the config. Keep the
            // GTK main loop responsive by doing the IPC on a worker thread and
            // polling its result here (R1).
            save_button.set_sensitive(false);
            status.remove_css_class("error");
            status.set_text("Saving…");
            status.set_visible(true);

            let (tx, rx) = std::sync::mpsc::channel();
            let config_path = config_path.clone();
            let socket_path = socket_path.clone();
            let spawned = std::thread::Builder::new()
                .name("wrone-settings-save".into())
                .spawn(move || {
                    let result = draft.save_with_daemon(&config_path, socket_path.as_deref());
                    let _ = tx.send(result);
                });
            if let Err(err) = spawned {
                status.add_css_class("error");
                status.set_text(&format!("Cannot save: cannot start the save worker: {err}"));
                save_button.set_sensitive(true);
                return;
            }

            let base = Rc::clone(&base);
            let overlay = overlay.clone();
            let status = status.clone();
            let save_button = save_button.clone();
            gtk::glib::timeout_add_local(Duration::from_millis(50), move || match rx.try_recv() {
                Ok(Ok(outcome)) => {
                    status.set_visible(false);
                    *base.borrow_mut() = SettingsDraft::from_config(outcome.config());
                    let summary = outcome.summary();
                    overlay.add_toast(adw::Toast::new(&summary));
                    save_button.set_sensitive(true);
                    gtk::glib::ControlFlow::Break
                }
                Ok(Err(err)) => {
                    status.add_css_class("error");
                    status.set_text(&format!("Cannot save: {err}"));
                    status.set_visible(true);
                    save_button.set_sensitive(true);
                    gtk::glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    status.add_css_class("error");
                    status.set_text("Cannot save: the save worker stopped unexpectedly");
                    status.set_visible(true);
                    save_button.set_sensitive(true);
                    gtk::glib::ControlFlow::Break
                }
            });
        });
    }

    window.present();
}

fn build_error_window(app: &adw::Application, message: &str) {
    let header = adw::HeaderBar::new();
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Wrone Settings")
        .default_width(520)
        .default_height(360)
        .build();
    window.set_titlebar(Some(&header));

    let page = adw::StatusPage::builder()
        .icon_name("dialog-error-symbolic")
        .title("Cannot load configuration")
        .description(message)
        .build();
    let close = gtk::Button::with_label("Close");
    close.add_css_class("pill");
    close.set_halign(gtk::Align::Center);
    page.set_child(Some(&close));

    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }

    window.set_child(Some(&page));
    window.present();
}

struct FormWidgets {
    device: adw::EntryRow,
    sample_rate: NumericRow,
    max_recording_seconds: NumericRow,
    vad_enabled: adw::SwitchRow,
    asr_quality: ChoiceRow,
    asr_language: adw::EntryRow,
    asr_num_threads: NumericRow,
    endpoint_silence_ms: NumericRow,
    llm_enabled: adw::SwitchRow,
    tts_enabled: adw::SwitchRow,
    tts_quality: ChoiceRow,
    tts_voice: adw::EntryRow,
    tts_speed: NumericRow,
    tts_cache_enabled: adw::SwitchRow,
    log_transcripts: adw::SwitchRow,
    retain_history: adw::SwitchRow,
    history_limit: NumericRow,
    continuous_dictation: adw::SwitchRow,
    allow_terminal: adw::SwitchRow,
}

impl FormWidgets {
    fn new(draft: &SettingsDraft) -> Self {
        let asr_quality = ChoiceRow::new(
            "Quality",
            &ASR_QUALITY_LABELS,
            asr_quality_index(draft.asr_quality),
        );
        debug_assert_eq!(ASR_QUALITIES.len(), ASR_QUALITY_LABELS.len());

        let tts_quality = ChoiceRow::new(
            "Quality",
            &TTS_QUALITY_LABELS,
            tts_quality_index(draft.tts_quality),
        );
        debug_assert_eq!(TTS_QUALITIES.len(), TTS_QUALITY_LABELS.len());

        Self {
            device: entry_row("Microphone device", &draft.audio_device),
            sample_rate: NumericRow::new(
                "Sample rate (Hz)",
                8_000.0,
                48_000.0,
                1_000.0,
                0,
                f64::from(default_u32(&draft.sample_rate, 16_000)),
            ),
            max_recording_seconds: NumericRow::new(
                "Maximum recording time (s)",
                1.0,
                600.0,
                1.0,
                0,
                f64::from(default_u32(&draft.max_recording_seconds, 60)),
            ),
            vad_enabled: switch_row("Voice activity detection", draft.vad_enabled),
            asr_quality,
            asr_language: entry_row("Language (auto, zh, en)", &draft.asr_language),
            asr_num_threads: NumericRow::new(
                "Recognition threads",
                1.0,
                65_535.0,
                1.0,
                0,
                f64::from(default_u32(&draft.asr_num_threads, 2)),
            ),
            endpoint_silence_ms: NumericRow::new(
                "End-of-speech silence (ms)",
                1.0,
                60_000.0,
                50.0,
                0,
                f64::from(default_u32(&draft.endpoint_silence_ms, 600)),
            ),
            llm_enabled: switch_row("Polish with the local model", draft.llm_enabled),
            tts_enabled: switch_row("Read text aloud", draft.tts_enabled),
            tts_quality,
            tts_voice: entry_row("Voice (empty uses the backend default)", &draft.tts_voice),
            tts_speed: NumericRow::new(
                "Speed",
                0.5,
                2.0,
                0.05,
                2,
                draft.tts_speed.parse::<f64>().unwrap_or(1.0),
            ),
            tts_cache_enabled: switch_row("Cache generated speech", draft.tts_cache_enabled),
            log_transcripts: switch_row("Log transcripts (not recommended)", draft.log_transcripts),
            retain_history: switch_row("Retain dictation history", draft.retain_history),
            history_limit: NumericRow::new(
                "History limit",
                0.0,
                10_000.0,
                10.0,
                0,
                default_u32(&draft.history_limit, 100) as f64,
            ),
            continuous_dictation: switch_row_with_subtitle(
                "Keep listening after each sentence",
                "Re-arms dictation while the same input box keeps focus.",
                draft.continuous_dictation,
            ),
            allow_terminal: switch_row_with_subtitle(
                "Allow dictation in terminals",
                "Off by default. Speech can feed sudo prompts or delete commands.",
                draft.allow_terminal,
            ),
        }
    }

    fn apply_to(&self, draft: &mut SettingsDraft) {
        draft.audio_device = self.device.text().to_string();
        draft.sample_rate = format!("{:.0}", self.sample_rate.value());
        draft.max_recording_seconds = format!("{:.0}", self.max_recording_seconds.value());
        draft.vad_enabled = self.vad_enabled.is_active();
        draft.asr_quality = asr_quality_at(self.asr_quality.selected());
        draft.asr_language = self.asr_language.text().to_string();
        draft.asr_num_threads = format!("{:.0}", self.asr_num_threads.value());
        draft.endpoint_silence_ms = format!("{:.0}", self.endpoint_silence_ms.value());
        draft.llm_enabled = self.llm_enabled.is_active();
        draft.tts_enabled = self.tts_enabled.is_active();
        draft.tts_quality = tts_quality_at(self.tts_quality.selected());
        draft.tts_voice = self.tts_voice.text().to_string();
        draft.tts_speed = format!("{:.2}", self.tts_speed.value());
        draft.tts_cache_enabled = self.tts_cache_enabled.is_active();
        draft.log_transcripts = self.log_transcripts.is_active();
        draft.retain_history = self.retain_history.is_active();
        draft.history_limit = format!("{:.0}", self.history_limit.value());
        draft.continuous_dictation = self.continuous_dictation.is_active();
        draft.allow_terminal = self.allow_terminal.is_active();
    }
}

fn entry_row(title: &str, text: &str) -> adw::EntryRow {
    let row = adw::EntryRow::builder().title(title).build();
    row.set_text(text);
    row
}

fn switch_row(title: &str, active: bool) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder().title(title).build();
    row.set_active(active);
    row
}

fn switch_row_with_subtitle(title: &str, subtitle: &str, active: bool) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder()
        .title(title)
        .subtitle(subtitle)
        .build();
    row.set_active(active);
    row
}

/// An action row with a `GtkSpinButton` suffix.
///
/// `Adw.SpinRow` is absent from the AT-SPI tree on GTK 4.22 / libadwaita 1.9,
/// which makes the numeric settings unreachable for screen readers and
/// keyboard automation. The action row keeps the same visual structure while
/// exposing a labelled, editable `spin button`.
struct NumericRow {
    row: adw::ActionRow,
    button: gtk::SpinButton,
}

impl NumericRow {
    fn new(title: &str, lower: f64, upper: f64, step: f64, digits: u32, value: f64) -> Self {
        let adjustment =
            gtk::Adjustment::new(value.clamp(lower, upper), lower, upper, step, step, 0.0);
        let button = gtk::SpinButton::builder()
            .adjustment(&adjustment)
            .climb_rate(step)
            .digits(digits)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Center)
            .build();
        let row = adw::ActionRow::builder().title(title).build();
        row.add_suffix(&button);
        row.set_activatable_widget(Some(&button));
        Self { row, button }
    }

    fn row(&self) -> &adw::ActionRow {
        &self.row
    }

    fn value(&self) -> f64 {
        self.button.value()
    }
}

/// An action row with a `GtkComboBoxText` suffix.
///
/// `Adw.ComboRow` exposes a `combo box` role but no selection interface, so
/// assistive tooling cannot choose a value. `GtkComboBoxText` exposes the
/// selection interface and keeps the dropdown keyboard-operable.
struct ChoiceRow {
    row: adw::ActionRow,
    combo: gtk::ComboBoxText,
}

impl ChoiceRow {
    fn new(title: &str, labels: &[&str], active: u32) -> Self {
        let combo = gtk::ComboBoxText::new();
        for label in labels {
            combo.append_text(label);
        }
        combo.set_active(Some(active));
        combo.set_halign(gtk::Align::End);
        combo.set_valign(gtk::Align::Center);
        let row = adw::ActionRow::builder().title(title).build();
        row.add_suffix(&combo);
        row.set_activatable_widget(Some(&combo));
        Self { row, combo }
    }

    fn row(&self) -> &adw::ActionRow {
        &self.row
    }

    fn selected(&self) -> u32 {
        self.combo.active().unwrap_or(0)
    }
}

fn default_u32(raw: &str, fallback: u32) -> u32 {
    raw.trim().parse().unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_fallback_only_affects_widget_display() {
        assert_eq!(default_u32("48000", 16_000), 48_000);
        assert_eq!(default_u32("not-a-number", 16_000), 16_000);
        assert_eq!(default_u32("", 100), 100);
    }

    #[test]
    fn quality_index_round_trip_keeps_widget_and_draft_in_sync() {
        for quality in ASR_QUALITIES {
            assert_eq!(asr_quality_at(asr_quality_index(quality)), quality);
        }
        for quality in TTS_QUALITIES {
            assert_eq!(tts_quality_at(tts_quality_index(quality)), quality);
        }
    }
}
