//! The settings window (egui). It runs as its own process, `rustpaw --settings`, so its memory
//! is only used while it is open; when it saves, it writes config.toml (and the API key to the
//! keychain) and tells the running cat to reload.

use brain::Config;
use eframe::egui;

const SAFE_TOOLS: &[(&str, &str)] = &[
    ("open_app", "Open apps"),
    ("open_url", "Open web pages"),
    ("open_file", "Open files"),
    ("look_at_screen", "Look at the screen"),
    ("phone_open_app", "Open apps on the phone"),
    ("phone_key", "Press phone buttons"),
    ("phone_screenshot", "Phone screenshots"),
    ("phone_dial", "Open the phone dialer"),
    ("phone_sms_draft", "Draft texts on the phone"),
];

const HOTKEYS: &[&str] = &["Ctrl+Space", "Ctrl+Shift+Space", "Ctrl+Alt+K", "Alt+Shift+R", "Win+Shift+R"];

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Rusty,
    Brain,
    Phone,
    Safety,
    Privacy,
}

struct SettingsApp {
    cfg: Config,
    saved: Config,
    tab: Tab,
    key_input: String,
    has_key: bool,
    autostart: bool,
    autostart_saved: bool,
    status: String,
}

pub fn run() -> anyhow::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Rustpaw settings").with_inner_size([540.0, 620.0]).with_min_inner_size([420.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Rustpaw settings",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_pixels_per_point(cc.egui_ctx.pixels_per_point() * 1.05);
            Ok(Box::new(SettingsApp::new()))
        }),
    )
    .map_err(|e| anyhow::anyhow!("settings window failed: {e}"))
}

impl SettingsApp {
    fn new() -> Self {
        let cfg = Config::load();
        let autostart = crate::win::autostart_enabled();
        SettingsApp { saved: cfg.clone(), cfg, tab: Tab::Rusty, key_input: String::new(), has_key: brain::secrets::api_key().is_some(), autostart, autostart_saved: autostart, status: String::new() }
    }

    fn dirty(&self) -> bool {
        self.cfg != self.saved || self.autostart != self.autostart_saved
    }

    fn save(&mut self) {
        if crate::win::parse_hotkey(&self.cfg.hotkey).is_none() {
            self.status = format!("\"{}\" isn't a hotkey I understand (try Ctrl+Space).", self.cfg.hotkey);
            return;
        }
        if let Err(e) = self.cfg.save() {
            self.status = format!("Couldn't save: {e}");
            return;
        }
        if self.autostart != self.autostart_saved && crate::win::set_autostart(self.autostart) {
            self.autostart_saved = self.autostart;
        }
        self.saved = self.cfg.clone();
        self.status = if crate::win::notify_running_reload() { "Saved. Rusty picked up the changes.".into() } else { "Saved. They apply next time Rusty starts.".into() };
    }

    fn rusty(&mut self, ui: &mut egui::Ui) {
        let c = &mut self.cfg;
        ui.heading("Rusty");
        ui.add(egui::Slider::new(&mut c.cat.size, 2..=5).text("size (x)"));
        egui::ComboBox::from_label("coat").selected_text(c.cat.skin.clone()).show_ui(ui, |ui| {
            for s in crate::sprites::SKINS {
                ui.selectable_value(&mut c.cat.skin, s.to_string(), s);
            }
        });
        egui::ComboBox::from_label("hat").selected_text(c.cat.hat.clone()).show_ui(ui, |ui| {
            for h in crate::sprites::HATS {
                ui.selectable_value(&mut c.cat.hat, h.to_string(), h);
            }
        });
        ui.checkbox(&mut c.cat.chase_cursor, "Chase the cursor when it moves fast");
        ui.checkbox(&mut c.cat.wander, "Wander around when idle");
        ui.checkbox(&mut c.cat.perch_on_windows, "Sit on the focused window's title bar");
        ui.add(egui::Slider::new(&mut c.cat.sleep_after_minutes, 1..=60).text("minutes idle before a nap"));
        ui.separator();
        ui.checkbox(&mut c.sounds, "Meows and effect sounds");
        ui.checkbox(&mut c.seasonal, "Seasonal effects (snow in December)");
        ui.horizontal(|ui| {
            ui.label("Quiet hours (no sounds or wandering):");
            ui.add(egui::TextEdit::singleline(&mut c.quiet_hours).desired_width(110.0).hint_text("23:00-08:00"));
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Hotkey to talk:");
            egui::ComboBox::from_id_salt("hotkey").selected_text(c.hotkey.clone()).show_ui(ui, |ui| {
                for h in HOTKEYS {
                    ui.selectable_value(&mut c.hotkey, h.to_string(), *h);
                }
            });
            ui.add(egui::TextEdit::singleline(&mut c.hotkey).desired_width(140.0));
        });
        ui.checkbox(&mut self.autostart, "Start Rusty when I sign in to Windows");
        ui.separator();
        ui.checkbox(&mut c.updates.auto_update, "Install updates automatically");
        ui.horizontal(|ui| {
            ui.label("Update channel:");
            ui.radio_value(&mut c.updates.channel, "stable".to_string(), "stable");
            ui.radio_value(&mut c.updates.channel, "beta".to_string(), "beta (weekly)");
        });
    }

    fn brain_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Brain");
        let hosted_available = !self.cfg.ai.hosted_url.trim().is_empty();
        ui.label("Who does the thinking?");
        ui.radio_value(&mut self.cfg.ai.mode, "auto".to_string(), "Automatic: my key if I added one, otherwise the free tier");
        ui.radio_value(&mut self.cfg.ai.mode, "byok".to_string(), "My own NVIDIA key only");
        ui.add_enabled_ui(hosted_available, |ui| {
            ui.radio_value(&mut self.cfg.ai.mode, "hosted".to_string(), "Rustpaw cloud free tier (30 commands a day)");
        });
        if !hosted_available {
            ui.small("This build has no Rustpaw cloud address, so the free tier is off.");
        }
        ui.separator();
        ui.label(if self.has_key { "NVIDIA API key: saved in Windows Credential Manager." } else { "NVIDIA API key: not set. Get one free at build.nvidia.com." });
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.key_input).password(true).hint_text("nvapi-...").desired_width(260.0));
            if ui.button("Save key").clicked() && !self.key_input.trim().is_empty() {
                match brain::secrets::set_api_key(&self.key_input) {
                    Ok(()) => {
                        self.has_key = true;
                        self.key_input.clear();
                        crate::win::notify_running_reload();
                        self.status = "Key saved in the keychain.".into();
                    }
                    Err(e) => self.status = format!("Couldn't save the key: {e}"),
                }
            }
            if self.has_key && ui.button("Remove").clicked() {
                let _ = brain::secrets::set_api_key("");
                self.has_key = brain::secrets::api_key().is_some();
                crate::win::notify_running_reload();
                self.status = "Key removed.".into();
            }
        });
        ui.separator();
        let a = &mut self.cfg.ai;
        egui::Grid::new("models").num_columns(2).show(ui, |ui| {
            ui.label("Endpoint");
            ui.text_edit_singleline(&mut a.base_url);
            ui.end_row();
            ui.label("Fast model");
            ui.text_edit_singleline(&mut a.model_fast);
            ui.end_row();
            ui.label("Smart model");
            ui.text_edit_singleline(&mut a.model_smart);
            ui.end_row();
            ui.label("Vision model");
            ui.text_edit_singleline(&mut a.model_vision);
            ui.end_row();
        });
        ui.add(egui::Slider::new(&mut a.timeout_secs, 5..=60).text("seconds before giving up"));
        ui.checkbox(&mut a.stream, "Stream replies into the bubble");
        ui.horizontal(|ui| {
            ui.label("Screen vision:");
            for v in ["ask", "on", "off"] {
                ui.radio_value(&mut a.screen_vision, v.to_string(), v);
            }
        });
    }

    fn phone_tab(&mut self, ui: &mut egui::Ui) {
        let p = &mut self.cfg.phone;
        ui.heading("Android phone");
        ui.label("Rusty can control an Android phone over Wireless debugging (Android 11+, same Wi-Fi).");
        ui.checkbox(&mut p.enabled, "Phone commands");
        ui.checkbox(&mut p.allow_input, "Allow tapping and typing on the phone (asks every time)");
        egui::Grid::new("phone").num_columns(2).show(ui, |ui| {
            ui.label("adb.exe");
            ui.add(egui::TextEdit::singleline(&mut p.adb_path).hint_text("found automatically"));
            ui.end_row();
            ui.label("Phone address");
            ui.add(egui::TextEdit::singleline(&mut p.device).hint_text("set by /phone connect"));
            ui.end_row();
            ui.label("Phone name");
            ui.text_edit_singleline(&mut p.name);
            ui.end_row();
            ui.label("Photos go to");
            ui.text_edit_singleline(&mut p.photos_dir);
            ui.end_row();
        });
        let adb = brain::phone::find_adb(&p.adb_path);
        ui.label(match &adb {
            Some(a) => format!("adb: {}", a.display()),
            None => "adb not found: install Android SDK Platform-Tools.".into(),
        });
        ui.separator();
        ui.label("To pair: on the phone open Settings > Developer options > Wireless debugging > Pair device with pairing code, then type in Rusty's bar:");
        ui.code("/phone pair 192.168.1.7:37123 123456");
    }

    fn safety_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Confirmations");
        ui.label("Moving, renaming and creating files, and tapping, typing or copying files on the phone, always ask first. You can make these ask too:");
        for (tool, label) in SAFE_TOOLS {
            let mut on = self.cfg.safety.confirm.iter().any(|t| t == tool);
            if ui.checkbox(&mut on, *label).changed() {
                self.cfg.safety.confirm.retain(|t| t != tool);
                if on {
                    self.cfg.safety.confirm.push(tool.to_string());
                }
            }
        }
        ui.separator();
        ui.label("Rusty never deletes files, never runs shell commands, and only changes files inside your home folder. Every change is in the activity log (/audit) and can be undone (say \"undo\").");
    }

    fn privacy_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Privacy");
        ui.label("File search runs on this PC. Only your words and file names go to the model; a file's text is sent only when you ask for a summary.");
        ui.checkbox(&mut self.cfg.privacy.telemetry, "Send an anonymous daily heartbeat (version, crash-free sessions, success rate, RAM)");
        ui.checkbox(&mut self.cfg.privacy.crash_reports, "Send crash reports (the error and where it happened, no files)");
        ui.separator();
        if ui.button("Clear command history, activity log and stats").clicked() {
            self.status = if crate::win::notify_running_clear() { "History cleared.".into() } else { "Rusty isn't running; clear it from the tray next time.".into() };
        }
        if ui.button("Open the logs folder").clicked() {
            crate::win::open_in_editor(&brain::logs_dir());
        }
    }
}

impl eframe::App for SettingsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                for (t, label) in [(Tab::Rusty, "Rusty"), (Tab::Brain, "Brain"), (Tab::Phone, "Phone"), (Tab::Safety, "Safety"), (Tab::Privacy, "Privacy")] {
                    ui.selectable_value(&mut self.tab, t, label);
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().max_height(ui.available_height() - 44.0).show(ui, |ui| match self.tab {
                Tab::Rusty => self.rusty(ui),
                Tab::Brain => self.brain_tab(ui),
                Tab::Phone => self.phone_tab(ui),
                Tab::Safety => self.safety_tab(ui),
                Tab::Privacy => self.privacy_tab(ui),
            });
            ui.separator();
            ui.horizontal(|ui| {
                let dirty = self.dirty();
                if ui.add_enabled(dirty, egui::Button::new("Save")).clicked() {
                    self.save();
                }
                if ui.add_enabled(dirty, egui::Button::new("Revert")).clicked() {
                    self.cfg = self.saved.clone();
                    self.autostart = self.autostart_saved;
                    self.status.clear();
                }
                ui.label(&self.status);
            });
        });
    }
}
