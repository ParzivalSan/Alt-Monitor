#![windows_subsystem = "windows"]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use eframe::egui;
mod profiles;
mod hotkeys;
mod ccd;

use profiles::{Hotkey, ProfileStore, SavedDisplay};
use hotkeys::{HotkeyManager, HotkeyEvent};
use windows::core::PCWSTR;
use tray_icon::{menu::{Menu, MenuItem}, Icon, TrayIcon, TrayIconBuilder};
use tray_icon::menu::MenuEvent;
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplaySettingsW, DEVMODEW, DISPLAY_DEVICEW,
    DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_STATE_FLAGS, ENUM_CURRENT_SETTINGS,
    ChangeDisplaySettingsExW, CDS_NORESET, CDS_RESET, CDS_TEST, CDS_UPDATEREGISTRY,
    DM_DISPLAYFREQUENCY, DM_PELSWIDTH, DM_PELSHEIGHT, ENUM_DISPLAY_SETTINGS_MODE,
};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([900.0, 620.0])
            .with_icon(egui::IconData { rgba: include_bytes!("../assets/app-64.rgba").to_vec(), width: 16, height: 16 }),
        ..Default::default()
    };

    eframe::run_native(
        "CTRL+ALT+MONITOR",
        options,
        Box::new(|cc| Ok(Box::new(MonitorApp::new(cc)))),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DisplayMode {
    width: u32,
    height: u32,
    refresh_rate: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DisplayInfo {
    name: String,
    device: String,
    attached: bool,
    current_mode: Option<DisplayMode>,
}

struct MonitorApp {
    displays: Vec<DisplayInfo>,
    selected: usize,
    error: Option<String>,
    profiles: ProfileStore,
    profile_name: String,
    rename_profile_id: Option<u64>,
    rename_profile_name: String,
    profile_message: Option<String>,
    capture_hotkey: Option<u64>,
    _tray_icon: Option<TrayIcon>,
    tray_error: Option<String>,
    tray_show_id: tray_icon::menu::MenuId,
    tray_exit_id: tray_icon::menu::MenuId,
    exit_requested: bool,
    hotkey_manager: HotkeyManager,
    last_display_poll: std::time::Instant,
}

impl MonitorApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_cyberpunk_theme(&cc.egui_ctx);
        let (tray_icon, tray_show_id, tray_exit_id, tray_error) = create_tray_icon();
        let mut app = Self {
            displays: Vec::new(),
            selected: 0,
            error: None,
            profiles: ProfileStore::load(),
            profile_name: String::new(),
            rename_profile_id: None,
            rename_profile_name: String::new(),
            profile_message: None,
            capture_hotkey: None,
            _tray_icon: tray_icon,
            tray_error,
            tray_show_id,
            tray_exit_id,
            exit_requested: false,
            hotkey_manager: HotkeyManager::new(),
            last_display_poll: std::time::Instant::now(),
        };
        app.refresh();
        app.sync_hotkeys();
        app
    }

    fn refresh(&mut self) {
        match list_displays() {
            Ok(displays) => {
                self.displays = displays;
                if self.displays.is_empty() {
                    self.selected = 0;
                } else {
                    self.selected = self.selected.min(self.displays.len() - 1);
                }
                self.error = None;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn save_profiles(&mut self) {
        self.profile_message = Some(match self.profiles.save() { Ok(()) => "Perfiles guardados".to_owned(), Err(e) => format!("Error al guardar: {e}") });
    }

    fn sync_hotkeys(&mut self) {
        let bindings = self.profiles.profiles.iter().filter_map(|profile| {
            profile.hotkey.clone().map(|hotkey| (profile.id, hotkey))
        }).collect();
        self.hotkey_manager.update(bindings);
    }

    fn selected_display(&self) -> Option<&DisplayInfo> {
        self.displays.get(self.selected)
    }
}

impl eframe::App for MonitorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(event) = self.hotkey_manager.try_recv() {
            match event {
                HotkeyEvent::Pressed(profile_id) => {
                    if let Some(profile) = self.profiles.profiles.iter().find(|p| p.id == profile_id).cloned() {
                        let result = apply_profile(&profile);
                        if result.is_ok() { self.refresh(); }
                        self.profile_message = Some(match result {
                            Ok(()) => format!("Perfil «{}» aplicado mediante atajo.", profile.name),
                            Err(error) => format!("Error al aplicar el atajo: {error}"),
                        });
                    }
                }
                HotkeyEvent::RegistrationFailed(profile_id, error) => {
                    if let Some(profile) = self.profiles.profiles.iter().find(|p| p.id == profile_id) {
                        self.profile_message = Some(format!("No se pudo registrar el atajo de «{}»: {error}", profile.name));
                    }
                }
            }
        }
        // Detect hot-plug and topology changes without requiring the user to press Refresh.
        if self.last_display_poll.elapsed() >= std::time::Duration::from_secs(2) {
            self.refresh();
            self.last_display_poll = std::time::Instant::now();
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));

        // Capture the next non-modifier key while a profile shortcut is being configured.
        if let Some(profile_id) = self.capture_hotkey {
            let captured = ctx.input(|input| {
                input.events.iter().find_map(|event| match event {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => {
                        let key_name = format!("{key:?}");
                        let is_modifier = matches!(key_name.as_str(), "Tab" | "Shift" | "Control" | "Alt" | "Meta");
                        if is_modifier { return None; }
                        Some(Hotkey {
                            ctrl: modifiers.ctrl,
                            alt: modifiers.alt,
                            shift: modifiers.shift,
                            win: modifiers.mac_cmd,
                            key: key_name,
                        })
                    }
                    _ => None,
                })
            });
            if let Some(hotkey) = captured {
                if hotkey.key == "Escape" {
                    self.capture_hotkey = None;
                    self.profile_message = Some("Captura de atajo cancelada.".to_owned());
                } else if !hotkey.is_valid() {
                    self.profile_message = Some("Combinación no válida. Usa al menos un modificador.".to_owned());
                } else if self.profiles.profiles.iter().any(|p| p.id != profile_id && p.hotkey.as_ref() == Some(&hotkey)) {
                    self.profile_message = Some("Ese atajo ya está asignado a otro perfil.".to_owned());
                } else if let Some(profile) = self.profiles.profiles.iter_mut().find(|p| p.id == profile_id) {
                    profile.hotkey = Some(hotkey);
                    self.capture_hotkey = None;
                    self.save_profiles();
                    self.sync_hotkeys();
                }
            }
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.tray_show_id {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else if event.id == self.tray_exit_id {
                self.exit_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if ctx.input(|input| input.viewport().close_requested()) && !self.exit_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        egui::TopBottomPanel::top("top_bar")
            .exact_height(72.0)
            .frame(egui::Frame::new().fill(egui::Color32::from_rgb(7, 12, 27)).stroke(egui::Stroke::new(1.0, BORDER)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(22.0);
                    egui::Frame::new().fill(egui::Color32::from_rgb(8, 43, 58))
                        .stroke(egui::Stroke::new(1.5, CYAN)).corner_radius(egui::CornerRadius::same(7))
                        .inner_margin(egui::Margin::same(7)).show(ui, |ui| {
                            ui.label(egui::RichText::new("▣").size(25.0).strong().color(CYAN));
                        });
                    ui.add_space(13.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("CTRL+ALT+MONITOR").size(22.0).strong().color(TEXT));
                        ui.label(egui::RichText::new("DISPLAY CONFIGURATION").size(9.0).strong().color(MUTED));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(20.0);
                        if neon_button(ui, "↻  ACTUALIZAR", CYAN).clicked() { self.refresh(); }
                        ui.label(egui::RichText::new(format!("{} PANTALLA(S)", self.displays.len())).size(10.0).strong().color(TEXT));
                        status_pill(ui, "SISTEMA ACTIVO", GREEN);
                    });
                });
            });

        egui::SidePanel::left("navigation")
            .resizable(false)
            .exact_width(210.0)
            .frame(egui::Frame::new().fill(egui::Color32::from_rgb(8, 12, 29)))
            .show(ctx, |ui| {
                ui.add_space(24.0);
                ui.label(egui::RichText::new("PANEL DE CONTROL").size(10.0).strong().color(MUTED));
                ui.add_space(14.0);
                nav_item(ui, "▣", "Monitores", true);
                ui.add_space(18.0);
                egui::Frame::new().fill(SURFACE).stroke(egui::Stroke::new(1.0, BORDER))
                    .corner_radius(egui::CornerRadius::same(8)).inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("RESUMEN").size(9.0).strong().color(MUTED));
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(format!("{}", self.displays.len())).size(27.0).strong().color(CYAN));
                        ui.label(egui::RichText::new("pantallas activas").size(10.0).color(TEXT));
                        ui.add_space(10.0);
                        ui.label(egui::RichText::new(format!("{}", self.profiles.profiles.len())).size(20.0).strong().color(VIOLET));
                        ui.label(egui::RichText::new("perfiles guardados").size(10.0).color(TEXT));
                    });
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new("BUILD  0.1.0  //  PREVIEW").size(9.0).color(MUTED));
                    ui.label(egui::RichText::new("SYSTEM STATUS").size(10.0).color(MAGENTA));
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(egui::Color32::from_rgb(5, 8, 20)))
            .show(ctx, |ui| {
                ui.add_space(24.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Monitores").size(30.0).strong().color(TEXT));
                        ui.label(egui::RichText::new("Distribución, estado y perfiles de pantalla").size(13.0).color(MUTED));
                    });
                });
                ui.add_space(22.0);

                if let Some(error) = &self.error {
                    ui.colored_label(MAGENTA, format!("No se pudieron consultar las pantallas: {error}"));
                }
                if let Some(error) = &self.tray_error {
                    ui.colored_label(MAGENTA, format!("No se pudo iniciar el icono de bandeja: {error}"));
                }

                ui.columns(2, |columns| {
                    let left = &mut columns[0];
                    section_header(left, "TOPOLOGÍA DE PANTALLAS", CYAN);
                    cyber_panel(left, |ui| {
                        ui.set_min_height(270.0);
                        if self.displays.is_empty() {
                            ui.centered_and_justified(|ui| {
                                ui.label(egui::RichText::new("No se han detectado pantallas").color(MUTED).size(15.0));
                            });
                        } else {
                            let count = self.displays.len();
                            let available = ui.available_width();
                            let gap = 12.0;
                            let width = ((available - gap * (count.saturating_sub(1) as f32)) / count as f32).clamp(90.0, 260.0);
                            ui.vertical_centered(|ui| {
                                ui.add_space(45.0);
                                ui.horizontal_wrapped(|ui| {
                                    for (index, display) in self.displays.iter().enumerate() {
                                        let selected = index == self.selected;
                                        let color = if selected { CYAN } else { VIOLET };
                                        let mode = display.current_mode.as_ref();
                                        let resolution = mode.map(|m| format!("{} × {}", m.width, m.height)).unwrap_or_else(|| "Modo no disponible".to_owned());
                                        let refresh = mode.map(|m| format_refresh_rate(m.refresh_rate)).unwrap_or_else(|| "—".to_owned());
                                        let response = ui.allocate_ui_with_layout(
                                            egui::vec2(width, 145.0),
                                            egui::Layout::top_down(egui::Align::Center),
                                            |ui| {
                                                let frame = egui::Frame::new()
                                                    .fill(if selected { egui::Color32::from_rgb(9, 39, 54) } else { egui::Color32::from_rgb(20, 15, 42) })
                                                    .stroke(egui::Stroke::new(if selected { 2.0 } else { 1.0 }, color))
                                                    .corner_radius(egui::CornerRadius::same(8))
                                                    .inner_margin(10.0);
                                                frame.show(ui, |ui| {
                                                    ui.set_min_size(egui::vec2(width - 20.0, 125.0));
                                                    ui.label(egui::RichText::new(format!("MONITOR {}", index + 1)).size(11.0).strong().color(color));
                                                    ui.label(egui::RichText::new(&display.name).size(10.0).color(TEXT));
                                                    ui.add_space(8.0);
                                                    ui.label(egui::RichText::new("▱").size(30.0).color(color));
                                                    ui.label(egui::RichText::new(resolution).size(13.0).strong().color(egui::Color32::WHITE));
                                                    ui.label(egui::RichText::new(refresh).size(11.0).color(MUTED));
                                                });
                                            },
                                        ).response;
                                        if response.interact(egui::Sense::click()).clicked() {
                                            self.selected = index;
                                        }
                                        ui.add_space(gap);
                                    }
                                });
                            });
                        }
                    });

                    left.add_space(18.0);
                    section_header(left, "DISPOSITIVOS DETECTADOS", MAGENTA);
                    cyber_panel(left, |ui| {
                        if self.displays.is_empty() {
                            ui.label(egui::RichText::new("Esperando dispositivos…").color(MUTED));
                        }
                        for (index, display) in self.displays.iter().enumerate() {
                            let selected = index == self.selected;
                            let color = if selected { CYAN } else { TEXT };
                            let label = format!("{}   {}   ·   {}", index + 1, display.name, if display.attached { "ACTIVO" } else { "NO ACTIVO" });
                            if ui.selectable_label(selected, egui::RichText::new(label).color(color).size(12.0)).clicked() {
                                self.selected = index;
                            }
                        }
                    });

                    let right = &mut columns[1];
                    section_header(right, "CONFIGURACIÓN ACTUAL", MAGENTA);
                    cyber_panel(right, |ui| {
                        if let Some(display) = self.selected_display() {
                            ui.label(egui::RichText::new(&display.name).size(19.0).strong().color(egui::Color32::WHITE));
                            ui.label(egui::RichText::new(&display.device).size(11.0).color(MUTED));
                            ui.add_space(22.0);
                            detail_row(ui, "ESTADO", if display.attached { "Conectado al escritorio" } else { "Detectado, no conectado" });
                            if let Some(mode) = &display.current_mode {
                                detail_row(ui, "RESOLUCIÓN", &format!("{} × {}", mode.width, mode.height));
                                detail_row(ui, "FRECUENCIA", &format_refresh_rate(mode.refresh_rate));
                            } else {
                                detail_row(ui, "MODO ACTUAL", "No disponible");
                            }
                            ui.add_space(22.0);
                            ui.label(egui::RichText::new("Para restaurar una configuración, utiliza «Aplicar» en el perfil correspondiente.").size(11.0).color(MUTED));
                        } else {
                            ui.vertical_centered(|ui| {
                                ui.add_space(70.0);
                                ui.label(egui::RichText::new("SELECCIONA UN MONITOR").size(13.0).color(MUTED));
                            });
                        }
                    });

                    right.add_space(18.0);
                    section_header(right, "PERFILES", VIOLET);
                    cyber_panel(right, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Guardar configuración actual").size(12.0).strong().color(TEXT));
                        });
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.profile_name).hint_text("Nombre del perfil").desired_width(170.0));
                            if neon_button(ui, "＋ GUARDAR", CYAN).clicked() {
                                let name = self.profile_name.trim().to_owned();
                                let saved: Vec<SavedDisplay> = self.displays.iter().filter(|d| d.attached).filter_map(|d| d.current_mode.as_ref().map(|m| SavedDisplay {
                                    device: d.device.clone(), width: m.width, height: m.height, refresh_rate: m.refresh_rate,
                                })).collect();
                                if name.is_empty() || saved.is_empty() {
                                    self.profile_message = Some("Indica un nombre y asegúrate de tener monitores activos".to_owned());
                                } else {
                                    match ccd::capture() {
                                        Ok(snapshot) => {
                                            self.profiles.add(name, saved, Some(snapshot));
                                            self.profile_name.clear();
                                            self.save_profiles();
                                        }
                                        Err(error) => {
                                            self.profile_message = Some(format!("No se pudo capturar la topología completa de Windows: {error}"));
                                        }
                                    }
                                }
                            }
                        });
                        ui.add_space(10.0);
                        let mut delete_id = None;
                        let mut apply_id = None;
                        for profile in &self.profiles.profiles {
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new(&profile.name).strong().color(TEXT));
                                    let shortcut = profile.hotkey.as_ref().map(Hotkey::label).unwrap_or_else(|| "Sin atajo".into());
                                    ui.label(egui::RichText::new(format!("{} pantalla(s) · {shortcut}", profile.displays.len())).size(10.0).color(MUTED));
                                    for saved in &profile.displays {
                                        let monitor_name = self.displays.iter()
                                            .find(|display| display.device.eq_ignore_ascii_case(&saved.device))
                                            .map(|display| display.name.as_str())
                                            .unwrap_or(saved.device.as_str());
                                        ui.label(egui::RichText::new(format!(
                                            "{}: {} × {} @ {} Hz",
                                            monitor_name, saved.width, saved.height, saved.refresh_rate
                                        )).size(9.0).color(MUTED));
                                    }
                                });
                                if ui.small_button("Aplicar").clicked() { apply_id = Some(profile.id); }
                                if ui.small_button("Atajo").clicked() { self.capture_hotkey = Some(profile.id); }
                                if ui.small_button("Renombrar").clicked() { self.rename_profile_id = Some(profile.id); self.rename_profile_name = profile.name.clone(); }
                                if ui.small_button("×").clicked() { delete_id = Some(profile.id); }
                            });
                            if self.capture_hotkey == Some(profile.id) {
                                ui.colored_label(CYAN, "Pulsa la combinación (Esc para cancelar)…");
                            }
                        }
                        if let Some(id) = apply_id {
                            if let Some(profile) = self.profiles.profiles.iter().find(|p| p.id == id).cloned() {
                                let result = apply_profile(&profile);
                                if result.is_ok() {
                                    self.refresh();
                                }
                                self.profile_message = Some(match result {
                                    Ok(()) => format!("Perfil «{}» aplicado.", profile.name),
                                    Err(error) => format!("No se pudo aplicar el perfil: {error}"),
                                });
                            }
                        }
                        if let Some(id) = delete_id {
                            self.profiles.profiles.retain(|p| p.id != id);
                            self.save_profiles();
                            self.sync_hotkeys();
                        }
                        if let Some(id) = self.rename_profile_id {
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut self.rename_profile_name).hint_text("Nuevo nombre").desired_width(170.0));
                                if ui.small_button("Guardar nombre").clicked() {
                                    let name = self.rename_profile_name.trim().to_owned();
                                    if !name.is_empty() {
                                        if let Some(profile) = self.profiles.profiles.iter_mut().find(|p| p.id == id) {
                                            profile.name = name;
                                        }
                                        self.rename_profile_id = None;
                                        self.save_profiles();
                                    } else {
                                        self.profile_message = Some("El nombre no puede estar vacío.".to_owned());
                                    }
                                }
                                if ui.small_button("Cancelar").clicked() {
                                    self.rename_profile_id = None;
                                }
                            });
                        }
                        if let Some(message) = &self.profile_message {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(message).size(10.0).color(CYAN));
                        }
                        if self.profiles.profiles.is_empty() {
                            ui.label(egui::RichText::new("Todavía no hay perfiles guardados.").size(11.0).color(MUTED));
                        }
                    });
                });
                ui.add_space(12.0);
                ui.label(egui::RichText::new("CTRL+ALT+MONITOR  /  LOCAL DISPLAY TELEMETRY").size(9.0).color(MUTED));
            });
    }
}

fn create_tray_icon() -> (Option<TrayIcon>, tray_icon::menu::MenuId, tray_icon::menu::MenuId, Option<String>) {
    let menu = Menu::new();
    let show = MenuItem::new("Abrir CTRL+ALT+MONITOR", true, None);
    let exit = MenuItem::new("Salir", true, None);
    let show_id = show.id().clone();
    let exit_id = exit.id().clone();
    let _ = menu.append(&show);
    let _ = menu.append(&exit);

    // tray-16.rgba currently contains 16x18 pixels (not 16x16).
    // The old dimensions made Icon::from_rgba fail silently, so Windows never
    // received a notification-area icon.
    let pixels = include_bytes!("../assets/tray-16.rgba").to_vec();
    let result = Icon::from_rgba(pixels, 16, 18)
        .map_err(|error| format!("Icono RGBA inválido: {error}"))
        .and_then(|icon| {
            TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("CTRL+ALT+MONITOR")
                .with_icon(icon)
                .build()
                .map_err(|error| format!("Windows rechazó el icono de bandeja: {error}"))
        });
    match result {
        Ok(tray) => (Some(tray), show_id, exit_id, None),
        Err(error) => (None, show_id, exit_id, Some(error)),
    }
}

const BORDER: egui::Color32 = egui::Color32::from_rgb(34, 48, 73);
const SURFACE: egui::Color32 = egui::Color32::from_rgb(12, 19, 38);
const CYAN: egui::Color32 = egui::Color32::from_rgb(0, 235, 245);
const MAGENTA: egui::Color32 = egui::Color32::from_rgb(255, 45, 190);
const VIOLET: egui::Color32 = egui::Color32::from_rgb(165, 105, 255);
const GREEN: egui::Color32 = egui::Color32::from_rgb(55, 225, 145);
const TEXT: egui::Color32 = egui::Color32::from_rgb(225, 235, 250);
const MUTED: egui::Color32 = egui::Color32::from_rgb(130, 150, 180);

fn apply_cyberpunk_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = egui::Color32::from_rgb(5, 8, 20);
    visuals.window_fill = egui::Color32::from_rgb(10, 14, 32);
    visuals.extreme_bg_color = egui::Color32::from_rgb(3, 5, 15);
    visuals.faint_bg_color = egui::Color32::from_rgb(13, 19, 40);
    visuals.selection.bg_fill = egui::Color32::from_rgb(0, 75, 88);
    visuals.selection.stroke = egui::Stroke::new(1.0, CYAN);
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(15, 23, 43);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(18, 48, 65);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, CYAN);
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(0, 65, 78);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, CYAN);
    visuals.window_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(45, 65, 105));
    ctx.set_visuals(visuals);
}

fn status_pill(ui: &mut egui::Ui, label: &str, color: egui::Color32) {
    egui::Frame::new().fill(egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 22))
        .stroke(egui::Stroke::new(1.0, color)).corner_radius(egui::CornerRadius::same(20))
        .inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
            ui.label(egui::RichText::new(label).size(9.0).strong().color(color));
        });
}

fn section_header(ui: &mut egui::Ui, title: &str, color: egui::Color32) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("▰").color(color).size(12.0));
        ui.label(egui::RichText::new(title).size(10.0).strong().color(color));
    });
    ui.add_space(8.0);
}

fn cyber_panel(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(egui::Stroke::new(1.0, BORDER))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(22))
        .show(ui, add_contents);
}

fn detail_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(10.0).strong().color(VIOLET));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(value).size(12.0).color(TEXT));
        });
    });
    ui.add_space(12.0);
}

fn profile_chip(ui: &mut egui::Ui, label: &str) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(17, 21, 43))
        .stroke(egui::Stroke::new(1.0, VIOLET))
        .corner_radius(egui::CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(label).size(10.0).color(TEXT));
        });
}

fn nav_item(ui: &mut egui::Ui, icon: &str, label: &str, active: bool) {
    let color = if active { CYAN } else { MUTED };
    let frame = if active { egui::Color32::from_rgb(10, 42, 55) } else { egui::Color32::TRANSPARENT };
    egui::Frame::new()
        .fill(frame)
        .corner_radius(egui::CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(10, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(icon).size(17.0).color(color));
                ui.label(egui::RichText::new(label).size(13.0).color(if active { TEXT } else { MUTED }));
            });
        });
    ui.add_space(4.0);
}

fn neon_button(ui: &mut egui::Ui, label: &str, color: egui::Color32) -> egui::Response {
    ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.bg_fill = egui::Color32::from_rgb(8, 32, 45);
        ui.visuals_mut().widgets.inactive.fg_stroke = egui::Stroke::new(1.0, color);
        ui.visuals_mut().widgets.hovered.bg_fill = egui::Color32::from_rgb(12, 55, 70);
        ui.visuals_mut().widgets.hovered.fg_stroke = egui::Stroke::new(1.0, color);
        ui.add(egui::Button::new(egui::RichText::new(label).strong().color(color)).stroke(egui::Stroke::new(1.0, color)))
    }).inner
}

fn list_displays() -> windows::core::Result<Vec<DisplayInfo>> {
    let mut displays = Vec::new();
    let ccd_names = ccd::monitor_friendly_names();
    let mut index = 0;

    loop {
        let mut device = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };

        // Enumerate display adapters. Windows also returns disconnected connector
        // targets; only devices attached to the desktop and exposing a current mode
        // are useful as active monitors in this application.
        let found = unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut device, 0) };
        if !found.as_bool() {
            break;
        }

        let attached =
            (device.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) != DISPLAY_DEVICE_STATE_FLAGS(0);
        if attached {
            let current_mode = current_display_mode(&device.DeviceName);
            if let Some(current_mode) = current_mode {
                let device_id = wide_to_string(&device.DeviceName);
                let name = ccd_names.get(&device_id.to_ascii_uppercase())
                    .filter(|value| !value.trim().is_empty())
                    .cloned()
                    .or_else(|| monitor_friendly_name(&device.DeviceName)
                        .filter(|value| !value.trim().is_empty()))
                    .unwrap_or_else(|| {
                        let adapter_name = wide_to_string(&device.DeviceString);
                        if adapter_name.trim().is_empty() { device_id.clone() } else { adapter_name }
                    });
                displays.push(DisplayInfo {
                    name,
                    device: device_id,
                    attached: true,
                    current_mode: Some(current_mode),
                });
            }
        }
        index += 1;
    }

    Ok(displays)
}

fn monitor_friendly_name(adapter_name: &[u16; 32]) -> Option<String> {
    let mut index = 0;
    loop {
        let mut monitor = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // Enumerate the physical monitor attached to this display adapter.
        let found = unsafe {
            EnumDisplayDevicesW(PCWSTR(adapter_name.as_ptr()), index, &mut monitor, 1)
        };
        if !found.as_bool() {
            return None;
        }
        let name = wide_to_string(&monitor.DeviceString);
        if !name.trim().is_empty()
            && (monitor.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) != DISPLAY_DEVICE_STATE_FLAGS(0)
        {
            return Some(name);
        }
        index += 1;
    }
}

fn current_display_mode(device_name: &[u16; 32]) -> Option<DisplayMode> {
    let mut mode = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };

    // SAFETY: device_name is a null-terminated DISPLAY_DEVICEW name and mode is writable.
    let found = unsafe {
        EnumDisplaySettingsW(PCWSTR(device_name.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode)
    };

    if !found.as_bool() {
        return None;
    }

    Some(DisplayMode {
        width: mode.dmPelsWidth,
        height: mode.dmPelsHeight,
        refresh_rate: mode.dmDisplayFrequency,
    })
}


fn apply_profile(profile: &profiles::DisplayProfile) -> Result<(), String> {
    // New profiles restore the complete Windows CCD path/mode graph. Legacy profiles
    // without a CCD snapshot continue using the previous resolution-only mechanism.
    if let Some(snapshot) = &profile.ccd {
        ccd::apply(snapshot)?;

        // SetDisplayConfig returns when the topology request is accepted, but some
        // display drivers/monitors need a short settling period before GDI enumeration
        // reflects the new desktop. Poll for the expected active-display count instead
        // of sleeping a fixed duration on every switch.
        let expected = profile.displays.len();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        let mut actual = Vec::new();
        loop {
            actual = list_displays().map_err(|error| format!("No se pudo verificar la topología restaurada: {error}"))?;
            if actual.len() == expected {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!("Windows aceptó el perfil, pero tras 6 segundos siguen activos {} monitor(es); se esperaban {}.", actual.len(), expected));
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    }
    if profile.displays.is_empty() {
        return Err("El perfil no contiene pantallas.".to_owned());
    }

    // Validate that every saved target is still connected before staging changes.
    let connected = list_displays().map_err(|error| format!("No se pudieron consultar las pantallas: {error}"))?;
    for saved in &profile.displays {
        if !connected.iter().any(|display| display.device.eq_ignore_ascii_case(&saved.device)) {
            return Err(format!("La pantalla {} del perfil no está conectada. Conecta la pantalla y vuelve a intentarlo.", saved.device));
        }
    }

    // Validate all modes first so an unsupported target cannot leave a partial profile.
    for display in &profile.displays {
        let wide: Vec<u16> = display.device.encode_utf16().chain(std::iter::once(0)).collect();
        let mut mode = find_compatible_mode(&wide, display)?;
        let result = unsafe {
            ChangeDisplaySettingsExW(PCWSTR(wide.as_ptr()), Some(&mut mode), None, CDS_TEST, None)
        };
        if result.0 != 0 {
            return Err(format!("Windows no pudo validar la configuración de {} ({}). Prueba a guardar de nuevo el perfil con la configuración actual.", display.device, display_change_error(result.0)));
        }
    }

    for display in &profile.displays {
        let wide: Vec<u16> = display.device.encode_utf16().chain(std::iter::once(0)).collect();
        let mut mode = find_compatible_mode(&wide, display)?;
        let result = unsafe {
            ChangeDisplaySettingsExW(
                PCWSTR(wide.as_ptr()),
                Some(&mut mode),
                None,
                CDS_UPDATEREGISTRY | CDS_NORESET,
                None,
            )
        };
        if result.0 != 0 {
            return Err(format!("Windows rechazó el cambio de {} ({}).", display.device, display_change_error(result.0)));
        }
    }

    let result = unsafe {
        ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_RESET, None)
    };
    if result.0 != 0 {
        return Err(format!("Windows no pudo activar el perfil ({}).", display_change_error(result.0)));
    }

    // Do not report success until Windows reports the requested mode on every display.
    let actual = list_displays().map_err(|error| format!("Windows aceptó el cambio, pero no se pudo verificar el resultado: {error}"))?;
    let mut mismatches = Vec::new();
    for saved in &profile.displays {
        let Some(display) = actual.iter().find(|display| display.device.eq_ignore_ascii_case(&saved.device)) else {
            mismatches.push(format!("{}: no detectado tras aplicar", saved.device));
            continue;
        };
        let Some(mode) = &display.current_mode else {
            mismatches.push(format!("{}: modo actual no disponible", display.name));
            continue;
        };
        if mode.width != saved.width || mode.height != saved.height || mode.refresh_rate.abs_diff(saved.refresh_rate) > 1 {
            mismatches.push(format!(
                "{}: solicitado {} × {} @ {} Hz, actual {} × {} @ {} Hz",
                display.name, saved.width, saved.height, saved.refresh_rate,
                mode.width, mode.height, mode.refresh_rate
            ));
        }
    }
    if !mismatches.is_empty() {
        return Err(format!("Windows no ha aplicado completamente el perfil: {}", mismatches.join("; ")));
    }
    Ok(())
}

fn find_compatible_mode(device_name: &[u16], saved: &SavedDisplay) -> Result<DEVMODEW, String> {
    let mut index = 0;
    let mut best: Option<(u32, DEVMODEW)> = None;
    loop {
        let mut candidate = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let found = unsafe {
            EnumDisplaySettingsW(PCWSTR(device_name.as_ptr()), ENUM_DISPLAY_SETTINGS_MODE(index as u32), &mut candidate)
        };
        if !found.as_bool() {
            break;
        }
        if candidate.dmPelsWidth == saved.width && candidate.dmPelsHeight == saved.height {
            let distance = candidate.dmDisplayFrequency.abs_diff(saved.refresh_rate);
            if best.as_ref().is_none_or(|(best_distance, _)| distance < *best_distance) {
                best = Some((distance, candidate));
            }
            if distance == 0 { break; }
        }
        index += 1;
    }

    let (_, mut mode) = best.ok_or_else(|| format!(
        "La resolución {} × {} ya no está disponible en {}.",
        saved.width, saved.height, saved.device
    ))?;
    mode.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
    Ok(mode)
}

fn display_change_error(code: i32) -> &'static str {
    match code {
        -1 => "fallo del controlador (DISP_CHANGE_FAILED)",
        -2 => "reinicio de Windows necesario",
        -3 => "parámetros inválidos",
        -4 => "modo no compatible",
        -5 => "modo no compatible con el controlador",
        -6 => "configuración no compatible",
        _ => "error de configuración de pantalla",
    }
}

fn format_refresh_rate(rate: u32) -> String {
    if rate <= 1 { "Unknown".to_owned() } else { format!("{rate} Hz") }
}

fn wide_to_string(value: &[u16]) -> String {
    let end = value.iter().position(|character| *character == 0).unwrap_or(value.len());
    OsString::from_wide(&value[..end]).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_string_stops_at_null_terminator() {
        assert_eq!(wide_to_string(&[65, 66, 0, 67]), "AB");
    }

    #[test]
    fn empty_wide_string_is_empty() {
        assert_eq!(wide_to_string(&[0]), "");
    }

    #[test]
    fn refresh_rate_is_formatted_or_unknown() {
        assert_eq!(format_refresh_rate(60), "60 Hz");
        assert_eq!(format_refresh_rate(1), "Unknown");
        assert_eq!(format_refresh_rate(0), "Unknown");
    }
}
