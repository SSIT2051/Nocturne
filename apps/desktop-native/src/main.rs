//! Nocturne, native desktop client.
//!
//! One Rust binary per platform. The window is drawn by egui on top of the
//! platform's GL context, so there is no browser engine anywhere in the
//! process: the same core the relays run lives a few frames away from the
//! pixels.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;
use egui::{Color32, RichText};
use nocturne_native::engine::{Engine, Shared};
use nocturne_native::profile::{self, Profile};
use nocturne_tunnel::ClientPolicy;

const BASE950: Color32 = Color32::from_rgb(0x08, 0x08, 0x0A);
const BASE900: Color32 = Color32::from_rgb(0x0C, 0x0C, 0x0F);
const BASE850: Color32 = Color32::from_rgb(0x11, 0x11, 0x15);
const BASE800: Color32 = Color32::from_rgb(0x17, 0x17, 0x1C);
const FG: Color32 = Color32::from_rgb(0xE9, 0xE9, 0xEE);
const MUTED: Color32 = Color32::from_rgb(0x9A, 0x9A, 0xA6);
const ACCENT: Color32 = Color32::from_rgb(0x4F, 0x86, 0xF7);
const POSITIVE: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
const WARNING: Color32 = Color32::from_rgb(0xF5, 0xB7, 0x59);
const LINE: Color32 = Color32::from_rgb(0x22, 0x22, 0x28);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Vpn,
    Earn,
    Settings,
}

struct App {
    profile: Profile,
    engine: Engine,
    shared: Arc<Mutex<Shared>>,
    page: Page,
    step: u8,
    phrase_draft: String,
    restore: bool,
    restore_text: String,
    name_draft: String,
    wants_crypto: Option<bool>,
    node_draft: String,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let profile = Profile::load();
        style(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, profile.dark);
        let engine = Engine::new();
        let shared = engine.shared();
        let node_draft = profile.node_url.clone();
        let mut app = Self {
            phrase_draft: if profile.phrase.is_empty() {
                profile::new_phrase()
            } else {
                profile.phrase.clone()
            },
            name_draft: profile.display_name.clone(),
            profile,
            engine,
            shared,
            page: Page::Vpn,
            step: 0,
            restore: false,
            restore_text: String::new(),
            wants_crypto: None,
            node_draft,
        };
        if app.profile.onboarded && app.profile.connect_on_launch {
            app.connect();
        }
        if app.profile.onboarded && app.profile.relay_when_idle {
            app.host();
        }
        app
    }

    fn policy(&self) -> ClientPolicy {
        ClientPolicy {
            bypass: self
                .profile
                .bypass
                .split(',')
                .map(|entry| entry.trim().to_string())
                .filter(|entry| !entry.is_empty())
                .collect(),
            block_ipv6: self.profile.block_ipv6,
        }
    }

    fn connect(&mut self) {
        let policy = self.policy();
        self.engine.connect(
            self.profile.phrase.clone(),
            self.profile.display_name.clone(),
            self.profile.node_url.clone(),
            policy,
        );
    }

    fn host(&mut self) {
        self.engine.start_hosting(
            self.profile.phrase.clone(),
            self.profile.display_name.clone(),
            self.profile.node_url.clone(),
            self.profile.relay_port,
            self.profile.price_per_mb,
        );
    }

    fn state(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap()
    }
}

fn style(ctx: &egui::Context) {
    apply_theme(ctx, true);
}

fn apply_theme(ctx: &egui::Context, dark: bool) {
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = BASE950;
    visuals.window_fill = BASE850;
    visuals.extreme_bg_color = BASE800;
    visuals.override_text_color = Some(FG);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, LINE);
    visuals.widgets.inactive.bg_fill = BASE800;
    visuals.widgets.inactive.weak_bg_fill = BASE800;
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x24, 0x24, 0x2B);
    visuals.widgets.active.bg_fill = Color32::from_rgb(0x2C, 0x2C, 0x34);
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0x4F, 0x86, 0xF7, 70);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, ACCENT);
    ctx.set_visuals(visuals);

    let mut fonts = egui::FontDefinitions::default();
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default();
    ctx.set_fonts(fonts);
}

fn panel(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(BASE850)
        .rounding(egui::Rounding::same(14.0))
        .inner_margin(egui::Margin::same(18.0))
        .stroke(egui::Stroke::new(1.0_f32, LINE))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    ui.add_space(12.0);
}

fn eyebrow(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(10.0)
            .color(Color32::from_rgb(0x6E, 0x6E, 0x7A)),
    );
}

fn mono(text: &str, size: f32) -> RichText {
    RichText::new(text).monospace().size(size)
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(500));

        if !self.profile.onboarded {
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::none()
                        .fill(BASE950)
                        .inner_margin(egui::Margin::same(28.0)),
                )
                .show(ctx, |ui| {
                    let width = 560.0_f32;
                    let pad = ((ui.available_width() - width) / 2.0).max(0.0);
                    ui.horizontal(|ui| {
                        ui.add_space(pad);
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui.add_space(40.0);
                            self.onboarding(ui);
                        });
                    });
                });
            return;
        }

        egui::SidePanel::left("nav")
            .resizable(false)
            .exact_width(220.0)
            .frame(
                egui::Frame::none()
                    .fill(BASE900)
                    .inner_margin(egui::Margin::symmetric(14.0, 18.0)),
            )
            .show(ctx, |ui| self.sidebar(ui));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BASE950)
                    .inner_margin(egui::Margin::same(24.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| match self.page {
                    Page::Vpn => self.vpn_page(ui),
                    Page::Earn => self.earn_page(ui),
                    Page::Settings => self.settings_page(ui),
                });
            });
    }
}

impl App {
    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(0x4F, 0x86, 0xF7, 40))
                .rounding(egui::Rounding::same(9.0))
                .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                .show(ui, |ui| {
                    ui.label(RichText::new("N").size(13.0).strong().color(ACCENT));
                });
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("NOCTURNE").size(13.0).strong().color(FG));
                ui.label(
                    RichText::new("PRIVATE RELAY NET")
                        .size(8.0)
                        .color(Color32::from_rgb(0x6E, 0x6E, 0x7A)),
                );
            });
        });
        ui.add_space(22.0);

        nav(ui, &mut self.page, Page::Vpn, "VPN");
        if self.profile.wants_crypto {
            nav(ui, &mut self.page, Page::Earn, "Earn");
        }
        nav(ui, &mut self.page, Page::Settings, "Settings");

        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            let state = self.state();
            let (label, tone) = if state.tunnel.is_some() {
                ("protected", POSITIVE)
            } else {
                ("unprotected", WARNING)
            };
            ui.label(RichText::new(label).size(11.0).color(tone));
            if let Some(address) = &state.address {
                let short = format!("{}…{}", &address[..9], &address[address.len() - 4..]);
                ui.label(mono(&short, 10.0).color(Color32::from_rgb(0x6E, 0x6E, 0x7A)));
            }
            ui.label(
                RichText::new("TUNNEL")
                    .size(9.0)
                    .color(Color32::from_rgb(0x55, 0x55, 0x60)),
            );
        });
    }

    fn onboarding(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        ui.label(RichText::new("NOCTURNE").size(12.0).strong().color(ACCENT));
        ui.add_space(24.0);

        match self.step {
            0 => {
                ui.label(RichText::new("Private internet,").size(30.0).strong());
                ui.label(RichText::new("paid in NOCT.").size(30.0).strong());
                ui.add_space(10.0);
                ui.label(
                    RichText::new(
                        "One click seals your traffic and sends it through a volunteer relay. \
                         No account, no logs, no company in the middle.",
                    )
                    .size(14.0)
                    .color(MUTED),
                );
                ui.add_space(18.0);
                panel(ui, |ui| {
                    ui.label(
                        RichText::new("Free, open source, and yours")
                            .size(12.0)
                            .strong(),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "No account, no telemetry, no subscription. The source is \
                             published, so you can read what runs and rebuild it. Relays \
                             are volunteers; the ledger only moves value between people \
                             who chose to earn it.",
                        )
                        .size(12.0)
                        .color(MUTED),
                    );
                });
                ui.add_space(18.0);
                if primary(ui, "Get started").clicked() {
                    self.step = 1;
                }
                ui.add_space(8.0);
                if ui.link("I already have a phrase").clicked() {
                    self.restore = true;
                    self.step = 1;
                }
            }
            1 => {
                ui.label(RichText::new("Do you want to earn?").size(28.0).strong());
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "Relays are paid for the bytes they carry. This machine can serve \
                         peers while you are not using the tunnel.",
                    )
                    .size(14.0)
                    .color(MUTED),
                );
                ui.add_space(20.0);
                if choice(
                    ui,
                    "Yes, let me earn NOCT",
                    "Serve peers while idle and collect receipts.",
                    true,
                )
                .clicked()
                {
                    self.wants_crypto = Some(true);
                    self.step = 2;
                }
                ui.add_space(10.0);
                if choice(
                    ui,
                    "No, just the VPN",
                    "Connect only. You can turn this on later.",
                    false,
                )
                .clicked()
                {
                    self.wants_crypto = Some(false);
                    self.step = 2;
                }
            }
            2 => {
                ui.label(RichText::new("Save your phrase").size(28.0).strong());
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "These twelve words are this machine's identity. Anyone who has them \
                         can sign as you. Nothing is stored on a server.",
                    )
                    .size(14.0)
                    .color(MUTED),
                );
                ui.add_space(16.0);
                if self.restore {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.restore_text)
                            .desired_rows(3)
                            .desired_width(520.0)
                            .hint_text("twelve words, in order"),
                    );
                } else {
                    egui::Frame::none()
                        .fill(BASE850)
                        .rounding(egui::Rounding::same(12.0))
                        .inner_margin(egui::Margin::same(16.0))
                        .stroke(egui::Stroke::new(1.0_f32, LINE))
                        .show(ui, |ui| {
                            egui::Grid::new("phrase")
                                .num_columns(3)
                                .spacing([24.0, 6.0])
                                .show(ui, |ui| {
                                    for (index, word) in self.phrase_draft.split(' ').enumerate() {
                                        ui.label(mono(&format!("{}. {word}", index + 1), 13.0));
                                        if (index + 1) % 3 == 0 {
                                            ui.end_row();
                                        }
                                    }
                                });
                        });
                }
                ui.add_space(18.0);
                let ready = !self.restore || self.restore_text.split_whitespace().count() >= 12;
                if primary(ui, "Continue").clicked() && ready {
                    if self.restore {
                        self.phrase_draft = self.restore_text.trim().to_string();
                    }
                    self.step = 3;
                }
            }
            _ => {
                ui.label(
                    RichText::new("What should we call you?")
                        .size(28.0)
                        .strong(),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Only used on this device. You can leave it blank.")
                        .size(14.0)
                        .color(MUTED),
                );
                ui.add_space(16.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.name_draft)
                        .desired_width(320.0)
                        .hint_text("traveller"),
                );
                ui.add_space(20.0);
                if primary(ui, "Enter Nocturne").clicked() {
                    self.profile.onboarded = true;
                    self.profile.wants_crypto = self.wants_crypto.unwrap_or(false);
                    self.profile.display_name = self.name_draft.trim().to_string();
                    self.profile.phrase = self.phrase_draft.trim().to_string();
                    let _ = self.profile.save();
                    if self.profile.connect_on_launch {
                        self.connect();
                    }
                    if self.profile.relay_when_idle {
                        self.host();
                    }
                }
            }
        }
    }

    fn vpn_page(&mut self, ui: &mut egui::Ui) {
        let (connected, relay, socks, sessions, bytes, error, status) = {
            let state = self.state();
            (
                state.tunnel.is_some(),
                state.tunnel.as_ref().map(|t| t.relay.clone()),
                state.tunnel.as_ref().map(|t| t.socks.clone()),
                state.tunnel.as_ref().map(|t| t.sessions).unwrap_or(0),
                state.tunnel.as_ref().map(|t| t.bytes).unwrap_or(0),
                state.error.clone(),
                state.status.clone(),
            )
        };

        panel(ui, |ui| {
            ui.horizontal(|ui| {
                dot(
                    ui,
                    connected,
                    if connected {
                        "protected"
                    } else {
                        "unprotected"
                    },
                );
                if self.profile.relay_when_idle {
                    ui.add_space(6.0);
                    dot(ui, true, "serving peers");
                }
            });
            ui.add_space(12.0);
            ui.label(
                RichText::new(if connected {
                    "You are private."
                } else {
                    "Your connection is exposed."
                })
                .size(28.0)
                .strong(),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(if connected {
                    "Every packet leaves sealed, through a relay that only sees ciphertext \
                     and byte counts."
                } else {
                    "Point your browser or system proxy at the local front end and every \
                     request travels through a volunteer relay."
                })
                .size(13.0)
                .color(MUTED),
            );
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                let label = if connected { "Disconnect" } else { "Connect" };
                if primary(ui, label).clicked() {
                    if connected {
                        self.engine.disconnect();
                    } else {
                        self.connect();
                    }
                }
                ui.add_space(12.0);
                if let Some(socks) = &socks {
                    ui.label(RichText::new("SOCKS5").size(11.0).color(MUTED));
                    ui.label(mono(socks, 12.0));
                }
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(if connected {
                    status.clone()
                } else {
                    "One click. No account.".to_string()
                })
                .size(11.0)
                .color(MUTED),
            );
            if let Some(error) = error {
                ui.add_space(10.0);
                ui.label(
                    RichText::new(error)
                        .size(12.0)
                        .color(Color32::from_rgb(0xFF, 0x6B, 0x6B)),
                );
            }
        });

        panel(ui, |ui| {
            eyebrow(ui, "This session");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                stat(ui, "relay", relay.as_deref().unwrap_or("—"));
                stat(ui, "sessions", &sessions.to_string());
                stat(ui, "forwarded", &human_bytes(bytes));
            });
        });

        panel(ui, |ui| {
            eyebrow(ui, "Quick controls");
            ui.add_space(6.0);
            let mut connect_on_launch = self.profile.connect_on_launch;
            if ui
                .checkbox(&mut connect_on_launch, "Connect on launch")
                .changed()
            {
                self.profile.connect_on_launch = connect_on_launch;
                let _ = self.profile.save();
            }
            let mut idle = self.profile.relay_when_idle;
            if ui
                .checkbox(&mut idle, "Serve peers while disconnected")
                .changed()
            {
                self.profile.relay_when_idle = idle;
                if idle {
                    self.host();
                } else {
                    self.engine.stop_hosting();
                }
                let _ = self.profile.save();
            }
        });

        panel(ui, |ui| {
            eyebrow(ui, "Exit relays");
            ui.add_space(8.0);
            let state = self.state();
            if state.relays.is_empty() {
                ui.label(
                    RichText::new("No relays cached yet. Refresh from Settings.")
                        .size(12.0)
                        .color(MUTED),
                );
            } else {
                for relay in state.relays.iter().take(5) {
                    ui.horizontal(|ui| {
                        ui.label(mono(&relay.endpoint, 12.0));
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!(
                                "{} Mbps · {} per MiB",
                                relay.capacity_mbps, relay.price_per_mb
                            ))
                            .size(11.0)
                            .color(MUTED),
                        );
                    });
                }
            }
        });
    }

    fn earn_page(&mut self, ui: &mut egui::Ui) {
        let (hosted, addr) = {
            let state = self.state();
            (state.hosted, state.host_addr.clone())
        };

        panel(ui, |ui| {
            eyebrow(ui, "Relay earnings");
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!("{} NOCT", hosted.map(|h| h.earned).unwrap_or(0)))
                    .size(34.0)
                    .strong()
                    .monospace(),
            );
            ui.label(
                RichText::new("Smallest unit, this session. Receipts are signed by both sides.")
                    .size(12.0)
                    .color(MUTED),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                stat(
                    ui,
                    "sessions",
                    &hosted.map(|h| h.sessions).unwrap_or(0).to_string(),
                );
                stat(
                    ui,
                    "forwarded",
                    &human_bytes(hosted.map(|h| h.bytes).unwrap_or(0)),
                );
                stat(ui, "listening", addr.as_deref().unwrap_or("—"));
            });
        });

        panel(ui, |ui| {
            eyebrow(ui, "Share bandwidth");
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "While the tunnel is down this machine accepts peer sessions, forwards \
                     them, and keeps the signed receipts the chain settles.",
                )
                .size(12.0)
                .color(MUTED),
            );
            ui.add_space(8.0);
            let mut idle = self.profile.relay_when_idle;
            if ui
                .checkbox(&mut idle, "Serve peers while disconnected")
                .changed()
            {
                self.profile.relay_when_idle = idle;
                if idle {
                    self.host();
                } else {
                    self.engine.stop_hosting();
                }
                let _ = self.profile.save();
            }
            let mut price = self.profile.price_per_mb;
            ui.add(egui::Slider::new(&mut price, 100..=10_000).text("price per MiB"));
            if price != self.profile.price_per_mb {
                self.profile.price_per_mb = price;
                let _ = self.profile.save();
            }
        });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        panel(ui, |ui| {
            eyebrow(ui, "Profile");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Display name").size(12.0).color(MUTED));
                ui.add(egui::TextEdit::singleline(&mut self.name_draft).desired_width(220.0));
            });
            if self.name_draft != self.profile.display_name {
                self.profile.display_name = self.name_draft.clone();
                let _ = self.profile.save();
            }
        });

        panel(ui, |ui| {
            eyebrow(ui, "Network");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Node RPC").size(12.0).color(MUTED));
                let response =
                    ui.add(egui::TextEdit::singleline(&mut self.node_draft).desired_width(260.0));
                if response.lost_focus() && self.node_draft != self.profile.node_url {
                    self.profile.node_url = self.node_draft.clone();
                    let _ = self.profile.save();
                }
            });
            ui.add_space(6.0);
            if ui.button("Refresh relay list").clicked() {
                self.engine.refresh_relays(self.profile.node_url.clone());
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Relay port").size(12.0).color(MUTED));
                let mut port = self.profile.relay_port as u32;
                if ui
                    .add(egui::DragValue::new(&mut port).clamp_range(1024..=65535))
                    .changed()
                {
                    self.profile.relay_port = port as u16;
                    let _ = self.profile.save();
                }
            });
        });

        panel(ui, |ui| {
            eyebrow(ui, "Routing");
            ui.add_space(8.0);
            ui.label(
                RichText::new("Split tunnelling: comma separated hosts that skip the relay.")
                    .size(12.0)
                    .color(MUTED),
            );
            let mut bypass = self.profile.bypass.clone();
            if ui
                .add(
                    egui::TextEdit::singleline(&mut bypass)
                        .desired_width(360.0)
                        .hint_text("bank.example, *.corp.internal"),
                )
                .changed()
            {
                self.profile.bypass = bypass;
                let _ = self.profile.save();
            }
            ui.add_space(6.0);
            let mut block_ipv6 = self.profile.block_ipv6;
            if ui
                .checkbox(
                    &mut block_ipv6,
                    "Refuse IPv6 destinations (leak protection)",
                )
                .changed()
            {
                self.profile.block_ipv6 = block_ipv6;
                let _ = self.profile.save();
            }
            let mut dark = self.profile.dark;
            if ui.checkbox(&mut dark, "Dark interface").changed() {
                self.profile.dark = dark;
                let _ = self.profile.save();
                apply_theme(ui.ctx(), dark);
            }
        });

        panel(ui, |ui| {
            eyebrow(ui, "Protocol");
            ui.add_space(8.0);
            info(ui, "Handshake", "X25519 + ChaCha20-Poly1305");
            info(ui, "Front end", "SOCKS5 on loopback");
            info(ui, "Local stack", "in-process, no webview");
            info(ui, "Receipts", "signed by both sides, settled by the node");
        });

        panel(ui, |ui| {
            eyebrow(ui, "Key storage");
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "The recovery phrase is stored unencrypted in profile.json (mode 0600). \
                     Anyone who can read your disk can sign as you. Turn on full-disk \
                     encryption until a keyring-backed store replaces this file.",
                )
                .size(12.0)
                .color(MUTED),
            );
        });

        panel(ui, |ui| {
            eyebrow(ui, "Reset");
            ui.add_space(6.0);
            ui.label(
                RichText::new("Clears this profile. The phrase and any balance are untouched.")
                    .size(12.0)
                    .color(MUTED),
            );
            if ui
                .button(
                    RichText::new("Run onboarding again")
                        .color(Color32::from_rgb(0xFF, 0x6B, 0x6B)),
                )
                .clicked()
            {
                self.profile.onboarded = false;
                self.step = 0;
                let _ = self.profile.save();
            }
        });
    }
}

fn nav(ui: &mut egui::Ui, page: &mut Page, target: Page, label: &str) {
    let selected = *page == target;
    let text = RichText::new(label)
        .size(13.0)
        .color(if selected { FG } else { MUTED });
    let fill = if selected { BASE800 } else { BASE900 };
    let response = ui.add_sized(
        [188.0, 34.0],
        egui::Button::new(text)
            .fill(fill)
            .rounding(egui::Rounding::same(8.0))
            .stroke(if selected {
                egui::Stroke::new(1.0_f32, LINE)
            } else {
                egui::Stroke::NONE
            }),
    );
    if response.clicked() {
        *page = target;
    }
}

fn primary(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add_sized(
        [200.0, 42.0],
        egui::Button::new(RichText::new(label).size(14.0).color(Color32::WHITE))
            .fill(ACCENT)
            .rounding(egui::Rounding::same(10.0)),
    )
}

fn choice(ui: &mut egui::Ui, title: &str, body: &str, accent: bool) -> egui::Response {
    let fill = if accent {
        Color32::from_rgba_unmultiplied(0x4F, 0x86, 0xF7, 24)
    } else {
        BASE850
    };
    let stroke = if accent {
        egui::Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(0x4F, 0x86, 0xF7, 90),
        )
    } else {
        egui::Stroke::new(1.0_f32, LINE)
    };
    egui::Frame::none()
        .fill(fill)
        .rounding(egui::Rounding::same(14.0))
        .inner_margin(egui::Margin::same(16.0))
        .stroke(stroke)
        .show(ui, |ui| {
            ui.set_width(520.0);
            ui.label(RichText::new(title).size(15.0).strong());
            ui.add_space(3.0);
            ui.label(RichText::new(body).size(12.0).color(MUTED));
        })
        .response
        .interact(egui::Sense::click())
}

fn dot(ui: &mut egui::Ui, on: bool, label: &str) {
    let tone = if on { POSITIVE } else { WARNING };
    ui.horizontal(|ui| {
        ui.label(RichText::new("•").size(14.0).color(tone));
        ui.label(RichText::new(label).size(11.0).color(tone));
    });
}

fn stat(ui: &mut egui::Ui, label: &str, value: &str) {
    egui::Frame::none()
        .fill(BASE800)
        .rounding(egui::Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_min_width(150.0);
                ui.label(RichText::new(label.to_uppercase()).size(9.0).color(MUTED));
                ui.add_space(4.0);
                ui.label(mono(value, 14.0));
            });
        });
}

fn info(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(12.0).color(MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).size(12.0));
        });
    });
}

fn human_bytes(bytes: u64) -> String {
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut index = 0;
    while value >= 1024.0 && index < units.len() - 1 {
        value /= 1024.0;
        index += 1;
    }
    if index == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", units[index])
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 700.0])
            .with_min_inner_size([860.0, 560.0])
            .with_title("Nocturne"),
        ..Default::default()
    };
    eframe::run_native("Nocturne", options, Box::new(|cc| Box::new(App::new(cc))))
}
