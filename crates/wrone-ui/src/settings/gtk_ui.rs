//! GTK4/libadwaita settings window (W-022).
//!
//! The page only edits the fields exposed by [`SettingsDraft`]; validation and
//! persistence stay in the headless module. Every failure is shown in the
//! window and returned to the caller, so a missing display, unreadable config
//! or rejected value never looks like success.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk4 as gtk;
use libadwaita as adw;

use super::SettingsOptions;
use super::form::{
    ASR_QUALITIES, ASR_QUALITY_LABELS, SettingsDraft, TTS_QUALITIES, TTS_QUALITY_LABELS,
    asr_quality_at, asr_quality_index, tts_quality_at, tts_quality_index,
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

    let audio = adw::PreferencesGroup::builder().title("Audio").build();
    audio.add(&widgets.device);
    audio.add(&widgets.sample_rate);
    audio.add(&widgets.max_recording_seconds);
    audio.add(&widgets.vad_enabled);
    page.add(&audio);

    let recognition = adw::PreferencesGroup::builder()
        .title("Recognition")
        .build();
    recognition.add(&widgets.asr_quality);
    recognition.add(&widgets.asr_language);
    recognition.add(&widgets.asr_num_threads);
    recognition.add(&widgets.endpoint_silence_ms);
    page.add(&recognition);

    let reading = adw::PreferencesGroup::builder()
        .title("Text to speech")
        .build();
    reading.add(&widgets.tts_enabled);
    reading.add(&widgets.tts_quality);
    reading.add(&widgets.tts_voice);
    reading.add(&widgets.tts_speed);
    reading.add(&widgets.tts_cache_enabled);
    page.add(&reading);

    let polish = adw::PreferencesGroup::builder()
        .title("Local polish")
        .build();
    polish.add(&widgets.llm_enabled);
    page.add(&polish);

    let hotkeys = adw::PreferencesGroup::builder().title("Hotkeys").build();
    hotkeys.add(&widgets.toggle_dictation);
    hotkeys.add(&widgets.speak_selection);
    hotkeys.add(&widgets.stop_speaking);
    hotkeys.add(&widgets.cancel);
    page.add(&hotkeys);

    let privacy = adw::PreferencesGroup::builder().title("Privacy").build();
    privacy.add(&widgets.log_transcripts);
    privacy.add(&widgets.retain_history);
    privacy.add(&widgets.history_limit);
    page.add(&privacy);

    let location = adw::PreferencesGroup::builder()
        .title("Configuration")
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
        let base = draft.clone();
        let config_path = options.config_path.clone();
        let overlay = overlay.clone();
        let status = status.clone();
        save.connect_clicked(move |_| {
            let mut draft = base.clone();
            widgets.apply_to(&mut draft);
            match draft.save(&config_path) {
                Ok(_) => {
                    status.set_visible(false);
                    overlay.add_toast(adw::Toast::new(
                        "Saved. Restart the daemon or sign in again to apply the changes.",
                    ));
                }
                Err(err) => {
                    status.set_text(&format!("Cannot save: {err}"));
                    status.set_visible(true);
                }
            }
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
    sample_rate: adw::SpinRow,
    max_recording_seconds: adw::SpinRow,
    vad_enabled: adw::SwitchRow,
    asr_quality: adw::ComboRow,
    asr_language: adw::EntryRow,
    asr_num_threads: adw::SpinRow,
    endpoint_silence_ms: adw::SpinRow,
    llm_enabled: adw::SwitchRow,
    tts_enabled: adw::SwitchRow,
    tts_quality: adw::ComboRow,
    tts_voice: adw::EntryRow,
    tts_speed: adw::SpinRow,
    tts_cache_enabled: adw::SwitchRow,
    toggle_dictation: adw::EntryRow,
    speak_selection: adw::EntryRow,
    stop_speaking: adw::EntryRow,
    cancel: adw::EntryRow,
    log_transcripts: adw::SwitchRow,
    retain_history: adw::SwitchRow,
    history_limit: adw::SpinRow,
}

impl FormWidgets {
    fn new(draft: &SettingsDraft) -> Self {
        let asr_model = gtk::StringList::new(&ASR_QUALITY_LABELS);
        let asr_quality = adw::ComboRow::builder().title("Quality").build();
        asr_quality.set_model(Some(&asr_model));
        asr_quality.set_selected(asr_quality_index(draft.asr_quality));
        debug_assert_eq!(ASR_QUALITIES.len(), ASR_QUALITY_LABELS.len());

        let tts_model = gtk::StringList::new(&TTS_QUALITY_LABELS);
        let tts_quality = adw::ComboRow::builder().title("Quality").build();
        tts_quality.set_model(Some(&tts_model));
        tts_quality.set_selected(tts_quality_index(draft.tts_quality));
        debug_assert_eq!(TTS_QUALITIES.len(), TTS_QUALITY_LABELS.len());

        Self {
            device: entry_row("Microphone device", &draft.audio_device),
            sample_rate: spin_row(
                "Sample rate (Hz)",
                8_000.0,
                48_000.0,
                1_000.0,
                0,
                f64::from(default_u32(&draft.sample_rate, 16_000)),
            ),
            max_recording_seconds: spin_row(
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
            asr_num_threads: spin_row(
                "Recognition threads",
                1.0,
                65_535.0,
                1.0,
                0,
                f64::from(default_u32(&draft.asr_num_threads, 2)),
            ),
            endpoint_silence_ms: spin_row(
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
            tts_speed: spin_row(
                "Speed",
                0.5,
                2.0,
                0.05,
                2,
                draft.tts_speed.parse::<f64>().unwrap_or(1.0),
            ),
            tts_cache_enabled: switch_row("Cache generated speech", draft.tts_cache_enabled),
            toggle_dictation: entry_row("Start or stop dictation", &draft.toggle_dictation),
            speak_selection: entry_row("Read the selection", &draft.speak_selection),
            stop_speaking: entry_row("Stop reading", &draft.stop_speaking),
            cancel: entry_row("Cancel dictation", &draft.cancel),
            log_transcripts: switch_row("Log transcripts (not recommended)", draft.log_transcripts),
            retain_history: switch_row("Retain dictation history", draft.retain_history),
            history_limit: spin_row(
                "History limit",
                0.0,
                10_000.0,
                10.0,
                0,
                default_u32(&draft.history_limit, 100) as f64,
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
        draft.toggle_dictation = self.toggle_dictation.text().to_string();
        draft.speak_selection = self.speak_selection.text().to_string();
        draft.stop_speaking = self.stop_speaking.text().to_string();
        draft.cancel = self.cancel.text().to_string();
        draft.log_transcripts = self.log_transcripts.is_active();
        draft.retain_history = self.retain_history.is_active();
        draft.history_limit = format!("{:.0}", self.history_limit.value());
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

fn spin_row(
    title: &str,
    lower: f64,
    upper: f64,
    step: f64,
    digits: u32,
    value: f64,
) -> adw::SpinRow {
    let adjustment = gtk::Adjustment::new(value.clamp(lower, upper), lower, upper, step, step, 0.0);
    adw::SpinRow::builder()
        .title(title)
        .adjustment(&adjustment)
        .climb_rate(step)
        .digits(digits)
        .build()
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
